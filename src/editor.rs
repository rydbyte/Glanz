//! `glanz --edit`: fullscreen overlay with a snapping grid and an edit bar.
//!
//! Mouse: click selects, drag moves, drag the blue corner to resize.
//! Keys: arrows nudge one cell, Delete removes, Ctrl+S saves, Esc closes.

use crate::appearance;
use crate::config::{self, Layout, OptKind, OptSpec, WidgetConfig, WidgetKind, WidgetStyle};
use crate::widget_loader::build_widget;
use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

const HANDLE: f64 = 18.0; // resize hot-zone in the bottom-right corner, px

#[derive(Clone, Copy)]
enum DragMode {
    Move,
    Resize,
}

#[derive(Clone, Copy)]
struct DragOp {
    id: u32,
    mode: DragMode,
    orig: (i32, i32, i32, i32),
}

struct Editor {
    app: gtk::Application,
    layout: RefCell<Layout>,
    selected: Cell<Option<u32>>,
    drag: Cell<Option<DragOp>>,
    dirty: Cell<bool>,
    fixed: gtk::Fixed,
    grid: gtk::DrawingArea,
    frames: RefCell<BTreeMap<u32, gtk::Overlay>>,
    /// Bar label naming the selected widget (or a hint).
    sel_label: gtk::Label,
    /// The single settings button; its popover holds `settings`.
    settings_btn: gtk::MenuButton,
    /// Bar button that deletes the selected widget.
    delete_btn: gtk::Button,
    settings: gtk::Box,
    /// The popover content no longer matches the selection; rebuilt when shown.
    settings_stale: Cell<bool>,
    /// A CSS regeneration is already queued for this frame.
    css_pending: Cell<bool>,
    /// Installed font families, listed once (it is slow with many fonts).
    fonts: OnceCell<Rc<Vec<String>>>,
    status: gtk::Label,
}

pub fn run(app: &gtk::Application) {
    let _ = std::fs::create_dir_all(config::config_dir());
    let _ = std::fs::write(config::edit_lock_path(), std::process::id().to_string());
    app.connect_shutdown(|_| {
        let _ = std::fs::remove_file(config::edit_lock_path());
    });
    let win = gtk::ApplicationWindow::new(app);
    win.add_css_class("editor-window");
    win.init_layer_shell();
    win.set_namespace(Some("glanz_editor"));
    win.set_layer(Layer::Overlay);
    win.set_keyboard_mode(KeyboardMode::Exclusive);
    win.set_exclusive_zone(-1);
    for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        win.set_anchor(edge, true);
    }

    let ed = Rc::new(Editor {
        app: app.clone(),
        layout: RefCell::new(Layout::load()),
        selected: Cell::new(None),
        drag: Cell::new(None),
        dirty: Cell::new(false),
        fixed: gtk::Fixed::new(),
        grid: gtk::DrawingArea::new(),
        frames: RefCell::default(),
        sel_label: gtk::Label::new(None),
        settings_btn: gtk::MenuButton::new(),
        delete_btn: gtk::Button::from_icon_name("user-trash-symbolic"),
        settings_stale: Cell::new(true),
        css_pending: Cell::new(false),
        fonts: OnceCell::new(),
        settings: gtk::Box::new(gtk::Orientation::Vertical, 8),
        status: gtk::Label::new(None),
    });

    appearance::apply(&ed.layout.borrow());

    // Grid background.
    {
        let ed_w = Rc::downgrade(&ed);
        ed.grid.set_draw_func(move |_, cr, w, h| {
            let Some(ed) = ed_w.upgrade() else { return };
            draw_grid(cr, w, h, ed.layout.borrow().grid_size);
        });
    }

    let root = gtk::Overlay::new();
    root.set_child(Some(&ed.grid));
    root.add_overlay(&ed.fixed);
    let bar = build_bar(&ed);
    root.add_overlay(&bar);
    win.set_child(Some(&root));

    // One drag gesture on the (stationary) Fixed handles every widget,
    // so moving a frame never shifts the gesture's coordinate space.
    let drag = gtk::GestureDrag::new();
    {
        let ed = ed.clone();
        drag.connect_drag_begin(move |_, x, y| ed.drag_begin(x, y));
    }
    {
        let ed = ed.clone();
        drag.connect_drag_update(move |_, dx, dy| ed.drag_update(dx, dy));
    }
    {
        let ed = ed.clone();
        drag.connect_drag_end(move |_, _, _| ed.drag.set(None));
    }
    ed.fixed.add_controller(drag);

    let keys = gtk::EventControllerKey::new();
    {
        let ed = ed.clone();
        let win = win.clone();
        keys.connect_key_pressed(move |_, key, _, mods| ed.key(&win, key, mods));
    }
    win.add_controller(keys);

    ed.rebuild_frames();
    ed.refresh_settings();
    win.present();
}

