//! Synced lyrics for the current track: metadata from `playerctl`,
//! lyrics from lrclib.net (via `curl`).
//!
//! Shows a window of N lines around the current one. The current line is
//! highlighted, by default progressively ("karaoke") across the time until
//! the next line. The player is polled once a second; between polls the
//! position is extrapolated so the highlight moves smoothly.
use crate::config::WidgetConfig;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

#[derive(Default)]
struct State {
    /// "artist — title", empty when nothing is playing.
    track: String,
    lines: Vec<(f64, String)>, // (seconds, text)
    fetching: bool,
    /// Player position in seconds as of `pos_at` (monotonic µs).
    pos: f64,
    pos_at: i64,
    playing: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Highlight {
    Karaoke,
    Line,
    None,
}

struct Look {
    highlight: Highlight,
    /// Pango color "#rrggbb" and alpha percent for the highlight.
    hl_color: String,
    hl_alpha: u32,
    /// Alpha percent for the lines around the current one.
    dim_alpha: u32,
    offset: f64,
    show_track: bool,
}

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.add_css_class("lyrics");
    col.set_valign(gtk::Align::Center);

    let n = cfg.option("lines").parse::<f64>().map_or(3, |v| v as usize).clamp(1, 15);
    for _ in 0..n {
        let l = gtk::Label::new(None);
        l.add_css_class("lyrics-line");
        l.set_wrap(true);
        l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        l.set_xalign(cfg.style.xalign());
        l.set_justify(cfg.style.justify());
        l.set_use_markup(true);
        col.append(&l);
    }

    let hl = gtk::gdk::RGBA::parse(cfg.option("highlight_color").trim())
        .unwrap_or_else(|_| gtk::gdk::RGBA::parse("#8ab4f8").unwrap());
    let look = Rc::new(Look {
        highlight: match cfg.option("highlight").as_str() {
            "line" => Highlight::Line,
            "none" => Highlight::None,
            _ => Highlight::Karaoke,
        },
        hl_color: format!(
            "#{:02x}{:02x}{:02x}",
            (hl.red() * 255.0).round() as u8,
            (hl.green() * 255.0).round() as u8,
            (hl.blue() * 255.0).round() as u8
        ),
        hl_alpha: ((hl.alpha() * 100.0).round() as u32).clamp(1, 100),
        dim_alpha: cfg
            .option("inactive_opacity")
            .parse::<f64>()
            .map_or(45, |v| (v * 100.0).round() as u32)
            .clamp(1, 100),
        offset: cfg.option("offset").parse().unwrap_or(0.0),
        show_track: cfg.option_bool("show_track"),
    });

    let player = cfg.option("player");
    let state = Rc::new(RefCell::new(State::default()));

    // Poll the player once a second.
    {
        let state = state.clone();
        super::every(&col, 1, move |_| {
            let state = state.clone();
            let player = player.clone();
            glib::spawn_future_local(poll(state, player));
        });
    }

    // Redraw often so the highlight sweeps smoothly.
    let weak = col.downgrade();
    glib::timeout_add_local(Duration::from_millis(50), move || match weak.upgrade() {
        Some(col) => {
            render(&col, &state.borrow(), &look);
            glib::ControlFlow::Continue
        }
        None => glib::ControlFlow::Break,
    });

    col.upcast()
}

