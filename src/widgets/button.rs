use crate::config::WidgetConfig;
use gtk::prelude::*;

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let button = gtk::Button::new();
    button.add_css_class("widget-button");
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    inner.set_halign(cfg.style.halign());
    let icon = cfg.option("icon");
    if !icon.trim().is_empty() {
        inner.append(&gtk::Image::from_icon_name(icon.trim()));
    }
    let label = cfg.option("label");
    if !label.is_empty() {
        inner.append(&gtk::Label::new(Some(&label)));
    }
    button.set_child(Some(&inner));
    let command = cfg.option("command");
    button.connect_clicked(move |_| super::spawn_shell(&command));
    button.upcast()
}