impl Editor {
    fn screen(&self) -> (i32, i32) {
        (self.fixed.width().max(1), self.fixed.height().max(1))
    }

    fn mark_dirty(&self) {
        self.dirty.set(true);
        self.status.set_text("unsaved");
    }

    fn save(&self) {
        match self.layout.borrow().save() {
            Ok(()) => {
                self.dirty.set(false);
                self.status.set_text("saved");
            }
            Err(e) => self.status.set_text(&format!("save failed: {e}")),
        }
    }

    // ----- frames ---------------------------------------------------------

    fn make_frame(&self, cfg: &WidgetConfig) -> gtk::Overlay {
        let frame = gtk::Overlay::new();
        frame.add_css_class("edit-frame");
        frame.add_css_class(&format!("wid-frame-{}", cfg.id));
        frame.set_child(Some(&build_widget(cfg)));
        let border = gtk::Box::new(gtk::Orientation::Vertical, 0);
        border.add_css_class("frame-border");
        frame.add_overlay(&border);
        let handle = gtk::Box::new(gtk::Orientation::Vertical, 0);
        handle.add_css_class("resize-handle");
        handle.set_halign(gtk::Align::End);
        handle.set_valign(gtk::Align::End);
        frame.add_overlay(&handle);
        // Previews are display-only; all input goes to the Fixed's gesture.
        frame.set_can_target(false);
        frame.set_size_request(cfg.width, cfg.height);
        if self.selected.get() == Some(cfg.id) {
            frame.add_css_class("selected");
        }
        frame
    }

    fn rebuild_frames(&self) {
        for (_, f) in self.frames.borrow_mut().split_off(&0) {
            self.fixed.remove(&f);
        }
        let layout = self.layout.borrow();
        let mut frames = self.frames.borrow_mut();
        for cfg in &layout.widgets {
            let f = self.make_frame(cfg);
            self.fixed.put(&f, cfg.x as f64, cfg.y as f64);
            frames.insert(cfg.id, f);
        }
    }

    fn rebuild_frame(&self, id: u32) {
        let layout = self.layout.borrow();
        let Some(cfg) = layout.widgets.iter().find(|w| w.id == id) else { return };
        let mut frames = self.frames.borrow_mut();
        if let Some(old) = frames.remove(&id) {
            self.fixed.remove(&old);
        }
        let f = self.make_frame(cfg);
        self.fixed.put(&f, cfg.x as f64, cfg.y as f64);
        frames.insert(id, f);
    }

    /// Push a widget's geometry from the layout to its frame without rebuilding.
    fn place_frame(&self, cfg: &WidgetConfig) {
        if let Some(f) = self.frames.borrow().get(&cfg.id) {
            self.fixed.move_(f, cfg.x as f64, cfg.y as f64);
            f.set_size_request(cfg.width, cfg.height);
            if let Some(content) = f.child() {
                content.set_size_request(cfg.width, cfg.height);
            }
        }
    }

    fn select(self: &Rc<Self>, id: Option<u32>) {
        if self.selected.get() == id {
            return;
        }
        let frames = self.frames.borrow();
        if let Some(f) = self.selected.get().and_then(|old| frames.get(&old)) {
            f.remove_css_class("selected");
        }
        if let Some(f) = id.and_then(|new| frames.get(&new)) {
            f.add_css_class("selected");
        }
        drop(frames);
        self.selected.set(id);
        self.refresh_settings();
    }

    // ----- mouse ----------------------------------------------------------

    fn drag_begin(self: &Rc<Self>, x: f64, y: f64) {
        let hit = {
            let layout = self.layout.borrow();
            layout
                .widgets
                .iter()
                .rev()
                .find(|w| {
                    x >= w.x as f64
                        && y >= w.y as f64
                        && x < (w.x + w.width) as f64
                        && y < (w.y + w.height) as f64
                })
                .map(|w| {
                    let in_corner = x >= (w.x + w.width) as f64 - HANDLE
                        && y >= (w.y + w.height) as f64 - HANDLE;
                    DragOp {
                        id: w.id,
                        mode: if in_corner { DragMode::Resize } else { DragMode::Move },
                        orig: (w.x, w.y, w.width, w.height),
                    }
                })
        };
        self.drag.set(hit);
        self.select(hit.map(|h| h.id));
    }

