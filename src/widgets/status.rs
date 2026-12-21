//! Battery and network status: charge, time left, Wi-Fi name and signal or
//! wired link, and live download/upload speed. Reads /sys and /proc; the
//! Wi-Fi name comes from `iw` (no scan) every 15 seconds.
use crate::config::WidgetConfig;
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

const INTERVAL: u32 = 2;

struct Item {
    row: gtk::Box,
    icon: gtk::Image,
    label: gtk::Label,
}

fn item(parent: &gtk::Box, icon: &str, show_icon: bool) -> Item {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let icon = gtk::Image::from_icon_name(icon);
    let label = gtk::Label::new(Some("…"));
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if show_icon {
        row.append(&icon);
    }
    row.append(&label);
    parent.append(&row);
    Item { row, icon, label }
}

#[derive(Default)]
struct Net {
    /// (interface, rx bytes, tx bytes) from the previous sample.
    last: RefCell<Option<(String, u64, u64)>>,
    ssid: RefCell<(String, String)>, // (interface, ssid)
    ticks: Cell<u32>,
}

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let vertical = cfg.option("layout") == "column";
    let root = gtk::Box::new(
        if vertical { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal },
        if vertical { 4 } else { 16 },
    );
    root.add_css_class("status");
    root.set_halign(gtk::Align::Center);
    root.set_valign(gtk::Align::Center);
    let show_icons = cfg.option_bool("show_icons");

    let battery = battery_dir().filter(|_| cfg.option_bool("show_battery"));
    let bat = battery.as_ref().map(|_| item(&root, "battery-missing-symbolic", show_icons));
    let net = cfg.option_bool("show_network").then(|| item(&root, "network-offline-symbolic", show_icons));
    let speed = cfg.option_bool("show_speed").then(|| item(&root, "network-transmit-receive-symbolic", show_icons));
    let show_time = cfg.option_bool("show_time_left");

    if root.first_child().is_none() {
        let l = gtk::Label::new(Some(if cfg.option_bool("show_battery") { "No battery found" } else { "Nothing selected" }));
        l.add_css_class("dim");
        root.append(&l);
        return root.upcast();
    }

    let state = Rc::new(Net::default());
    super::every(&root, INTERVAL, move |_| {
        if let (Some(dir), Some(bat)) = (&battery, &bat) {
            update_battery(dir, bat, show_time);
        }
        if net.is_some() || speed.is_some() {
            update_network(&state, net.as_ref(), speed.as_ref());
        }
    });
    root.upcast()
}

// ----- battery ------------------------------------------------------------

fn battery_dir() -> Option<PathBuf> {
    std::fs::read_dir("/sys/class/power_supply").ok()?.flatten().map(|e| e.path()).find(|p| {
        std::fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == "Battery")
            && std::fs::read_to_string(p.join("present")).map_or(true, |v| v.trim() == "1")
    })
}

fn read(dir: &Path, f: &str) -> Option<String> {
    std::fs::read_to_string(dir.join(f)).ok().map(|s| s.trim().to_string())
}

fn read_f(dir: &Path, f: &str) -> Option<f64> {
    read(dir, f)?.parse().ok()
}

fn update_battery(dir: &Path, it: &Item, show_time: bool) {
    let Some(pct) = read_f(dir, "capacity") else { return };
    let status = read(dir, "status").unwrap_or_default();
    let charging = status == "Charging";
    let full = status == "Full" || (status == "Not charging" && pct >= 95.0);

    // Hours left: energy (µWh / µW) or charge (µAh / µA), whichever exists.
    let (now, full_cap, rate) = match (read_f(dir, "energy_now"), read_f(dir, "power_now")) {
        (Some(e), Some(p)) => (e, read_f(dir, "energy_full"), p),
        _ => (
            read_f(dir, "charge_now").unwrap_or(0.0),
            read_f(dir, "charge_full"),
            read_f(dir, "current_now").unwrap_or(0.0),
        ),
    };
    let hours = if rate <= 0.0 || full {
        None
    } else if charging {
        full_cap.map(|f| (f - now).max(0.0) / rate)
    } else {
        Some(now / rate)
    };

    let mut text = format!("{pct:.0}%");
    if full {
        text.push_str(" · Full");
    } else if let Some(h) = hours.filter(|h| show_time && *h < 48.0) {
        let mins = (h * 60.0).round() as u32;
        let t = if mins >= 60 { format!("{}h {:02}m", mins / 60, mins % 60) } else { format!("{mins}m") };
        text.push_str(&if charging { format!(" · {t} to full") } else { format!(" · {t} left") });
    } else if charging {
        text.push_str(" · Charging");
    }
    set_text(&it.label, &text);
    it.row.set_tooltip_text(Some(&format!("Battery: {status}")));

    let level = ((pct / 10.0).round() * 10.0).clamp(0.0, 100.0) as u32;
    let icon = if full {
        "battery-level-100-charged-symbolic".to_string()
    } else if charging {
        format!("battery-level-{level}-charging-symbolic")
    } else {
        format!("battery-level-{level}-symbolic")
    };
    it.icon.set_icon_name(Some(&icon));
}

