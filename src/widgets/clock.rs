use crate::config::WidgetConfig;
use gtk::glib;
use gtk::prelude::*;

fn now(format: &str) -> String {
    glib::DateTime::now_local()
        .and_then(|t| t.format(format))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "bad format".into())
}

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let time = gtk::Label::new(None);
    time.add_css_class("clock");
    time.set_xalign(cfg.style.xalign());
    col.append(&time);

    let date = cfg.option_bool("show_date").then(|| {
        let l = gtk::Label::new(None);
        l.add_css_class("clock-date");
        l.set_xalign(cfg.style.xalign());
        col.append(&l);
        l
    });

    let format = cfg.option("format");
    let date_format = cfg.option("date_format");
    super::every(&time, 1, move |l| {
        let text = now(&format);
        if l.text() != text {
            l.set_text(&text);
        }
        if let Some(d) = &date {
            let text = now(&date_format);
            if d.text() != text {
                d.set_text(&text);
            }
        }
    });
    col.upcast()
}