    fn drag_update(&self, dx: f64, dy: f64) {
        let Some(op) = self.drag.get() else { return };
        let (sw, sh) = self.screen();
        let (ox, oy, ow, oh) = op.orig;
        let mut layout = self.layout.borrow_mut();
        let g = layout.grid_size.max(1);

        let (x, y, w, h) = match op.mode {
            DragMode::Move => {
                let x = layout.snap(ox as f64 + dx).clamp(0, (sw - ow).max(0));
                let y = layout.snap(oy as f64 + dy).clamp(0, (sh - oh).max(0));
                (x, y, ow, oh)
            }
            DragMode::Resize => {
                let w = layout.snap(ow as f64 + dx).clamp(g * 2, (sw - ox).max(g * 2));
                let h = layout.snap(oh as f64 + dy).clamp(g, (sh - oy).max(g));
                (ox, oy, w, h)
            }
        };

        let Some(cur) = layout.widgets.iter().find(|w| w.id == op.id).cloned() else { return };
        // Try the full move; if it collides, slide along whichever axis is free.
        let candidates = [(x, y, w, h), (x, cur.y, w, cur.height), (cur.x, y, cur.width, h)];
        let Some(&(x, y, w, h)) = candidates
            .iter()
            .find(|&&(x, y, w, h)| layout.is_free(Some(op.id), x, y, w, h))
        else {
            return;
        };
        if (x, y, w, h) == (cur.x, cur.y, cur.width, cur.height) {
            return;
        }
        let cfg = layout.widgets.iter_mut().find(|w| w.id == op.id).unwrap();
        (cfg.x, cfg.y, cfg.width, cfg.height) = (x, y, w, h);
        let cfg = cfg.clone();
        drop(layout);
        self.place_frame(&cfg);
        self.mark_dirty();
    }

    // ----- keyboard -------------------------------------------------------

    fn key(
        self: &Rc<Self>,
        win: &gtk::ApplicationWindow,
        key: gdk::Key,
        mods: gdk::ModifierType,
    ) -> glib::Propagation {
        let typing = gtk::prelude::GtkWindowExt::focus(win)
            .is_some_and(|f| f.is::<gtk::Text>() || f.is::<gtk::Entry>());
        if mods.contains(gdk::ModifierType::CONTROL_MASK) && key == gdk::Key::s {
            self.save();
            return glib::Propagation::Stop;
        }
        // Keys inside the settings popover belong to its controls.
        if self.settings_btn.is_active() {
            return glib::Propagation::Proceed;
        }
        if key == gdk::Key::Escape {
            if typing {
                GtkWindowExt::set_focus(win, None::<&gtk::Widget>);
            } else {
                self.app.quit();
            }
            return glib::Propagation::Stop;
        }
        if typing {
            return glib::Propagation::Proceed;
        }
        let Some(id) = self.selected.get() else { return glib::Propagation::Proceed };
        let g = self.layout.borrow().grid_size;
        let (dx, dy) = match key {
            gdk::Key::Left => (-g, 0),
            gdk::Key::Right => (g, 0),
            gdk::Key::Up => (0, -g),
            gdk::Key::Down => (0, g),
            gdk::Key::Delete | gdk::Key::BackSpace => {
                self.delete(id);
                return glib::Propagation::Stop;
            }
            _ => return glib::Propagation::Proceed,
        };
        let Some(cur) = self.layout.borrow().widgets.iter().find(|w| w.id == id).cloned() else {
            return glib::Propagation::Proceed;
        };
        self.drag.set(Some(DragOp {
            id,
            mode: DragMode::Move,
            orig: (cur.x, cur.y, cur.width, cur.height),
        }));
        self.drag_update(dx as f64, dy as f64);
        self.drag.set(None);
        glib::Propagation::Stop
    }

    // ----- actions --------------------------------------------------------

    fn add(self: &Rc<Self>, kind: WidgetKind) {
        let (sw, sh) = self.screen();
        let mut layout = self.layout.borrow_mut();
        let g = layout.grid_size.max(1);
        let (cols, rows) = kind.default_cells();
        let (w, h) = (cols * g, rows * g);
        let Some((x, y)) = layout.find_free_spot(w, h, sw, sh) else {
            drop(layout);
            self.status.set_text("no free space for that widget");
            return;
        };
        let id = layout.next_id();
        layout.widgets.push(WidgetConfig {
            id,
            kind,
            x,
            y,
            width: w,
            height: h,
            background: true,
            always_on_top: false,
            style: WidgetStyle::default(),
            options: BTreeMap::new(),
        });
        drop(layout);
        self.rebuild_frame(id);
        self.select(Some(id));
        self.mark_dirty();
    }

    fn delete(self: &Rc<Self>, id: u32) {
        self.layout.borrow_mut().widgets.retain(|w| w.id != id);
        if let Some(f) = self.frames.borrow_mut().remove(&id) {
            self.fixed.remove(&f);
        }
        self.selected.set(None);
        self.refresh_settings();
        self.mark_dirty();
    }

