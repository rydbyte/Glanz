//! Widget implementations. Each `build` returns a GTK widget for a config;
//! timers stop on their own once the widget is destroyed.

pub mod button;
pub mod clock;
pub mod lyrics;
pub mod sticker;
pub mod volume;
pub mod weather;

use gtk::gio;
use gtk::prelude::*;

/// Run a program and return its stdout, without blocking the UI.
pub async fn run_output(argv: &[&str]) -> Option<String> {
    let argv: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    let proc = gio::Subprocess::newv(
        &argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .ok()?;
    let (out, _) = proc.communicate_utf8_future(None).await.ok()?;
    if !proc.is_successful() {
        return None;
    }
    out.map(|s| s.to_string())
}

/// Fire-and-forget a shell command.
pub fn spawn_shell(cmd: &str) {
    if cmd.trim().is_empty() {
        return;
    }
    if let Err(e) = gio::Subprocess::newv(
        &[std::ffi::OsStr::new("sh"), "-c".as_ref(), cmd.as_ref()],
        gio::SubprocessFlags::NONE,
    ) {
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
