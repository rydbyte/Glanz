//! System monitor: CPU, memory and CPU temperature from /proc and /sys, plus
//! NVIDIA GPU load via `nvidia-smi` (off by default: polling can keep a
//! hybrid laptop's GPU awake).
//!
//! Styles: bars, rings, or graphs of the last minute.
use crate::config::WidgetConfig;
use gtk::prelude::*;
use gtk::{cairo, gdk, glib};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

const HISTORY: usize = 60;

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Bars,
    Rings,
    Graph,
}

#[derive(Clone, Copy, PartialEq)]
enum Metric {
    Cpu,
    Ram,
    Temp,
    Gpu,
}

impl Metric {
    fn name(self) -> &'static str {
        match self {
            Metric::Cpu => "CPU",
            Metric::Ram => "RAM",
            Metric::Temp => "Temp",
            Metric::Gpu => "GPU",
        }
    }
}

struct Meter {
    metric: Metric,
    value: gtk::Label,
    area: gtk::DrawingArea,
    history: Rc<RefCell<VecDeque<f64>>>,
}

impl Meter {
    fn set(&self, frac: f64, text: &str, tip: &str) {
        let mut h = self.history.borrow_mut();
        let frac = frac.clamp(0.0, 1.0);
        if h.is_empty() {
            // Start the graph as a flat line at the first reading rather
            // than a sliver at the right edge.
            h.extend(std::iter::repeat_n(frac, HISTORY - 1));
        }
        h.push_back(frac);
        while h.len() > HISTORY {
            h.pop_front();
        }
        drop(h);
        if self.value.text() != text {
            self.value.set_text(text);
        }
        self.value.set_tooltip_text(Some(tip));
        self.area.queue_draw();
    }
}

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let style = match cfg.option("style").as_str() {
        "rings" => Style::Rings,
        "graph" => Style::Graph,
        _ => Style::Bars,
    };
    let accent = super::color_option(cfg, "accent");
    let metrics: Vec<Metric> = [
        (Metric::Cpu, "show_cpu"),
        (Metric::Ram, "show_ram"),
        (Metric::Temp, "show_temp"),
        (Metric::Gpu, "show_gpu"),
    ]
    .into_iter()
    .filter(|(_, key)| cfg.option_bool(key))
    .map(|(m, _)| m)
    .collect();

    let root = gtk::Box::new(
        if style == Style::Rings { gtk::Orientation::Horizontal } else { gtk::Orientation::Vertical },
        if style == Style::Bars { 6 } else { 8 },
    );
    root.add_css_class("sysmon");
    root.set_homogeneous(style != Style::Bars);
    if style == Style::Bars {
        root.set_valign(gtk::Align::Center);
    }

    let meters: Vec<Meter> = metrics.iter().map(|&m| meter(&root, m, style, accent)).collect();
    if meters.is_empty() {
        let l = gtk::Label::new(Some("Nothing selected"));
        l.add_css_class("dim");
        root.append(&l);
        return root.upcast();
    }

    let interval: u32 = cfg.option("interval").parse::<f64>().map_or(2, |v| v as u32).max(1);
    let sampler = Rc::new(Sampler::default());
    let meters = Rc::new(meters);
    super::every(&root, interval, move |_| sample(&sampler, &meters));
    root.upcast()
}

fn meter(root: &gtk::Box, metric: Metric, style: Style, accent: gdk::RGBA) -> Meter {
    let name = gtk::Label::new(Some(metric.name()));
    name.add_css_class("sys-name");
    let value = gtk::Label::new(Some("–"));
    value.add_css_class("sys-value");
    let area = gtk::DrawingArea::new();
    let history: Rc<RefCell<VecDeque<f64>>> = Rc::default();
    {
        let history = history.clone();
        area.set_draw_func(move |_, cr, w, h| {
            let h_ = history.borrow();
            draw(cr, w as f64, h as f64, &h_, style, accent);
        });
    }

    match style {
        Style::Bars => {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            name.set_width_chars(4);
            name.set_xalign(0.0);
            area.set_content_height(8);
            area.set_hexpand(true);
            area.set_valign(gtk::Align::Center);
            value.set_width_chars(6);
            value.set_xalign(1.0);
            row.append(&name);
            row.append(&area);
            row.append(&value);
            root.append(&row);
        }
        Style::Rings => {
            let cell = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let overlay = gtk::Overlay::new();
            area.set_vexpand(true);
            area.set_hexpand(true);
            overlay.set_child(Some(&area));
            value.set_halign(gtk::Align::Center);
            value.set_valign(gtk::Align::Center);
            overlay.add_overlay(&value);
            overlay.set_vexpand(true);
            cell.append(&overlay);
            cell.append(&name);
            root.append(&cell);
        }
        Style::Graph => {
            let cell = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            name.set_xalign(0.0);
            name.set_hexpand(true);
            header.append(&name);
            header.append(&value);
            area.set_vexpand(true);
            area.set_content_height(16);
            cell.append(&header);
            cell.append(&area);
            root.append(&cell);
        }
    }
    Meter { metric, value, area, history }
}