    fn update(self: &Rc<Self>, id: u32, rebuild: bool, f: impl FnOnce(&mut WidgetConfig)) {
        if let Some(cfg) = self.layout.borrow_mut().widgets.iter_mut().find(|w| w.id == id) {
            f(cfg);
        }
        if rebuild {
            self.rebuild_frame(id);
        }
        self.queue_css();
        self.mark_dirty();
    }

    /// Regenerate the widget CSS once, before the next redraw, however many
    /// changes (e.g. slider ticks) arrive in between. Reloading a provider
    /// restyles everything, so doing it per change is what made editing laggy.
    fn queue_css(self: &Rc<Self>) {
        if self.css_pending.replace(true) {
            return;
        }
        let ed = self.clone();
        // HIGH_IDLE (100) runs before GTK's redraw (120), so no frame is missed.
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            ed.css_pending.set(false);
            appearance::apply(&ed.layout.borrow());
            glib::ControlFlow::Break
        });
    }

    /// Change a style field; restyling needs no rebuild, only new CSS.
    fn restyle(self: &Rc<Self>, id: u32, f: impl FnOnce(&mut WidgetStyle)) {
        self.update(id, false, |c| f(&mut c.style));
    }

    /// Update the bar for the current selection. The popover content is only
    /// rebuilt when it's open; otherwise it's marked stale and built on show,
    /// so clicking around widgets stays cheap.
    fn refresh_settings(self: &Rc<Self>) {
        let kind = self.selected.get().and_then(|id| {
            self.layout.borrow().widgets.iter().find(|w| w.id == id).map(|w| w.kind)
        });
        match kind {
            Some(kind) => {
                self.sel_label.set_text(kind.name());
                self.sel_label.remove_css_class("dim");
            }
            None => {
                self.sel_label.set_text("Click a widget · drag to move · corner to resize");
                self.sel_label.add_css_class("dim");
            }
        }
        self.delete_btn.set_sensitive(kind.is_some());
        if self.settings_btn.is_active() {
            self.build_settings();
        } else {
            self.settings_stale.set(true);
        }
    }

    /// Fill the settings popover for the current selection.
    fn build_settings(self: &Rc<Self>) {
        self.settings_stale.set(false);
        while let Some(c) = self.settings.first_child() {
            self.settings.remove(&c);
        }
        let cfg = self
            .selected
            .get()
            .and_then(|id| self.layout.borrow().widgets.iter().find(|w| w.id == id).cloned());
        match &cfg {
            Some(cfg) => self.build_widget_settings(cfg),
            None => {
                let hint = gtk::Label::new(Some("Select a widget to change how it looks and behaves."));
                hint.add_css_class("dim");
                hint.set_xalign(0.0);
                hint.set_wrap(true);
                self.settings.append(&hint);
            }
        }
        self.build_editor_settings();
    }

    fn build_widget_settings(self: &Rc<Self>, cfg: &WidgetConfig) {
        let id = cfg.id;
        let st = &cfg.style;
        let page = &self.settings;

        // Header: name, reset. (Delete lives in the bar.)
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let title = gtk::Label::new(Some(&format!("{} settings", cfg.kind.name())));
        title.add_css_class("title-4");
        title.set_xalign(0.0);
        title.set_hexpand(true);
        header.append(&title);
        let reset = gtk::Button::from_icon_name("edit-undo-symbolic");
        reset.set_tooltip_text(Some("Reset look to defaults"));
        reset.add_css_class("flat");
        {
            let ed = self.clone();
            reset.connect_clicked(move |_| {
                ed.update(id, true, |c| {
                    c.style = WidgetStyle::default();
                    c.background = true;
                });
                let ed = ed.clone();
                glib::idle_add_local_once(move || ed.refresh_settings());
            });
        }
        header.append(&reset);
        page.append(&header);

        // Kind-specific options.
        let opts = cfg.kind.options();
        if !opts.is_empty() {
            let sec = Section::new(page, cfg.kind.name());
            for o in opts {
                let w = self.option_control(cfg, o);
                if !o.tip.is_empty() {
                    w.set_tooltip_text(Some(o.tip));
                }
                sec.row(o.label, &w);
            }
        }

        // Background.
        let sec = Section::new(page, "Background");
        let show = switch(cfg.background);
        sec.row("Show background", &show);
        let mut deps: Vec<gtk::Widget> = Vec::new();
        let ed = self.clone();
        let color = color_picker(&st.bg_color, move |c| ed.restyle(id, |s| s.bg_color = c));
        deps.push(sec.row("Color", &color).upcast());
        deps.push(color.upcast());
        let opacity = pct_scale(st.bg_opacity, 0.0);
        opacity.set_tooltip_text(Some("0% = fully transparent"));
        {
            let ed = self.clone();
            opacity.connect_value_changed(move |s| {
                let v = s.value() / 100.0;
                ed.restyle(id, |st| st.bg_opacity = v);
            });
        }
        deps.push(sec.row("Opacity", &opacity).upcast());
        deps.push(opacity.upcast());
        for w in &deps {
            w.set_sensitive(cfg.background);
        }
        {
            let ed = self.clone();
            show.connect_active_notify(move |sw| {
                let on = sw.is_active();
                for w in &deps {
                    w.set_sensitive(on);
                }
                ed.update(id, false, |c| c.background = on);
            });
        }

        // Shape.
        let sec = Section::new(page, "Shape");
        let radius = spin(0.0, 200.0, 1.0, st.corner_radius as f64, 0);
        {
            let ed = self.clone();
            radius.connect_value_changed(move |s| {
                let v = s.value() as i32;
                ed.restyle(id, |st| st.corner_radius = v);
            });
        }
        sec.row("Corner rounding", &radius);
        let padding = spin(0.0, 80.0, 1.0, st.padding as f64, 0);
        {
            let ed = self.clone();
            padding.connect_value_changed(move |s| {
                let v = s.value() as i32;
                ed.restyle(id, |st| st.padding = v);
            });
        }
        sec.row("Padding", &padding);
        let border = spin(0.0, 16.0, 1.0, st.border_width as f64, 0);
        {
            let ed = self.clone();
            border.connect_value_changed(move |s| {
                let v = s.value() as i32;
                ed.restyle(id, |st| st.border_width = v);
            });
        }
        sec.row("Border width", &border);
        let ed = self.clone();
        let bcolor = color_picker(&st.border_color, move |c| ed.restyle(id, |s| s.border_color = c));
        sec.row("Border color", &bcolor);

        // Text.
        if cfg.kind.has_text() {
            let sec = Section::new(page, "Text");

            let names = self.font_families();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let font = gtk::DropDown::from_strings(&refs);
            font.set_expression(Some(gtk::PropertyExpression::new(
                gtk::StringObject::static_type(),
                None::<gtk::Expression>,
                "string",
            )));
            font.set_enable_search(true);
            font.set_selected(names.iter().position(|n| *n == st.font_family).unwrap_or(0) as u32);
            {
                let ed = self.clone();
                font.connect_selected_notify(move |d| {
                    let i = d.selected() as usize;
                    let family = if i == 0 { String::new() } else { names.get(i).cloned().unwrap_or_default() };
                    ed.restyle(id, |s| s.font_family = family);
                });
            }
            sec.row("Font", &font);

            let size = spin(6.0, 400.0, 1.0, cfg.font_size(), 0);
            {
                let ed = self.clone();
                size.connect_value_changed(move |s| {
                    let v = s.value();
                    ed.restyle(id, |st| st.font_size = v);
                });
            }
            sec.row("Size", &size);

            const WEIGHTS: [(i32, &str); 6] =
                [(300, "Light"), (400, "Regular"), (500, "Medium"), (600, "Semibold"), (700, "Bold"), (800, "Heavy")];
            let labels: Vec<&str> = WEIGHTS.iter().map(|(_, l)| *l).collect();
            let weight = gtk::DropDown::from_strings(&labels);
            let cur = cfg.font_weight();
            weight.set_selected(WEIGHTS.iter().position(|(w, _)| *w == cur).unwrap_or(1) as u32);
            {
                let ed = self.clone();
                weight.connect_selected_notify(move |d| {
                    let w = WEIGHTS[(d.selected() as usize).min(WEIGHTS.len() - 1)].0;
                    ed.restyle(id, |st| st.font_weight = w);
                });
            }
            sec.row("Weight", &weight);

            let italic = switch(st.italic);
            {
                let ed = self.clone();
                italic.connect_active_notify(move |s| {
                    let on = s.is_active();
                    ed.restyle(id, |st| st.italic = on);
                });
            }
            sec.row("Italic", &italic);

            let ed = self.clone();
            let tcolor = color_picker(&st.text_color, move |c| ed.restyle(id, |s| s.text_color = c));
            sec.row("Color", &tcolor);

            let shadow = switch(st.text_shadow);
            shadow.set_tooltip_text(Some("Helps text stay readable without a background"));
            {
                let ed = self.clone();
                shadow.connect_active_notify(move |s| {
                    let on = s.is_active();
                    ed.restyle(id, |st| st.text_shadow = on);
                });
            }
            sec.row("Shadow", &shadow);

            if cfg.kind.has_align() {
                const ALIGNS: [(&str, &str); 3] = [("left", "Left"), ("center", "Center"), ("right", "Right")];
                let labels: Vec<&str> = ALIGNS.iter().map(|(_, l)| *l).collect();
                let align = gtk::DropDown::from_strings(&labels);
                align.set_selected(ALIGNS.iter().position(|(a, _)| *a == st.align).unwrap_or(1) as u32);
                {
                    let ed = self.clone();
                    align.connect_selected_notify(move |d| {
                        let a = ALIGNS[(d.selected() as usize).min(2)].0.to_string();
                        ed.update(id, true, |c| c.style.align = a);
                    });
                }
                sec.row("Alignment", &align);
            }
        }

        // Behaviour.
        let sec = Section::new(page, "Behaviour");
        let wop = pct_scale(st.opacity, 0.1);
        wop.set_tooltip_text(Some("Opacity of the whole widget, content included"));
        {
            let ed = self.clone();
            wop.connect_value_changed(move |s| {
                let v = s.value() / 100.0;
                ed.restyle(id, |st| st.opacity = v);
            });
        }
        sec.row("Widget opacity", &wop);
        let top = switch(cfg.always_on_top);
        top.set_tooltip_text(Some("Show above windows (overlay layer) instead of on the desktop"));
        {
            let ed = self.clone();
            top.connect_active_notify(move |s| {
                let on = s.is_active();
                ed.update(id, false, |c| c.always_on_top = on);
            });
        }
        sec.row("Always on top", &top);
    }

    /// The control for one kind-specific option.
    fn option_control(self: &Rc<Self>, cfg: &WidgetConfig, o: &'static OptSpec) -> gtk::Widget {
        let id = cfg.id;
        let key = o.key;
        let value = cfg.option(key);
        let ed = self.clone();
        let set = move |v: String| {
            ed.update(id, true, |c| {
                c.options.insert(key.to_string(), v);
            })
        };
        match o.kind {
            OptKind::Text { wide } => {
                let entry = gtk::Entry::new();
                entry.set_text(&value);
                entry.set_width_chars(if wide { 24 } else { 14 });
                if !o.default.is_empty() {
                    entry.set_placeholder_text(Some(o.default));
                }
                on_commit(&entry, move |e| set(e.text().to_string()));
                entry.upcast()
            }
            OptKind::Number { min, max, step } => {
                let digits = if step.fract() != 0.0 { 2 } else { 0 };
                let s = spin(min, max, step, value.parse().unwrap_or(min), digits);
                s.connect_value_changed(move |s| set(format!("{}", s.value())));
                s.upcast()
            }
            OptKind::Bool => {
                let s = switch(value == "true");
                s.connect_active_notify(move |s| set(s.is_active().to_string()));
                s.upcast()
            }
            OptKind::Color => color_picker(&value, set).upcast(),
            OptKind::Choice(items) => {
                let labels: Vec<&str> = items.iter().map(|(_, l)| *l).collect();
                let d = gtk::DropDown::from_strings(&labels);
                d.set_selected(items.iter().position(|(v, _)| *v == value).unwrap_or(0) as u32);
                d.connect_selected_notify(move |d| {
                    let i = (d.selected() as usize).min(items.len() - 1);
                    set(items[i].0.to_string());
                });
                d.upcast()
            }
        }
    }

    fn build_editor_settings(self: &Rc<Self>) {
        let sec = Section::new(&self.settings, "Editor");
        let grid = spin(5.0, 200.0, 5.0, self.layout.borrow().grid_size as f64, 0);
        grid.set_tooltip_text(Some("Snapping grid, in pixels"));
        let ed = self.clone();
        grid.connect_value_changed(move |s| {
            ed.layout.borrow_mut().grid_size = s.value() as i32;
            ed.grid.queue_draw();
            ed.mark_dirty();
        });
        sec.row("Grid size", &grid);
    }

    /// "Default" followed by every installed family, computed once.
    fn font_families(&self) -> Rc<Vec<String>> {
        self.fonts
            .get_or_init(|| {
                let mut names: Vec<String> = self
                    .fixed
                    .pango_context()
                    .list_families()
                    .iter()
                    .map(|f| f.name().to_string())
                    .collect();
                names.sort_by_cached_key(|n| n.to_lowercase());
                names.dedup();
                names.insert(0, "Default".to_string());
                Rc::new(names)
            })
            .clone()
    }
}

