mod appearance;
mod config;
mod editor;
mod widget_loader;
mod widgets;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

const USAGE: &str = "\
Usage: glanz [--edit]

  (no args)   show your widgets on the desktop (reloads when the layout changes)
  --edit      open the editor: add, move, resize and configure widgets
  -h, --help  show this help

Layout: ~/.config/glanz/widgets.json
Custom CSS: ~/.config/glanz/style.css";

fn main() -> glib::ExitCode {
    let mut edit = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--edit" | "-e" => edit = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return glib::ExitCode::SUCCESS;
            }
            other => {
                eprintln!("glanz: unknown argument `{other}`\n\n{USAGE}");
                return glib::ExitCode::FAILURE;
            }
        }
    }

    // Editor and overlay are separate processes; the overlay notices the
    // editor through the lock file, so neither needs to be a unique app.
    let app = gtk::Application::new(
        Some(if edit { "dev.glanz.Editor" } else { "dev.glanz.Overlay" }),
        gio::ApplicationFlags::NON_UNIQUE,
    );
    app.connect_startup(|_| load_css());
    app.connect_activate(move |app| {
        if edit {
            editor::run(app);
        } else {
            widget_loader::run(app);
        }
    });
    // GTK must not see our flags.
    app.run_with_args::<&str>(&[])
}

fn load_css() {
    let Some(display) = gdk::Display::default() else { return };
    let base = gtk::CssProvider::new();
    base.load_from_string(include_str!("style.css"));
    gtk::style_context_add_provider_for_display(
        &display,
        &base,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let user_css = config::config_dir().join("style.css");
    if user_css.exists() {
        let user = gtk::CssProvider::new();
        user.load_from_path(&user_css);
        gtk::style_context_add_provider_for_display(
            &display,
            &user,
            gtk::STYLE_PROVIDER_PRIORITY_USER,
        );
    }
}
