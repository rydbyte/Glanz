//! Run mode: one layer-shell surface per widget, reloaded when the config changes.

use crate::config::{self, Layout, WidgetConfig, WidgetKind};
use crate::{appearance, widgets};
use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::rc::Rc;

pub const NAMESPACE: &str = "glanz";

/// The widget's content inside a styled container (shared by run mode and editor).
pub fn build_widget(cfg: &WidgetConfig) -> gtk::Box {
    let content = match cfg.kind {
        WidgetKind::Clock => widgets::clock::build(cfg),
        WidgetKind::Weather => widgets::weather::build(cfg),
        WidgetKind::Lyrics => widgets::lyrics::build(cfg),
        WidgetKind::Sticker => widgets::sticker::build(cfg),
        WidgetKind::Volume => widgets::volume::build(cfg),
        WidgetKind::Button => widgets::button::build(cfg),
        WidgetKind::Media => widgets::media::build(cfg),
        WidgetKind::Sysmon => widgets::sysmon::build(cfg),
        WidgetKind::Calendar => widgets::calendar::build(cfg),
        WidgetKind::Status => widgets::status::build(cfg),
        WidgetKind::Visualizer => widgets::visualizer::build(cfg),
    };
    content.set_hexpand(true);
    content.set_vexpand(true);
    content.set_valign(gtk::Align::Center);
    if matches!(
        cfg.kind,
        WidgetKind::Sticker | WidgetKind::Media | WidgetKind::Calendar | WidgetKind::Visualizer
    ) || (cfg.kind == WidgetKind::Sysmon && cfg.option("style") != "bars")
    {
        content.set_valign(gtk::Align::Fill);
    }

    let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
    container.add_css_class("widget");
    container.add_css_class(&format!("widget-{}", cfg.kind.name().to_lowercase()));
    container.add_css_class(&format!("wid-{}", cfg.id));
    if cfg.background {
        container.add_css_class("has-bg");
    }
    container.set_size_request(cfg.width, cfg.height);
    container.set_overflow(gtk::Overflow::Hidden);
    container.append(&content);
    container
}

fn build_window(app: &gtk::Application, cfg: &WidgetConfig) -> gtk::ApplicationWindow {
    let win = gtk::ApplicationWindow::new(app);
    win.add_css_class("overlay-window");
    win.init_layer_shell();
    win.set_namespace(Some(NAMESPACE));
    win.set_layer(if cfg.always_on_top { Layer::Overlay } else { Layer::Bottom });
    win.set_keyboard_mode(KeyboardMode::None);
    // -1: ignore bars' exclusive zones so pixel positions match the editor exactly.
    win.set_exclusive_zone(-1);
    win.set_anchor(Edge::Top, true);
    win.set_anchor(Edge::Left, true);
    win.set_margin(Edge::Left, cfg.x);
    win.set_margin(Edge::Top, cfg.y);
    win.set_default_size(cfg.width, cfg.height);
    win.set_child(Some(&build_widget(cfg)));
    win
}

pub fn run(app: &gtk::Application) {
    let windows: Rc<RefCell<Vec<gtk::ApplicationWindow>>> = Rc::default();
    let hidden = Rc::new(std::cell::Cell::new(false));

    let reload = {
        let app = app.clone();
        let windows = windows.clone();
        let hidden = hidden.clone();
        move || {
            for w in windows.borrow_mut().drain(..) {
                w.destroy();
            }
            hidden.set(config::editor_active());
            if hidden.get() {
                return; // editor is open: stay hidden until it closes
            }
            let layout = Layout::load();
            appearance::apply(&layout);
            let mut ws = windows.borrow_mut();
            for cfg in &layout.widgets {
                let win = build_window(&app, cfg);
                win.present();
                ws.push(win);
            }
        }
    };
    reload();

    // If the editor gets killed it can't remove its lock; notice that.
    {
        let reload = reload.clone();
        glib::timeout_add_seconds_local(2, move || {
            if hidden.get() && !config::editor_active() {
                reload();
            }
            glib::ControlFlow::Continue
        });
    }

    // Watch the config directory: covers saves (atomic rename) and the edit lock.
    let _ = std::fs::create_dir_all(config::config_dir());
    let dir = gio::File::for_path(config::config_dir());
    match dir.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
        Ok(monitor) => {
            let pending: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
            monitor.connect_changed(move |_, file, other, _| {
                let relevant = [Some(file), other].into_iter().flatten().any(|f| {
                    matches!(
                        f.basename().and_then(|n| n.to_str().map(str::to_owned)).as_deref(),
                        Some("widgets.json" | ".editing")
                    )
                });
                if !relevant {
                    return;
                }
                // Debounce bursts of events into one reload.
                if let Some(id) = pending.borrow_mut().take() {
                    id.remove();
                }
                let reload = reload.clone();
                let pending2 = pending.clone();
                *pending.borrow_mut() = Some(glib::timeout_add_local_once(
                    std::time::Duration::from_millis(200),
                    move || {
                        pending2.borrow_mut().take();
                        reload();
                    },
                ));
            });
            // Keep the monitor alive for the app's lifetime.
            unsafe { app.set_data("config-monitor", monitor) };
        }
        Err(e) => eprintln!("glanz: can't watch config dir: {e}"),
    }

    // Keep running even when there are zero widgets (waiting for an edit).
    std::mem::forget(app.hold());
}