/// A titled two-column block in the settings popover.
struct Section {
    grid: gtk::Grid,
    rows: Cell<i32>,
}

impl Section {
    fn new(parent: &gtk::Box, title: &str) -> Section {
        let label = gtk::Label::new(Some(title));
        label.add_css_class("section-title");
        label.set_xalign(0.0);
        parent.append(&label);
        let grid = gtk::Grid::new();
        grid.set_row_spacing(6);
        grid.set_column_spacing(16);
        parent.append(&grid);
        Section { grid, rows: Cell::new(0) }
    }

    /// Add "label  control" and return the label.
    fn row(&self, label: &str, control: &impl IsA<gtk::Widget>) -> gtk::Label {
        let n = self.rows.get();
        let l = gtk::Label::new(Some(label));
        l.set_xalign(0.0);
        l.set_hexpand(true);
        self.grid.attach(&l, 0, n, 1, 1);
        control.set_halign(gtk::Align::End);
        control.set_valign(gtk::Align::Center);
        self.grid.attach(control, 1, n, 1, 1);
        self.rows.set(n + 1);
        l
    }
}

fn spin(min: f64, max: f64, step: f64, value: f64, digits: u32) -> gtk::SpinButton {
    let s = gtk::SpinButton::with_range(min, max, step);
    s.set_digits(digits);
    s.set_value(value);
    s
}

