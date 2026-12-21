use crate::config::WidgetConfig;
use gtk::prelude::*;

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let path = cfg.option("path");
    let path = match path.strip_prefix("~/") {
        Some(rest) => gtk::glib::home_dir().join(rest),
        None => path.into(),
    };
    if path.as_os_str().is_empty() || !path.exists() {
        let l = gtk::Label::new(Some("set sticker path"));
        l.add_css_class("dim");
        return l.upcast();
    }
    let pic = gtk::Picture::for_filename(&path);
    pic.set_content_fit(match cfg.option("fit").as_str() {
        "cover" => gtk::ContentFit::Cover,
        "fill" => gtk::ContentFit::Fill,
        "scale-down" => gtk::ContentFit::ScaleDown,
        _ => gtk::ContentFit::Contain,
    });
    pic.set_can_shrink(true);
    pic.upcast()
}
