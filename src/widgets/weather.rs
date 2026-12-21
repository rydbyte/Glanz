//! Weather from wttr.in (needs `curl`). Empty location = auto-detect by IP.
use crate::config::WidgetConfig;
use gtk::glib;
use gtk::prelude::*;

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let label = gtk::Label::new(Some("…"));
    label.add_css_class("weather");
    label.set_wrap(true);
    label.set_xalign(cfg.style.xalign());
    label.set_justify(cfg.style.justify());
    let location = glib::Uri::escape_string(cfg.option("location").trim(), None, false).to_string();
    let format = glib::Uri::escape_string(&cfg.option("format"), Some("%+:"), true).to_string();
    let units = match cfg.option("units").as_str() {
        "m" => "&m",
        "u" => "&u",
        _ => "",
    };
    let url = format!("https://wttr.in/{location}?format={format}{units}");
    let minutes: u32 = cfg.option("interval_min").parse::<f64>().map_or(15, |m| m as u32).max(1);
    super::every(&label, minutes * 60, move |l| {
        let l = l.clone();
        let url = url.clone();
        glib::spawn_future_local(async move {
            let text = super::run_output(&["curl", "-sf", "--max-time", "10", &url]).await;
            l.set_text(text.as_deref().map(str::trim).unwrap_or("weather unavailable"));
        });
    });
    label.upcast()
}