fn switch(active: bool) -> gtk::Switch {
    let s = gtk::Switch::new();
    s.set_active(active);
    s
}

/// Percentage slider for a 0–1 value.
fn pct_scale(value: f64, min: f64) -> gtk::Scale {
    let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, min * 100.0, 100.0, 1.0);
    s.set_value(value * 100.0);
    s.set_draw_value(true);
    s.set_value_pos(gtk::PositionType::Right);
    s.set_format_value_func(|_, v| format!("{v:.0}%"));
    s.set_size_request(180, -1);
    s
}

/// Run `f` on Enter or when focus leaves, if the text changed since the last commit.
fn on_commit(entry: &gtk::Entry, f: impl Fn(&gtk::Entry) + 'static) {
    let last = Rc::new(RefCell::new(entry.text().to_string()));
    let commit = Rc::new(move |e: &gtk::Entry| {
        let text = e.text().to_string();
        if *last.borrow() != text {
            *last.borrow_mut() = text;
            f(e);
        }
    });
    let c = commit.clone();
    entry.connect_activate(move |e| c(e));
    let focus = gtk::EventControllerFocus::new();
    let weak = entry.downgrade();
    focus.connect_leave(move |_| {
        if let Some(e) = weak.upgrade() {
            commit(&e);
        }
    });
    entry.add_controller(focus);
}

