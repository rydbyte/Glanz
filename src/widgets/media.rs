//! Media player: album art, title/artist, a seekable progress bar and
//! previous / play-pause / next, via `playerctl` (any MPRIS player).
//!
//! Layouts: full (art beside info), compact (one row), simple (text and
//! controls only) and cover (art fills the widget, info overlaid). Each part
//! can also be hidden in settings.
use crate::config::WidgetConfig;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;

const FORMAT: &str =
    "{{status}}\t{{artist}}\t{{title}}\t{{album}}\t{{mpris:length}}\t{{position}}\t{{mpris:artUrl}}";

#[derive(Default, Clone, PartialEq)]
struct Track {
    playing: bool,
    artist: String,
    title: String,
    album: String,
    art_url: String,
    /// Seconds.
    length: f64,
}

struct Media {
    player: String,
    show_album: bool,
    art: Option<gtk::Widget>,
    title: gtk::Label,
    sub: gtk::Label,
    scale: gtk::Scale,
    pos_label: gtk::Label,
    len_label: gtk::Label,
    play: gtk::Button,
    track: RefCell<Option<Track>>,
    /// Position in seconds as of `pos_at` (monotonic µs), extrapolated while playing.
    pos: Cell<f64>,
    pos_at: Cell<i64>,
    /// Last time the user dragged the bar; polling leaves it alone briefly.
    seek_touch: Cell<i64>,
    /// URL of the art currently shown.
    shown_art: RefCell<String>,
}

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let layout = cfg.option("layout");
    let show_art = cfg.option_bool("show_art");
    let show_progress = cfg.option_bool("show_progress");
    let show_times = cfg.option_bool("show_times");
    let show_controls = cfg.option_bool("show_controls");
    let pad = cfg.style.padding.max(0);
    let centered = matches!(layout.as_str(), "simple" | "cover");

    let title = label(centered);
    title.add_css_class("media-title");
    let sub = label(centered);
    sub.add_css_class("dim");
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
    scale.set_draw_value(false);
    scale.set_hexpand(true);
    scale.add_css_class("media-progress");
    let pos_label = gtk::Label::new(Some("0:00"));
    let len_label = gtk::Label::new(Some("0:00"));
    for l in [&pos_label, &len_label] {
        l.add_css_class("media-time");
        l.add_css_class("dim");
    }
    let play = icon_button("media-playback-start-symbolic", "Play / pause");

    // Art: a fixed-size Image beside the text, or a Picture filling the widget.
    let art: Option<gtk::Widget> = match layout.as_str() {
        "simple" => None,
        "cover" => {
            let pic = gtk::Picture::new();
            pic.set_content_fit(gtk::ContentFit::Cover);
            pic.set_can_shrink(true);
            pic.set_hexpand(true);
            pic.set_vexpand(true);
            Some(pic.upcast())
        }
        _ if !show_art => None,
        _ => {
            let reserved = if layout == "compact" && show_progress { 20 } else { 0 };
            let size = (cfg.height - 2 * pad - reserved).clamp(20, (cfg.width / 2).max(20));
            let img = gtk::Image::new();
            img.set_pixel_size(size);
            img.set_valign(gtk::Align::Center);
            Some(img.upcast())
        }
    };
    if let Some(a) = &art {
        a.add_css_class("media-art");
        a.set_overflow(gtk::Overflow::Hidden);
    }

    let media = Rc::new(Media {
        player: cfg.option("player"),
        show_album: cfg.option_bool("show_album"),
        art: art.clone(),
        title: title.clone(),
        sub: sub.clone(),
        scale: scale.clone(),
        pos_label: pos_label.clone(),
        len_label: len_label.clone(),
        play: play.clone(),
        track: RefCell::new(None),
        pos: Cell::new(0.0),
        pos_at: Cell::new(0),
        seek_touch: Cell::new(0),
        shown_art: RefCell::default(),
    });

    // Controls.
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    controls.add_css_class("media-controls");
    controls.set_halign(if centered || layout == "full" { gtk::Align::Center } else { gtk::Align::End });
    controls.set_valign(gtk::Align::Center);
    for (button, cmd) in [
        (icon_button("media-skip-backward-symbolic", "Previous"), "previous"),
        (play.clone(), "play-pause"),
        (icon_button("media-skip-forward-symbolic", "Next"), "next"),
    ] {
        let m = media.clone();
        button.connect_clicked(move |_| {
            m.command(&[cmd]);
            // Ask again shortly so the UI follows the change right away.
            let m = m.clone();
            glib::timeout_add_local_once(Duration::from_millis(150), move || {
                glib::spawn_future_local(poll(m));
            });
        });
        controls.append(&button);
    }

    // Seeking: change-value only fires for user input.
    {
        let m = media.clone();
        scale.connect_change_value(move |_, _, value| {
            let length = m.track.borrow().as_ref().map_or(0.0, |t| t.length);
            let value = value.clamp(0.0, length.max(0.0));
            m.seek_touch.set(glib::monotonic_time());
            m.pos.set(value);
            m.pos_at.set(glib::monotonic_time());
            m.command(&["position", &format!("{value:.2}")]);
            glib::Propagation::Proceed
        });
    }

    let progress = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    if show_times {
        progress.append(&pos_label);
    }
    progress.append(&scale);
    if show_times {
        progress.append(&len_label);
    }

    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
    text.append(&title);
    text.append(&sub);

    let root: gtk::Widget = match layout.as_str() {
        "compact" => {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            if let Some(a) = &art {
                row.append(a);
            }
            text.set_hexpand(true);
            text.set_valign(gtk::Align::Center);
            row.append(&text);
            if show_controls {
                row.append(&controls);
            }
            let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
            col.set_valign(gtk::Align::Center);
            col.append(&row);
            if show_progress {
                col.append(&progress);
            }
            col.upcast()
        }
        "simple" => {
            let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
            col.set_valign(gtk::Align::Center);
            col.append(&text);
            if show_progress {
                col.append(&progress);
            }
            if show_controls {
                col.append(&controls);
            }
            col.upcast()
        }
        "cover" => {
            let overlay = gtk::Overlay::new();
            overlay.add_css_class("media-cover");
            if let Some(a) = &art {
                overlay.set_child(Some(a));
            }
            let bar = gtk::Box::new(gtk::Orientation::Vertical, 2);
            bar.add_css_class("media-cover-bar");
            bar.set_valign(gtk::Align::End);
            bar.append(&text);
            if show_progress {
                bar.append(&progress);
            }
            if show_controls {
                bar.append(&controls);
            }
            overlay.add_overlay(&bar);
            overlay.upcast()
        }
        _ => {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            if let Some(a) = &art {
                row.append(a);
            }
            let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
            col.set_hexpand(true);
            col.set_valign(gtk::Align::Center);
            col.append(&text);
            if show_progress {
                col.append(&progress);
            }
            if show_controls {
                col.append(&controls);
            }
            row.append(&col);
            row.upcast()
        }
    };
    root.add_css_class("media");

    media.show(None);

    // Poll the player every second; tick the bar smoothly in between.
    {
        let m = media.clone();
        super::every(&root, 1, move |_| {
            glib::spawn_future_local(poll(m.clone()));
        });
    }
    let weak = root.downgrade();
    glib::timeout_add_local(Duration::from_millis(250), move || {
        if weak.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        media.tick();
        glib::ControlFlow::Continue
    });

    root
}