fn set_rgba(cr: &cairo::Context, c: gdk::RGBA, alpha: f64) {
    cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64 * alpha);
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    use std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn draw(cr: &cairo::Context, w: f64, h: f64, history: &VecDeque<f64>, style: Style, accent: gdk::RGBA) {
    let v = history.back().copied().unwrap_or(0.0);
    match style {
        Style::Bars => {
            rounded_rect(cr, 0.0, 0.0, w, h, h / 2.0);
            set_rgba(cr, accent, 0.2);
            let _ = cr.fill();
            if v > 0.0 {
                rounded_rect(cr, 0.0, 0.0, (w * v).max(h), h, h / 2.0);
                set_rgba(cr, accent, 1.0);
                let _ = cr.fill();
            }
        }
        Style::Rings => {
            use std::f64::consts::PI;
            let size = w.min(h);
            let lw = (size * 0.1).max(3.0);
            let r = size / 2.0 - lw / 2.0 - 1.0;
            let (cx, cy) = (w / 2.0, h / 2.0);
            cr.set_line_width(lw);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.arc(cx, cy, r, 0.0, 2.0 * PI);
            set_rgba(cr, accent, 0.2);
            let _ = cr.stroke();
            if v > 0.0 {
                cr.arc(cx, cy, r, -PI / 2.0, -PI / 2.0 + 2.0 * PI * v);
                set_rgba(cr, accent, 1.0);
                let _ = cr.stroke();
            }
        }
        Style::Graph => {
            if history.len() < 2 {
                return;
            }
            let step = w / (HISTORY - 1) as f64;
            let x0 = w - step * (history.len() - 1) as f64;
            let y = |v: f64| h - v * (h - 2.0) - 1.0;
            cr.move_to(x0, h);
            for (i, &v) in history.iter().enumerate() {
                cr.line_to(x0 + i as f64 * step, y(v));
            }
            cr.line_to(w, h);
            cr.close_path();
            set_rgba(cr, accent, 0.25);
            let _ = cr.fill();
            for (i, &v) in history.iter().enumerate() {
                let x = x0 + i as f64 * step;
                if i == 0 { cr.move_to(x, y(v)) } else { cr.line_to(x, y(v)) }
            }
            cr.set_line_width(1.5);
            cr.set_line_join(cairo::LineJoin::Round);
            set_rgba(cr, accent, 1.0);
            let _ = cr.stroke();
        }
    }
}

// ----- sampling ---------------------------------------------------------

#[derive(Default)]
struct Sampler {
    /// (idle, total) jiffies from the previous /proc/stat read.
    cpu: Cell<(u64, u64)>,
    /// Where the CPU temperature is read from, found once.
    temp_path: RefCell<Option<Option<PathBuf>>>,
}

fn sample(s: &Rc<Sampler>, meters: &Rc<Vec<Meter>>) {
    for m in meters.iter() {
        match m.metric {
            Metric::Cpu => {
                if let Some(f) = cpu(s) {
                    m.set(f, &format!("{:.0}%", f * 100.0), "CPU usage, all cores");
                }
            }
            Metric::Ram => {
                if let Some((used, total)) = ram() {
                    let gb = |kb: u64| kb as f64 / 1024.0 / 1024.0;
                    m.set(
                        used as f64 / total as f64,
                        &format!("{:.1}G", gb(used)),
                        &format!("{:.1} of {:.1} GB used", gb(used), gb(total)),
                    );
                }
            }
            Metric::Temp => {
                let path = s.temp_path.borrow_mut().get_or_insert_with(find_temp).clone();
                if let Some(c) = path.and_then(|p| read_num(&p)).map(|mc| mc / 1000.0) {
                    m.set(c / 100.0, &format!("{c:.0}°C"), "CPU package temperature");
                }
            }
            Metric::Gpu => {
                let area = m.area.downgrade();
                let value = m.value.clone();
                let history = m.history.clone();
                glib::spawn_future_local(async move {
                    let out = super::run_output(&[
                        "nvidia-smi",
                        "--query-gpu=utilization.gpu",
                        "--format=csv,noheader,nounits",
                    ])
                    .await;
                    let Some(pct) = out.and_then(|o| o.lines().next()?.trim().parse::<f64>().ok()) else { return };
                    let Some(area) = area.upgrade() else { return };
                    Meter { metric: Metric::Gpu, value, area, history }.set(
                        pct / 100.0,
                        &format!("{pct:.0}%"),
                        "NVIDIA GPU usage",
                    );
                });
            }
        }
    }
}

fn cpu(s: &Sampler) -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let nums: Vec<u64> = stat.lines().next()?.split_whitespace().skip(1).take(8).filter_map(|n| n.parse().ok()).collect();
    if nums.len() < 5 {
        return None;
    }
    let idle = nums[3] + nums[4];
    let total: u64 = nums.iter().sum();
    let (pi, pt) = s.cpu.replace((idle, total));
    if pt == 0 || total <= pt {
        return None; // first sample: no delta yet
    }
    Some(1.0 - (idle - pi) as f64 / (total - pt) as f64)
}

/// (used, total) in kB.
fn ram() -> Option<(u64, u64)> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let field = |name: &str| {
        info.lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
    };
    let total = field("MemTotal:")?;
    Some((total.saturating_sub(field("MemAvailable:")?), total))
}

fn read_num(p: &std::path::Path) -> Option<f64> {
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}

/// The CPU package sensor: coretemp (Intel) / k10temp, zenpower (AMD),
/// falling back to the first thermal zone.
fn find_temp() -> Option<PathBuf> {
    let hwmons = std::fs::read_dir("/sys/class/hwmon").ok()?;
    for hw in hwmons.flatten().map(|e| e.path()) {
        let name = std::fs::read_to_string(hw.join("name")).unwrap_or_default();
        if !matches!(name.trim(), "coretemp" | "k10temp" | "zenpower" | "cpu_thermal") {
            continue;
        }
        for i in 1..=64 {
            let label = std::fs::read_to_string(hw.join(format!("temp{i}_label"))).unwrap_or_default();
            if matches!(label.trim(), "Package id 0" | "Tctl" | "Tdie") {
                return Some(hw.join(format!("temp{i}_input")));
            }
        }
        let first = hw.join("temp1_input");
        if first.exists() {
            return Some(first);
        }
    }
    let zone = PathBuf::from("/sys/class/thermal/thermal_zone0/temp");
    zone.exists().then_some(zone)
}