const SWATCHES: [&str; 10] = [
    "#ffffff", "#f2f2f7", "#9aa0a6", "#12121a", "#000000",
    "#8ab4f8", "#81c995", "#fdd663", "#f28b82", "#c58af9",
];

/// Preset swatches plus a free-form CSS color entry (no dialogs: they'd open
/// as normal windows underneath the editor overlay).
fn color_picker(initial: &str, on_change: impl Fn(String) + 'static) -> gtk::Box {
    let on_change = Rc::new(on_change);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let swatches = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    let entry = gtk::Entry::new();
    entry.set_text(initial);
    entry.set_width_chars(14);
    entry.set_tooltip_text(Some("Any CSS color: #rrggbb, rgba(r,g,b,a), a name… (Enter to apply)"));

    for c in SWATCHES {
        let rgba = gdk::RGBA::parse(c).unwrap_or(gdk::RGBA::WHITE);
        let dot = gtk::DrawingArea::new();
        dot.set_content_width(14);
        dot.set_content_height(14);
        dot.set_draw_func(move |_, cr, w, h| {
            let r = w.min(h) as f64 / 2.0 - 0.5;
            cr.arc(w as f64 / 2.0, h as f64 / 2.0, r, 0.0, std::f64::consts::TAU);
            cr.set_source_rgba(rgba.red() as f64, rgba.green() as f64, rgba.blue() as f64, 1.0);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(0.6, 0.6, 0.6, 0.7);
            cr.set_line_width(1.0);
            let _ = cr.stroke();
        });
        let b = gtk::Button::new();
        b.add_css_class("swatch");
        b.add_css_class("flat");
        b.set_tooltip_text(Some(c));
        b.set_child(Some(&dot));
        let entry = entry.clone();
        let f = on_change.clone();
        b.connect_clicked(move |_| {
            entry.set_text(c);
            entry.remove_css_class("error");
            f(c.to_string());
        });
        swatches.append(&b);
    }

    let f = on_change.clone();
    on_commit(&entry, move |e| {
        let text = e.text().trim().to_string();
        if gdk::RGBA::parse(&text).is_ok() {
            e.remove_css_class("error");
            f(text);
        } else {
            e.add_css_class("error");
        }
    });
    col.append(&swatches);
    col.append(&entry);
    col
}

