//! Widget implementations. Each `build` returns a GTK widget for a config;
//! timers stop on their own once the widget is destroyed.

pub mod button;
pub mod calendar;
pub mod clock;
pub mod lyrics;
pub mod media;
pub mod status;
pub mod sticker;
pub mod sysmon;
pub mod visualizer;
pub mod volume;
pub mod weather;

use gtk::gio;
use gtk::prelude::*;

/// A launcher whose children don't inherit the renderer Glanz picked for itself.
fn launcher(flags: gio::SubprocessFlags) -> gio::SubprocessLauncher {
    let launcher = gio::SubprocessLauncher::new(flags);
    if crate::FORCED_RENDERER.load(std::sync::atomic::Ordering::Relaxed) {
        launcher.unsetenv("GSK_RENDERER");
    }
    launcher
}

/// Run a program and return its stdout, without blocking the UI.
pub async fn run_output(argv: &[&str]) -> Option<String> {
    let argv: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    let proc = launcher(gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE)
        .spawn(&argv)
        .ok()?;
    let (out, _) = proc.communicate_utf8_future(None).await.ok()?;
    if !proc.is_successful() {
        return None;
    }
    out.map(|s| s.to_string())
}

/// Start a long-running program with its stdout piped to us.
pub fn spawn_piped(argv: &[&str]) -> Result<gio::Subprocess, gtk::glib::Error> {
    let argv: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    launcher(gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE).spawn(&argv)
}

/// A color option, falling back to the option's default if it doesn't parse.
pub fn color_option(cfg: &crate::config::WidgetConfig, key: &str) -> gtk::gdk::RGBA {
    let default = cfg.kind.options().iter().find(|o| o.key == key).map_or("#ffffff", |o| o.default);
    gtk::gdk::RGBA::parse(cfg.option(key).trim())
        .or_else(|_| gtk::gdk::RGBA::parse(default))
        .unwrap_or(gtk::gdk::RGBA::WHITE)
}

/// Fire-and-forget a shell command.
pub fn spawn_shell(cmd: &str) {
    if cmd.trim().is_empty() {
        return;
    }
    if let Err(e) = launcher(gio::SubprocessFlags::NONE)
        .spawn(&[std::ffi::OsStr::new("sh"), "-c".as_ref(), cmd.as_ref()])
    {
        eprintln!("glanz: failed to run `{cmd}`: {e}");
    }
}

/// Call `tick` now and every `secs` seconds while `widget` is alive.
pub fn every<W: IsA<gtk::Widget>>(widget: &W, secs: u32, tick: impl Fn(&W) + 'static) {
    tick(widget);
    let weak = widget.downgrade();
    gtk::glib::timeout_add_seconds_local(secs.max(1), move || match weak.upgrade() {
        Some(w) => {
            tick(&w);
            gtk::glib::ControlFlow::Continue
        }
        None => gtk::glib::ControlFlow::Break,
    });
}
