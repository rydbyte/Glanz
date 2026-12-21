//! Synced lyrics for the current track: metadata from `playerctl`,
//! lyrics from lrclib.net (via `curl`). Falls back to "artist — title".
use crate::config::WidgetConfig;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct State {
    track: String,
    lines: Vec<(f64, String)>, // (seconds, text)
    fetching: bool,
}

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let label = gtk::Label::new(Some("nothing playing"));
    label.add_css_class("lyrics");
    label.set_wrap(true);
    label.set_justify(cfg.style.justify());
    label.set_xalign(cfg.style.xalign());
    let player = cfg.option("player");
    let offset: f64 = cfg.option("offset").parse().unwrap_or(0.0);
    let show_track = cfg.option_bool("show_track");
    let state = Rc::new(RefCell::new(State::default()));

    super::every(&label, 1, move |l| {
        let l = l.clone();
        let state = state.clone();
        let player = player.clone();
        glib::spawn_future_local(async move {
            let mut argv = vec!["playerctl"];
            if !player.is_empty() {
                argv.extend(["-p", player.as_str()]);
            }
            argv.extend(["metadata", "--format", "{{artist}}\t{{title}}\t{{position}}"]);
            let Some(out) = super::run_output(&argv).await else {
                l.set_text("nothing playing");
                return;
            };
            let mut parts = out.trim_end().splitn(3, '\t');
            let (artist, title) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let pos = parts.next().and_then(|p| p.parse::<f64>().ok()).unwrap_or(0.0) / 1e6 + offset;
            let track = format!("{artist} — {title}");

            let need_fetch = {
                let mut s = state.borrow_mut();
                if s.track != track {
                    s.track = track.clone();
                    s.lines.clear();
                    s.fetching = true;
                    true
                } else {
                    false
                }
            };
            if need_fetch {
                let lines = fetch_lyrics(artist, title).await;
                let mut s = state.borrow_mut();
                if s.track == track {
                    s.lines = lines;
                    s.fetching = false;
                }
            }

            let s = state.borrow();
            let line = s.lines.iter().rev().find(|(t, _)| *t <= pos).map(|(_, txt)| txt.as_str());
            l.set_text(match line {
                Some(txt) if !txt.is_empty() => txt,
                Some(_) => "♪",
                None if show_track || s.fetching => &s.track,
                None => "♪",
            });
        });
    });
    label.upcast()
}

async fn fetch_lyrics(artist: &str, title: &str) -> Vec<(f64, String)> {
    let esc = |s: &str| glib::Uri::escape_string(s, None, false).to_string();
    let url = format!(
        "https://lrclib.net/api/get?artist_name={}&track_name={}",
        esc(artist),
        esc(title)
    );
    let Some(body) = super::run_output(&["curl", "-sf", "--max-time", "10", &url]).await else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) else {
        return Vec::new();
    };
    let synced = json.get("syncedLyrics").and_then(|v| v.as_str()).unwrap_or("");
    parse_lrc(synced)
}

/// Parse "[mm:ss.xx] text" lines.
fn parse_lrc(lrc: &str) -> Vec<(f64, String)> {
    let mut out: Vec<(f64, String)> = lrc
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix('[')?;
            let (stamp, text) = rest.split_once(']')?;
            let (m, s) = stamp.split_once(':')?;
            let secs = m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?;
            Some((secs, text.trim().to_string()))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}
