//! Default sink volume via `wpctl` (PipeWire/WirePlumber).
use crate::config::WidgetConfig;
use gtk::glib;
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("volume");
    let icon = gtk::Image::from_icon_name("audio-volume-high-symbolic");
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    scale.set_hexpand(true);
    let percent = gtk::Label::new(Some("–"));
    percent.set_width_chars(4);
    percent.set_xalign(1.0);
    if cfg.option_bool("show_icon") {
        row.append(&icon);
    }
    row.append(&scale);
    if cfg.option_bool("show_percent") {
        row.append(&percent);
    }

    // change-value only fires for user input, so polling can't loop back.
    // Polling pauses briefly after a user change so the slider doesn't jump.
    let last_touch = Rc::new(Cell::new(0i64));
    let touch = last_touch.clone();
    let pct_label = percent.clone();
    scale.connect_change_value(move |_, _, value| {
        touch.set(glib::monotonic_time());
        pct_label.set_text(&format!("{}%", value.clamp(0.0, 100.0).round()));
        let pct = format!("{}%", value.clamp(0.0, 100.0).round());
        super::spawn_shell(&format!("wpctl set-volume @DEFAULT_AUDIO_SINK@ {pct}"));
        glib::Propagation::Proceed
    });

    super::every(&scale, 2, move |s| {
        let s = s.clone();
        let icon = icon.clone();
        let percent = percent.clone();
        let last_touch = last_touch.clone();
        glib::spawn_future_local(async move {
            // Output looks like: "Volume: 0.45" or "Volume: 0.45 [MUTED]"
            let Some(out) = super::run_output(&["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"]).await else {
                return;
            };
            let muted = out.contains("MUTED");
            if let Some(v) = out.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()) {
                if glib::monotonic_time() - last_touch.get() > 3_000_000 {
                    s.set_value(v * 100.0);
                    percent.set_text(&format!("{}%", (v * 100.0).round()));
                }
                let name = match (muted, v) {
                    (true, _) | (_, 0.0) => "audio-volume-muted-symbolic",
                    (_, v) if v < 0.34 => "audio-volume-low-symbolic",
                    (_, v) if v < 0.67 => "audio-volume-medium-symbolic",
                    _ => "audio-volume-high-symbolic",
                };
                icon.set_icon_name(Some(name));
            }
        });
    });
    row.upcast()
}