// ----- network ------------------------------------------------------------

fn set_text(l: &gtk::Label, t: &str) {
    if l.text() != t {
        l.set_text(t);
    }
}

/// The active interface: a connected Wi-Fi first, then any other link that's up.
fn active_iface() -> Option<(String, bool)> {
    let mut ifaces: Vec<(String, bool)> = std::fs::read_dir("/sys/class/net")
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let p = e.path();
            let up = std::fs::read_to_string(p.join("operstate")).is_ok_and(|s| s.trim() == "up");
            // Skip loopback and virtual links (docker, bridges, VPN tunnels).
            (up && name != "lo" && p.join("device").exists()).then(|| (name, p.join("wireless").exists()))
        })
        .collect();
    ifaces.sort_by_key(|(_, wifi)| !wifi);
    ifaces.into_iter().next()
}

/// Wi-Fi link quality in percent, from /proc/net/wireless.
fn wifi_signal(iface: &str) -> Option<f64> {
    let text = std::fs::read_to_string("/proc/net/wireless").ok()?;
    let line = text.lines().find(|l| l.trim_start().starts_with(&format!("{iface}:")))?;
    let q: f64 = line.split_whitespace().nth(2)?.trim_end_matches('.').parse().ok()?;
    Some((q / 70.0 * 100.0).clamp(0.0, 100.0))
}

fn bytes(iface: &str) -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/net/dev").ok()?;
    let line = text.lines().find(|l| l.trim_start().starts_with(&format!("{iface}:")))?;
    let mut f = line.split(':').nth(1)?.split_whitespace();
    let rx = f.next()?.parse().ok()?;
    let tx = f.nth(7)?.parse().ok()?;
    Some((rx, tx))
}

fn rate(bps: f64) -> String {
    if bps >= 1e6 {
        format!("{:.1} MB/s", bps / 1e6)
    } else if bps >= 1e3 {
        format!("{:.0} KB/s", bps / 1e3)
    } else {
        format!("{bps:.0} B/s")
    }
}

fn update_network(s: &Rc<Net>, net: Option<&Item>, speed: Option<&Item>) {
    let Some((iface, wifi)) = active_iface() else {
        if let Some(n) = net {
            set_text(&n.label, "Offline");
            n.icon.set_icon_name(Some("network-offline-symbolic"));
        }
        if let Some(sp) = speed {
            set_text(&sp.label, "–");
        }
        s.last.replace(None);
        return;
    };

    if let Some(n) = net {
        if wifi {
            let signal = wifi_signal(&iface).unwrap_or(0.0);
            let icon = match signal {
                v if v > 75.0 => "network-wireless-signal-excellent-symbolic",
                v if v > 50.0 => "network-wireless-signal-good-symbolic",
                v if v > 25.0 => "network-wireless-signal-ok-symbolic",
                v if v > 0.0 => "network-wireless-signal-weak-symbolic",
                _ => "network-wireless-signal-none-symbolic",
            };
            n.icon.set_icon_name(Some(icon));
            // Refresh the network name on interface change or every 15s.
            let ticks = s.ticks.get();
            s.ticks.set(ticks.wrapping_add(1));
            if s.ssid.borrow().0 != iface || ticks.is_multiple_of((15 / INTERVAL).max(1)) {
                let (s2, n_label, iface2) = (s.clone(), n.label.clone(), iface.clone());
                glib::spawn_future_local(async move {
                    let out = super::run_output(&["iw", "dev", &iface2, "link"]).await.unwrap_or_default();
                    let ssid = out
                        .lines()
                        .find_map(|l| l.trim().strip_prefix("SSID: "))
                        .unwrap_or("Wi-Fi")
                        .to_string();
                    *s2.ssid.borrow_mut() = (iface2, ssid.clone());
                    set_text(&n_label, &ssid);
                });
            } else {
                let ssid = s.ssid.borrow().1.clone();
                set_text(&n.label, &ssid);
            }
            n.row.set_tooltip_text(Some(&format!("{iface} · signal {signal:.0}%")));
        } else {
            n.icon.set_icon_name(Some("network-wired-symbolic"));
            set_text(&n.label, "Wired");
            n.row.set_tooltip_text(Some(&iface));
        }
    }

    if let Some(sp) = speed {
        let now = bytes(&iface);
        let prev = s.last.replace(now.map(|(rx, tx)| (iface.clone(), rx, tx)));
        let text = match (prev, now) {
            (Some((pi, prx, ptx)), Some((rx, tx))) if pi == iface => {
                let secs = INTERVAL as f64;
                format!("↓ {}  ↑ {}", rate(rx.saturating_sub(prx) as f64 / secs), rate(tx.saturating_sub(ptx) as f64 / secs))
            }
            _ => "↓ –  ↑ –".to_string(),
        };
        set_text(&sp.label, &text);
    }
}