fn build_bar(ed: &Rc<Editor>) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    bar.add_css_class("edit-bar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::Start);
    bar.set_margin_top(36);
    bar.set_margin_bottom(36);

    // Add widget
    let names: Vec<&str> = WidgetKind::ALL.iter().map(|k| k.name()).collect();
    let kinds = gtk::DropDown::from_strings(&names);
    let add = gtk::Button::with_label("Add");
    add.add_css_class("suggested-action");
    {
        let ed = ed.clone();
        let kinds = kinds.clone();
        add.connect_clicked(move |_| {
            let i = kinds.selected() as usize;
            ed.add(WidgetKind::ALL[i.min(WidgetKind::ALL.len() - 1)]);
        });
    }
    bar.append(&kinds);
    bar.append(&add);
    bar.append(&gtk::Separator::new(gtk::Orientation::Vertical));

    // Selection + the one settings button.
    ed.sel_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    ed.sel_label.set_max_width_chars(48);
    bar.append(&ed.sel_label);

    let popover = gtk::Popover::new();
    popover.add_css_class("settings-popover");
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_propagate_natural_height(true);
    scroll.set_propagate_natural_width(true);
    scroll.set_max_content_height(620);
    ed.settings.set_margin_top(10);
    ed.settings.set_margin_bottom(10);
    ed.settings.set_margin_start(12);
    ed.settings.set_margin_end(12);
    ed.settings.set_size_request(360, -1);
    scroll.set_child(Some(&ed.settings));
    popover.set_child(Some(&scroll));
    ed.settings_btn.set_icon_name("emblem-system-symbolic");
    ed.settings_btn.set_tooltip_text(Some("Settings"));
    ed.settings_btn.set_popover(Some(&popover));
    {
        // Build the content right before it shows, if the selection changed.
        let ed = ed.clone();
        popover.connect_show(move |_| {
            if ed.settings_stale.get() {
                ed.build_settings();
            }
        });
    }
    bar.append(&ed.settings_btn);

    ed.delete_btn.set_tooltip_text(Some("Delete selected widget (Del)"));
    ed.delete_btn.add_css_class("destructive-action");
    ed.delete_btn.set_sensitive(false);
    {
        let ed = ed.clone();
        ed.delete_btn.clone().connect_clicked(move |_| {
            if let Some(id) = ed.selected.get() {
                ed.delete(id);
            }
        });
    }
    bar.append(&ed.delete_btn);
    bar.append(&gtk::Separator::new(gtk::Orientation::Vertical));

    // Flip the bar between top and bottom so it never hides widgets.
    let flip = gtk::Button::from_icon_name("object-flip-vertical-symbolic");
    flip.set_tooltip_text(Some("Move bar to the other edge"));
    {
        let bar = bar.clone();
        flip.connect_clicked(move |_| {
            let to_top = bar.valign() != gtk::Align::Start;
            bar.set_valign(if to_top { gtk::Align::Start } else { gtk::Align::End });
            // GtkOverlay places overlay children in its own size_allocate, which
            // a valign change alone doesn't re-run; queue_resize propagates up
            // to the overlay so the bar moves now, not on the next relayout.
            bar.queue_resize();
            popover.set_position(if to_top { gtk::PositionType::Bottom } else { gtk::PositionType::Top });
        });
    }
    bar.append(&flip);

    ed.status.add_css_class("dim");
    ed.status.set_width_chars(8);
    bar.append(&ed.status);

    let save = gtk::Button::with_label("Save");
    {
        let ed = ed.clone();
        save.connect_clicked(move |_| ed.save());
    }
    bar.append(&save);

    let done = gtk::Button::with_label("Done");
    done.add_css_class("suggested-action");
    done.set_tooltip_text(Some("Save and close the editor"));
    {
        let ed = ed.clone();
        done.connect_clicked(move |_| {
            ed.save();
            if !ed.dirty.get() {
                ed.app.quit();
            }
        });
    }
    bar.append(&done);

    let cancel = gtk::Button::with_label("Cancel");
    cancel.set_tooltip_text(Some("Close without saving (Esc)"));
    {
        let ed = ed.clone();
        cancel.connect_clicked(move |_| ed.app.quit());
    }
    bar.append(&cancel);

    bar
}

fn draw_grid(cr: &gtk::cairo::Context, w: i32, h: i32, grid: i32) {
    let g = grid.max(2) as f64;
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.35);
    let _ = cr.paint();
    cr.set_line_width(1.0);
    let mut i = 0;
    let mut pos = 0.0;
    while pos <= w.max(h) as f64 {
        let major = i % 5 == 0;
        cr.set_source_rgba(1.0, 1.0, 1.0, if major { 0.14 } else { 0.05 });
        if pos <= w as f64 {
            cr.move_to(pos + 0.5, 0.0);
            cr.line_to(pos + 0.5, h as f64);
        }
        if pos <= h as f64 {
            cr.move_to(0.0, pos + 0.5);
            cr.line_to(w as f64, pos + 0.5);
        }
        let _ = cr.stroke();
        pos += g;
        i += 1;
    }
}
