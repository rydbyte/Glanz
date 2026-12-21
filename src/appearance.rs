//! Per-widget styling: one generated stylesheet with a `.wid-<id>` rule set
//! per widget. It sits above the built-in CSS and below the user's style.css.

use crate::config::{Layout, WidgetConfig, WidgetKind, WidgetStyle};
use gtk::gdk;
use std::cell::RefCell;
use std::fmt::Write;

thread_local! {
    static PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

/// Regenerate the stylesheet for every widget in the layout.
pub fn apply(layout: &Layout) {
    let css: String = layout.widgets.iter().map(widget_css).collect();
    PROVIDER.with(|p| {
        let mut p = p.borrow_mut();
        if p.is_none() {
            let Some(display) = gdk::Display::default() else { return };
            let provider = gtk::CssProvider::new();
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
            *p = Some(provider);
        }
        if let Some(provider) = p.as_ref() {
            provider.load_from_string(&css);
        }
    });
}

/// Parse a CSS color, falling back to `fallback` so bad input can't break the sheet.
pub fn parse_color(s: &str, fallback: &str) -> gdk::RGBA {
    gdk::RGBA::parse(s.trim())
        .or_else(|_| gdk::RGBA::parse(fallback))
        .unwrap_or(gdk::RGBA::WHITE)
}

fn widget_css(cfg: &WidgetConfig) -> String {
    let s = &cfg.style;
    let d = WidgetStyle::default();
    let id = cfg.id;
    let mut css = String::new();

    let background = if cfg.background {
        let c = parse_color(&s.bg_color, &d.bg_color);
        let c = gdk::RGBA::new(c.red(), c.green(), c.blue(), s.bg_opacity.clamp(0.0, 1.0) as f32);
        format!("background-color: {c};")
    } else {
        "background: none;".to_string()
    };
    let border = if s.border_width > 0 {
        format!("border: {}px solid {};", s.border_width, parse_color(&s.border_color, &d.border_color))
    } else {
        "border: none;".to_string()
    };
    let family = s.font_family.replace(['"', '\\', ';', '{', '}'], "");
    let family = if family.trim().is_empty() { String::new() } else { format!("font-family: \"{family}\";") };
    let text = parse_color(&s.text_color, &d.text_color);
    let radius = s.corner_radius.max(0);

    let _ = writeln!(
        css,
        ".wid-{id} {{ {background} {border} border-radius: {radius}px; padding: {pad}px; \
         opacity: {opacity:.2}; color: {text}; {family} font-style: {style}; }}",
        // The album-cover layout runs the art edge to edge.
        pad = if cfg.kind == WidgetKind::Media && cfg.option("layout") == "cover" { 0 } else { s.padding.max(0) },
        opacity = s.opacity.clamp(0.05, 1.0),
        style = if s.italic { "italic" } else { "normal" },
    );
    let shadow = if s.text_shadow {
        "text-shadow: 0 1px 3px rgba(0,0,0,0.85); -gtk-icon-shadow: 0 1px 3px rgba(0,0,0,0.85);"
    } else {
        "text-shadow: none; -gtk-icon-shadow: none;"
    };
    let _ = writeln!(
        css,
        ".wid-{id} label, .wid-{id} button, .wid-{id} image {{ font-size: {size:.1}px; \
         font-weight: {weight}; color: {text}; {shadow} }}",
        size = cfg.font_size(),
        weight = cfg.font_weight(),
    );
    if cfg.kind == WidgetKind::Clock {
        let _ = writeln!(
            css,
            ".wid-{id} .clock-date {{ font-size: {:.1}px; font-weight: 400; }}",
            (cfg.font_size() * 0.38).max(9.0),
        );
    }
    if cfg.kind == WidgetKind::Media {
        let _ = writeln!(
            css,
            ".wid-{id} .media-time {{ font-size: {:.1}px; font-feature-settings: \"tnum\"; }}\n\
             .wid-{id} .media-title {{ font-weight: 700; }}\n\
             .wid-{id} .media-art {{ border-radius: {}px; }}",
            (cfg.font_size() * 0.8).max(8.0),
            (radius - 4).clamp(0, 12),
        );
    }
    if cfg.kind == WidgetKind::Calendar {
        let hl = parse_color(&cfg.option("highlight_color"), "#8ab4f8");
        // Dark text on light highlights, light text on dark ones.
        let luma = 0.2126 * hl.red() + 0.7152 * hl.green() + 0.0722 * hl.blue();
        let on_hl = if luma > 0.55 { "#111318" } else { "#ffffff" };
        let size = cfg.font_size();
        let _ = writeln!(
            css,
            ".wid-{id} .cal-header {{ font-weight: 700; }}\n\
             .wid-{id} .cal-dayname, .wid-{id} .cal-week {{ font-size: {small:.1}px; font-weight: 600; }}\n\
             .wid-{id} .cal-cell {{ min-width: {cell:.0}px; min-height: {cell:.0}px; }}\n\
             .wid-{id} .cal-today {{ background-color: {hl}; color: {on_hl}; font-weight: 700; border-radius: 999px; text-shadow: none; }}",
            small = (size * 0.75).max(8.0),
            cell = size * 1.9,
        );
    }
    if cfg.kind == WidgetKind::Button {
        let _ = writeln!(css, ".wid-{id} button {{ border-radius: {}px; }}", (radius - 4).max(0));
    }
    // Editor outline follows the widget's corners.
    let _ = writeln!(css, ".wid-frame-{id} .frame-border {{ border-radius: {radius}px; }}");
    css
}
