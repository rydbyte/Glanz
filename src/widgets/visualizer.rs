//! Audio visualizer driven by `cava` in raw ASCII mode: one line per frame,
//! `bars` values from 0 to 1000 separated by ';'.
//!
//! Each widget runs its own cava, which is killed when the widget goes away.
use crate::config::WidgetConfig;
use gtk::prelude::*;
use gtk::{cairo, gdk, gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Bars,
    Mirror,
    Wave,
}

struct Look {
    style: Style,
    color: gdk::RGBA,
    top: Option<gdk::RGBA>,
    gap: f64,
    rounded: bool,
}

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let bars = cfg.option("bars").parse::<f64>().map_or(32, |v| v as u32).clamp(4, 256);
    let fps = cfg.option("framerate").parse::<f64>().map_or(60, |v| v as u32).clamp(10, 144);
    let look = Look {
        style: match cfg.option("style").as_str() {
            "mirror" => Style::Mirror,
            "wave" => Style::Wave,
            _ => Style::Bars,
        },
        color: super::color_option(cfg, "color"),
        top: cfg.option_bool("gradient").then(|| super::color_option(cfg, "color2")),
        gap: cfg.option("gap").parse().unwrap_or(2.0f64).max(0.0),
        rounded: cfg.option_bool("rounded"),
    };

    let area = gtk::DrawingArea::new();
    area.add_css_class("visualizer");
    area.set_hexpand(true);
    area.set_vexpand(true);
    let values: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(vec![0.0; bars as usize]));
    {
        let values = values.clone();
        area.set_draw_func(move |_, cr, w, h| draw(cr, w as f64, h as f64, &values.borrow(), &look));
    }

    match start_cava(bars, fps) {
        Ok(proc) => {
            // Kill cava as soon as the widget leaves the screen.
            {
                let proc = proc.clone();
                area.connect_unrealize(move |_| proc.force_exit());
            }
            let weak = area.downgrade();
            glib::spawn_future_local(async move {
                let Some(out) = proc.stdout_pipe() else { return };
                let stream = gio::DataInputStream::new(&out);
                loop {
                    let line = match stream.read_line_utf8_future(glib::Priority::DEFAULT).await {
                        Ok(Some(line)) => line,
                        _ => break, // cava exited
                    };
                    // Don't keep the widget alive across the await above.
                    let Some(area) = weak.upgrade() else {
                        proc.force_exit();
                        break;
                    };
                    let mut v = values.borrow_mut();
                    v.clear();
                    v.extend(
                        line.split(';')
                            .filter(|s| !s.is_empty())
                            .map(|s| s.trim().parse::<f64>().unwrap_or(0.0) / 1000.0),
                    );
                    drop(v);
                    area.queue_draw();
                }
            });
        }
        Err(e) => {
            eprintln!("glanz: visualizer needs cava: {e}");
            area.set_tooltip_text(Some("Install cava to use the visualizer"));
        }
    }
    area.upcast()
}

fn start_cava(bars: u32, fps: u32) -> Result<gio::Subprocess, glib::Error> {
    let dir = glib::user_runtime_dir().join("glanz");
    let _ = std::fs::create_dir_all(&dir);
    // One file per setting combination; cava reads it once at startup.
    let path = dir.join(format!("cava-{bars}-{fps}.conf"));
    let conf = format!(
        "[general]\nframerate = {fps}\nbars = {bars}\nsleep_timer = 2\n\n\
         [output]\nmethod = raw\nraw_target = /dev/stdout\ndata_format = ascii\n\
         ascii_max_range = 1000\nbar_delimiter = 59\nframe_delimiter = 10\n\
         channels = mono\nmono_option = average\n\n\
         [smoothing]\nnoise_reduction = 77\n"
    );
    if std::fs::read_to_string(&path).ok().as_deref() != Some(conf.as_str()) {
        std::fs::write(&path, conf).map_err(|e| glib::Error::new(gio::IOErrorEnum::Failed, &e.to_string()))?;
    }
    super::spawn_piped(&["cava", "-p", &path.to_string_lossy()])
}

fn source(cr: &cairo::Context, look: &Look, h: f64) {
    let c = look.color;
    match look.top {
        Some(t) => {
            let g = cairo::LinearGradient::new(0.0, h, 0.0, 0.0);
            g.add_color_stop_rgba(0.0, c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64);
            g.add_color_stop_rgba(1.0, t.red() as f64, t.green() as f64, t.blue() as f64, t.alpha() as f64);
            let _ = cr.set_source(&g);
        }
        None => cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64),
    }
}

fn bar(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, rounded: bool) {
    if !rounded || w < 2.0 || h < 2.0 {
        cr.rectangle(x, y, w, h);
        return;
    }
    let r = (w / 2.0).min(h / 2.0);
    use std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn draw(cr: &cairo::Context, w: f64, h: f64, values: &[f64], look: &Look) {
    let n = values.len();
    if n == 0 {
        return;
    }
    source(cr, look, h);
    match look.style {
        Style::Bars | Style::Mirror => {
            let gap = look.gap.min(w / n as f64 * 0.8);
            let bw = ((w - gap * (n - 1) as f64) / n as f64).max(1.0);
            for (i, &v) in values.iter().enumerate() {
                let bh = (v.clamp(0.0, 1.0) * h).max(bw.min(2.0));
                let x = i as f64 * (bw + gap);
                let y = if look.style == Style::Mirror { (h - bh) / 2.0 } else { h - bh };
                bar(cr, x, y, bw, bh, look.rounded);
            }
            let _ = cr.fill();
        }
        Style::Wave => {
            let step = if n > 1 { w / (n - 1) as f64 } else { w };
            let pt = |i: usize| (i as f64 * step, h - values[i].clamp(0.0, 1.0) * (h - 2.0) - 1.0);
            // Smooth curve through the midpoints between samples.
            let trace = |cr: &cairo::Context| {
                let (x0, y0) = pt(0);
                cr.move_to(x0, y0);
                for i in 1..n {
                    let (px, py) = pt(i - 1);
                    let (x, y) = pt(i);
                    let mx = (px + x) / 2.0;
                    cr.curve_to(mx, py, mx, y, x, y);
                }
            };
            trace(cr);
            cr.line_to(w, h);
            cr.line_to(0.0, h);
            cr.close_path();
            let _ = cr.save();
            cr.push_group();
            source(cr, look, h);
            let _ = cr.fill_preserve();
            let _ = cr.pop_group_to_source();
            let _ = cr.paint_with_alpha(0.35);
            let _ = cr.restore();
            cr.new_path();
            trace(cr);
            source(cr, look, h);
            cr.set_line_width(2.0);
            cr.set_line_join(cairo::LineJoin::Round);
            let _ = cr.stroke();
        }
    }
}