async fn poll(state: Rc<RefCell<State>>, player: String) {
    let mut argv = vec!["playerctl"];
    if !player.is_empty() {
        argv.extend(["-p", player.as_str()]);
    }
    argv.extend(["metadata", "--format", "{{status}}\t{{artist}}\t{{title}}\t{{position}}"]);
    let Some(out) = super::run_output(&argv).await else {
        let mut s = state.borrow_mut();
        s.track.clear();
        s.lines.clear();
        s.playing = false;
        return;
    };
    let mut parts = out.trim_end().splitn(4, '\t');
    let status = parts.next().unwrap_or("");
    let (artist, title) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let pos = parts.next().and_then(|p| p.parse::<f64>().ok()).unwrap_or(0.0) / 1e6;
    let track = format!("{artist} — {title}");

    let need_fetch = {
        let mut s = state.borrow_mut();
        s.pos = pos;
        s.pos_at = glib::monotonic_time();
        s.playing = status == "Playing";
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
}

fn esc(s: &str) -> String {
    glib::markup_escape_text(s).to_string()
}

fn render(col: &gtk::Box, s: &State, look: &Look) {
    let mut labels = Vec::new();
    let mut child = col.first_child();
    while let Some(c) = child {
        child = c.next_sibling();
        if let Ok(l) = c.downcast::<gtk::Label>() {
            labels.push(l);
        }
    }
    let n = labels.len();
    if n == 0 {
        return;
    }
    let above = (n - 1) / 2;

    let elapsed = if s.playing { (glib::monotonic_time() - s.pos_at) as f64 / 1e6 } else { 0.0 };
    let pos = s.pos + elapsed + look.offset;
    let dim = |t: &str| {
        let t = if t.is_empty() { "♪" } else { t };
        format!("<span alpha=\"{}%\">{}</span>", look.dim_alpha, esc(t))
    };
    let fallback = if s.track.is_empty() {
        dim("nothing playing")
    } else if look.show_track || s.fetching {
        esc(&s.track)
    } else {
        "♪".to_string()
    };
    let cur = s.lines.iter().rposition(|(t, _)| *t <= pos);

    for (slot, label) in labels.iter().enumerate() {
        let rel = slot as isize - above as isize;
        let markup = match cur {
            _ if s.lines.is_empty() => {
                if rel == 0 { fallback.clone() } else { String::new() }
            }
            // Before the first line: title in the middle, upcoming lines below.
            None => match rel {
                0 => fallback.clone(),
                r if r > 0 => s.lines.get(r as usize - 1).map(|(_, t)| dim(t)).unwrap_or_default(),
                _ => String::new(),
            },
            Some(c) => {
                let i = c as isize + rel;
                if i < 0 || i as usize >= s.lines.len() {
                    String::new()
                } else if rel == 0 {
                    current_line(s, c, pos, look)
                } else {
                    dim(&s.lines[i as usize].1)
                }
            }
        };
        if label.label() != markup {
            label.set_markup(&markup);
        }
    }
}

/// Markup for the line being sung.
fn current_line(s: &State, c: usize, pos: f64, look: &Look) -> String {
    let (start, text) = &s.lines[c];
    let text = if text.is_empty() { "♪" } else { text.as_str() };
    let hl = |t: &str| {
        if t.is_empty() {
            String::new()
        } else {
            format!("<span foreground=\"{}\" alpha=\"{}%\">{}</span>", look.hl_color, look.hl_alpha, esc(t))
        }
    };
    match look.highlight {
        Highlight::None => esc(text),
        Highlight::Line => hl(text),
        Highlight::Karaoke => {
            let chars = text.chars().count();
            // Singing usually ends before the next line starts, so sweep over
            // an estimate of the sung length rather than the whole gap.
            let gap = s.lines.get(c + 1).map_or(5.0, |(t, _)| t - start).max(0.1);
            let sung = (0.4 + chars as f64 * 0.09).min(gap * 0.95).max(0.2);
            let progress = ((pos - start) / sung).clamp(0.0, 1.0);
            let k = (chars as f64 * progress).round() as usize;
            let split = text.char_indices().nth(k).map_or(text.len(), |(i, _)| i);
            format!("{}{}", hl(&text[..split]), esc(&text[split..]))
        }
    }
}

async fn fetch_lyrics(artist: &str, title: &str) -> Vec<(f64, String)> {
    let enc = |s: &str| glib::Uri::escape_string(s, None, false).to_string();
    let url = format!(
        "https://lrclib.net/api/get?artist_name={}&track_name={}",
        enc(artist),
        enc(title)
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