fn label(centered: bool) -> gtk::Label {
    let l = gtk::Label::new(None);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    l.set_xalign(if centered { 0.5 } else { 0.0 });
    l
}

fn icon_button(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.add_css_class("flat");
    b.add_css_class("circular");
    b.set_tooltip_text(Some(tip));
    b.set_valign(gtk::Align::Center);
    b
}

fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl Media {
    fn argv<'a>(&'a self, args: &[&'a str]) -> Vec<&'a str> {
        let mut argv = vec!["playerctl"];
        if !self.player.is_empty() {
            argv.extend(["-p", self.player.as_str()]);
        }
        argv.extend(args);
        argv
    }

    fn command(&self, args: &[&str]) {
        let cmd: Vec<String> = self.argv(args).iter().map(|a| glib::shell_quote(a).to_string_lossy().into_owned()).collect();
        super::spawn_shell(&cmd.join(" "));
    }

    /// Show a new track (or none).
    fn show(&self, t: Option<&Track>) {
        match t {
            None => {
                self.title.set_text("Nothing playing");
                self.sub.set_text("");
                self.sub.set_visible(false);
                self.len_label.set_text("0:00");
                self.scale.set_range(0.0, 1.0);
                self.scale.set_value(0.0);
                self.set_art(None);
            }
            Some(t) => {
                self.title.set_text(if t.title.is_empty() { "Unknown title" } else { &t.title });
                let sub = match (self.show_album && !t.album.is_empty(), t.artist.is_empty()) {
                    (true, false) => format!("{} · {}", t.artist, t.album),
                    (true, true) => t.album.clone(),
                    (false, _) => t.artist.clone(),
                };
                self.sub.set_visible(!sub.is_empty());
                self.sub.set_text(&sub);
                self.len_label.set_text(&fmt_time(t.length));
                self.scale.set_range(0.0, t.length.max(1.0));
            }
        }
        self.title.set_tooltip_text(t.map(|t| t.title.as_str()));
    }

    fn set_play_icon(&self, playing: bool) {
        self.play.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
    }

    fn set_art(&self, texture: Option<&gdk::Texture>) {
        let Some(a) = self.art.as_ref() else { return };
        if let Some(img) = a.downcast_ref::<gtk::Image>() {
            match texture {
                Some(t) => img.set_paintable(Some(t)),
                None => img.set_icon_name(Some("audio-x-generic-symbolic")),
            }
        } else if let Some(pic) = a.downcast_ref::<gtk::Picture>() {
            pic.set_paintable(texture);
        }
    }

    /// Advance the bar and position label.
    fn tick(&self) {
        let Some(length) = self.track.borrow().as_ref().map(|t| (t.length, t.playing)) else { return };
        let (length, playing) = length;
        let elapsed = if playing { (glib::monotonic_time() - self.pos_at.get()) as f64 / 1e6 } else { 0.0 };
        let pos = (self.pos.get() + elapsed).clamp(0.0, length.max(0.0));
        if glib::monotonic_time() - self.seek_touch.get() > 1_500_000 {
            self.scale.set_value(pos);
        }
        let text = fmt_time(pos);
        if self.pos_label.text() != text {
            self.pos_label.set_text(&text);
        }
    }
}

async fn poll(m: Rc<Media>) {
    let out = super::run_output(&m.argv(&["metadata", "--format", FORMAT])).await;
    let parsed = out.and_then(|out| {
        let f: Vec<&str> = out.trim_end_matches('\n').split('\t').collect();
        (f.len() >= 7 && f[0] != "Stopped").then(|| {
            let track = Track {
                playing: f[0] == "Playing",
                artist: f[1].to_string(),
                title: f[2].to_string(),
                album: f[3].to_string(),
                length: f[4].parse::<f64>().unwrap_or(0.0) / 1e6,
                art_url: f[6].trim().to_string(),
            };
            (track, f[5].parse::<f64>().unwrap_or(0.0) / 1e6)
        })
    });

    let Some((track, pos)) = parsed else {
        if m.track.replace(None).is_some() || m.title.text().is_empty() {
            m.show(None);
            m.set_play_icon(false);
            m.shown_art.borrow_mut().clear();
        }
        return;
    };

    // Don't fight the user's drag with a stale position.
    if glib::monotonic_time() - m.seek_touch.get() > 1_500_000 {
        m.pos.set(pos);
        m.pos_at.set(glib::monotonic_time());
    }
    m.set_play_icon(track.playing);
    let changed = m.track.borrow().as_ref() != Some(&track);
    if changed {
        m.show(Some(&track));
        let url = track.art_url.clone();
        m.track.replace(Some(track));
        if m.art.is_some() && *m.shown_art.borrow() != url {
            *m.shown_art.borrow_mut() = url.clone();
            let texture = load_art(&url).await;
            // Only apply if the track didn't change again while downloading.
            if *m.shown_art.borrow() == url {
                m.set_art(texture.as_ref());
            }
        }
    }
    m.tick();
}

/// Load album art from a file:// URL, or download an http(s) one into the
/// cache (once per URL).
async fn load_art(url: &str) -> Option<gdk::Texture> {
    if url.is_empty() {
        return None;
    }
    let path = if url.starts_with("file://") {
        gio::File::for_uri(url).path()?
    } else if url.starts_with("http://") || url.starts_with("https://") {
        let dir = glib::user_cache_dir().join("glanz").join("art");
        let _ = std::fs::create_dir_all(&dir);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        url.hash(&mut h);
        let path = dir.join(format!("{:016x}", h.finish()));
        if !path.exists() {
            // Unique temp name: several widgets may fetch the same cover at once.
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let tmp = path.with_extension(format!("{}-{n}.part", std::process::id()));
            let tmp_s = tmp.to_string_lossy().into_owned();
            super::run_output(&["curl", "-sfL", "--max-time", "15", "-o", &tmp_s, url]).await?;
            if std::fs::rename(&tmp, &path).is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
        }
        path
    } else {
        return None;
    };
    gdk::Texture::from_filename(&path).ok()
}
