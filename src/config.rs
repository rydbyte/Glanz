//! Widget layout persisted at `$XDG_CONFIG_HOME/glanz/widgets.json`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WidgetKind {
    Clock,
    Weather,
    Lyrics,
    Sticker,
    Volume,
    Button,
    Media,
    Sysmon,
    Calendar,
    Status,
    Visualizer,
}

/// How a kind-specific option is edited in the settings popover.
#[derive(Clone, Copy)]
pub enum OptKind {
    Text { wide: bool },
    Number { min: f64, max: f64, step: f64 },
    Bool,
    /// Any CSS color.
    Color,
    /// (stored value, label shown)
    Choice(&'static [(&'static str, &'static str)]),
}

pub struct OptSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub default: &'static str,
    pub kind: OptKind,
    pub tip: &'static str,
}

const fn opt(key: &'static str, label: &'static str, default: &'static str, kind: OptKind, tip: &'static str) -> OptSpec {
    OptSpec { key, label, default, kind, tip }
}

const CLOCK_OPTS: &[OptSpec] = &[
    opt("format", "Time format", "%H:%M", OptKind::Text { wide: false },
        "strftime format, e.g. %H:%M, %I:%M %p, %H:%M:%S"),
    opt("show_date", "Show date", "false", OptKind::Bool, "Show the date under the time"),
    opt("date_format", "Date format", "%A, %e %B", OptKind::Text { wide: false },
        "strftime format for the date line"),
];
const WEATHER_OPTS: &[OptSpec] = &[
    opt("location", "Location", "", OptKind::Text { wide: false }, "City name; empty = detect by IP"),
    opt("units", "Units", "", OptKind::Choice(&[("", "Auto"), ("m", "Metric"), ("u", "Imperial")]), ""),
    opt("format", "Show", "%c+%t+%C", OptKind::Choice(&[
        ("%c+%t", "Icon + temperature"),
        ("%c+%t+%C", "Icon + temp + condition"),
        ("%l:+%c+%t", "Location + temperature"),
        ("%c+%t+💧%h+🌬️%w", "Detailed"),
    ]), ""),
    opt("interval_min", "Refresh (min)", "15", OptKind::Number { min: 1.0, max: 240.0, step: 1.0 }, ""),
];
const LYRICS_OPTS: &[OptSpec] = &[
    opt("lines", "Lines shown", "3", OptKind::Number { min: 1.0, max: 15.0, step: 1.0 },
        "How many lines to show; the current one is in the middle"),
    opt("highlight", "Highlight", "karaoke", OptKind::Choice(&[
        ("karaoke", "Progressive (karaoke)"),
        ("line", "Whole line"),
        ("none", "None"),
    ]), "How the line being sung is highlighted"),
    opt("highlight_color", "Highlight color", "#8ab4f8", OptKind::Color, ""),
    opt("inactive_opacity", "Other lines opacity", "0.45", OptKind::Number { min: 0.05, max: 1.0, step: 0.05 },
        "Opacity of the lines before and after the current one"),
    opt("player", "Player", "", OptKind::Text { wide: false }, "playerctl player name; empty = any"),
    opt("offset", "Offset (s)", "0", OptKind::Number { min: -10.0, max: 10.0, step: 0.25 },
        "Shift lyrics timing; positive shows lines earlier"),
    opt("show_track", "Track when no lyrics", "true", OptKind::Bool,
        "Show \"artist — title\" when no synced lyrics are found"),
];
const STICKER_OPTS: &[OptSpec] = &[
    opt("path", "Image path", "", OptKind::Text { wide: true }, "Image file; ~/ is allowed"),
    opt("fit", "Fit", "contain", OptKind::Choice(&[
        ("contain", "Contain"),
        ("cover", "Cover"),
        ("fill", "Stretch"),
        ("scale-down", "Scale down"),
    ]), ""),
];
const VOLUME_OPTS: &[OptSpec] = &[
    opt("show_icon", "Show icon", "true", OptKind::Bool, ""),
    opt("show_percent", "Show percent", "false", OptKind::Bool, ""),
];
const MEDIA_OPTS: &[OptSpec] = &[
    opt("layout", "Layout", "full", OptKind::Choice(&[
        ("full", "Full"),
        ("compact", "Compact"),
        ("simple", "Simple (no art)"),
        ("cover", "Album cover"),
    ]), "Full: art beside info · Compact: one row · Simple: text and controls · Album cover: art fills the widget"),
    opt("show_art", "Album art", "true", OptKind::Bool, "Not used by the Simple and Album cover layouts"),
    opt("show_album", "Album name", "false", OptKind::Bool, ""),
    opt("show_progress", "Progress bar", "true", OptKind::Bool, "Drag it to seek"),
    opt("show_times", "Times", "true", OptKind::Bool, "Elapsed time and song length"),
    opt("show_controls", "Controls", "true", OptKind::Bool, "Previous, play/pause and next"),
    opt("player", "Player", "", OptKind::Text { wide: false }, "playerctl player name; empty = any"),
];
const SYSMON_OPTS: &[OptSpec] = &[
    opt("style", "Style", "bars", OptKind::Choice(&[("bars", "Bars"), ("rings", "Rings"), ("graph", "Graphs")]),
        "Graphs show the last minute"),
    opt("show_cpu", "CPU", "true", OptKind::Bool, ""),
    opt("show_ram", "Memory", "true", OptKind::Bool, ""),
    opt("show_temp", "CPU temperature", "true", OptKind::Bool, ""),
    opt("show_gpu", "GPU (NVIDIA)", "false", OptKind::Bool,
        "Uses nvidia-smi. On hybrid laptops this can keep the GPU awake and cost battery"),
    opt("accent", "Color", "#8ab4f8", OptKind::Color, ""),
    opt("interval", "Update every (s)", "2", OptKind::Number { min: 1.0, max: 30.0, step: 1.0 }, ""),
];
const CALENDAR_OPTS: &[OptSpec] = &[
    opt("week_start", "Week starts on", "monday", OptKind::Choice(&[("monday", "Monday"), ("sunday", "Sunday")]), ""),
    opt("highlight_color", "Today color", "#8ab4f8", OptKind::Color, ""),
    opt("show_nav", "Month arrows", "true", OptKind::Bool, "Browse months; click the title to return to today"),
    opt("show_other_months", "Days of other months", "true", OptKind::Bool, ""),
    opt("show_week_numbers", "Week numbers", "false", OptKind::Bool, ""),
];
const STATUS_OPTS: &[OptSpec] = &[
    opt("layout", "Layout", "row", OptKind::Choice(&[("row", "Row"), ("column", "Column")]), ""),
    opt("show_battery", "Battery", "true", OptKind::Bool, ""),
    opt("show_time_left", "Time left", "true", OptKind::Bool, "Time until empty, or until full while charging"),
    opt("show_network", "Network", "true", OptKind::Bool, "Wi-Fi name and signal, or wired"),
    opt("show_speed", "Speed", "true", OptKind::Bool, "Live download / upload speed"),
    opt("show_icons", "Icons", "true", OptKind::Bool, ""),
];
const VISUALIZER_OPTS: &[OptSpec] = &[
    opt("style", "Style", "bars", OptKind::Choice(&[("bars", "Bars"), ("mirror", "Mirrored bars"), ("wave", "Wave")]), ""),
    opt("bars", "Bars", "32", OptKind::Number { min: 4.0, max: 128.0, step: 1.0 }, ""),
    opt("color", "Color", "#8ab4f8", OptKind::Color, ""),
    opt("gradient", "Gradient", "false", OptKind::Bool, "Fade to a second color at the top"),
    opt("color2", "Gradient color", "#c58af9", OptKind::Color, ""),
    opt("gap", "Gap (px)", "2", OptKind::Number { min: 0.0, max: 12.0, step: 1.0 }, ""),
    opt("rounded", "Rounded bars", "true", OptKind::Bool, ""),
    opt("framerate", "Frame rate", "60", OptKind::Number { min: 10.0, max: 144.0, step: 5.0 }, "Lower uses less CPU"),
];
const BUTTON_OPTS: &[OptSpec] = &[
    opt("label", "Label", "Run", OptKind::Text { wide: false }, ""),
    opt("icon", "Icon name", "", OptKind::Text { wide: false }, "Optional icon, e.g. utilities-terminal-symbolic"),
    opt("command", "Command", "", OptKind::Text { wide: true }, "Run with sh -c when clicked"),
];

impl WidgetKind {
    pub const ALL: [WidgetKind; 11] = [
        WidgetKind::Media,
        WidgetKind::Visualizer,
        WidgetKind::Sysmon,
        WidgetKind::Calendar,
        WidgetKind::Status,
        WidgetKind::Clock,
        WidgetKind::Weather,
        WidgetKind::Lyrics,
        WidgetKind::Sticker,
        WidgetKind::Volume,
        WidgetKind::Button,
    ];

    pub fn name(self) -> &'static str {
        match self {
            WidgetKind::Clock => "Clock",
            WidgetKind::Weather => "Weather",
            WidgetKind::Lyrics => "Lyrics",
            WidgetKind::Sticker => "Sticker",
            WidgetKind::Volume => "Volume",
            WidgetKind::Button => "Button",
            WidgetKind::Media => "Media player",
            WidgetKind::Sysmon => "System monitor",
            WidgetKind::Calendar => "Calendar",
            WidgetKind::Status => "Battery & network",
            WidgetKind::Visualizer => "Audio visualizer",
        }
    }

    /// Default size in grid cells (cols, rows).
    pub fn default_cells(self) -> (i32, i32) {
        match self {
            WidgetKind::Clock => (6, 3),
            WidgetKind::Weather => (8, 2),
            WidgetKind::Lyrics => (20, 6),
            WidgetKind::Sticker => (4, 4),
            WidgetKind::Volume => (8, 2),
            WidgetKind::Button => (4, 2),
            WidgetKind::Media => (18, 6),
            WidgetKind::Sysmon => (12, 6),
            WidgetKind::Calendar => (12, 12),
            WidgetKind::Status => (24, 2),
            WidgetKind::Visualizer => (16, 5),
        }
    }

    /// Kind-specific options shown in the settings popover.
    pub fn options(self) -> &'static [OptSpec] {
        match self {
            WidgetKind::Clock => CLOCK_OPTS,
            WidgetKind::Weather => WEATHER_OPTS,
            WidgetKind::Lyrics => LYRICS_OPTS,
            WidgetKind::Sticker => STICKER_OPTS,
            WidgetKind::Volume => VOLUME_OPTS,
            WidgetKind::Button => BUTTON_OPTS,
            WidgetKind::Media => MEDIA_OPTS,
            WidgetKind::Sysmon => SYSMON_OPTS,
            WidgetKind::Calendar => CALENDAR_OPTS,
            WidgetKind::Status => STATUS_OPTS,
            WidgetKind::Visualizer => VISUALIZER_OPTS,
        }
    }

    pub fn default_font_size(self) -> f64 {
        match self {
            WidgetKind::Clock => 40.0,
            WidgetKind::Weather | WidgetKind::Lyrics => 17.0,
            _ => 14.0,
        }
    }

    pub fn default_font_weight(self) -> i32 {
        match self {
            WidgetKind::Clock => 700,
            _ => 400,
        }
    }

    /// Whether the widget shows text (so text styling makes sense).
    pub fn has_text(self) -> bool {
        !matches!(self, WidgetKind::Sticker | WidgetKind::Visualizer)
    }

    /// Whether text alignment applies.
    pub fn has_align(self) -> bool {
        matches!(self, WidgetKind::Clock | WidgetKind::Weather | WidgetKind::Lyrics | WidgetKind::Button)
    }
}

/// Look of one widget. Every field has a default so older configs still load.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct WidgetStyle {
    pub bg_color: String,
    /// 0.0 – 1.0
    pub bg_opacity: f64,
    pub border_width: i32,
    pub border_color: String,
    pub corner_radius: i32,
    pub padding: i32,
    /// Opacity of the whole widget, 0.1 – 1.0
    pub opacity: f64,
    pub text_color: String,
    /// Empty = system font.
    pub font_family: String,
    /// 0 = the kind's default size.
    pub font_size: f64,
    /// 0 = the kind's default weight.
    pub font_weight: i32,
    pub italic: bool,
    pub text_shadow: bool,
    /// "left", "center" or "right"
    pub align: String,
}

impl Default for WidgetStyle {
    fn default() -> Self {
        WidgetStyle {
            bg_color: "#12121a".into(),
            bg_opacity: 0.55,
            border_width: 0,
            border_color: "rgba(255,255,255,0.35)".into(),
            corner_radius: 14,
            padding: 10,
            opacity: 1.0,
            text_color: "#f2f2f7".into(),
            font_family: String::new(),
            font_size: 0.0,
            font_weight: 0,
            italic: false,
            text_shadow: false,
            align: "center".into(),
        }
    }
}

impl WidgetStyle {
    pub fn xalign(&self) -> f32 {
        match self.align.as_str() {
            "left" => 0.0,
            "right" => 1.0,
            _ => 0.5,
        }
    }

    pub fn justify(&self) -> gtk::Justification {
        match self.align.as_str() {
            "left" => gtk::Justification::Left,
            "right" => gtk::Justification::Right,
            _ => gtk::Justification::Center,
        }
    }

    pub fn halign(&self) -> gtk::Align {
        match self.align.as_str() {
            "left" => gtk::Align::Start,
            "right" => gtk::Align::End,
            _ => gtk::Align::Center,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct WidgetConfig {
    pub id: u32,
    pub kind: WidgetKind,
    /// Position and size in pixels, always a multiple of the grid size.
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Draw a translucent rounded panel behind the widget.
    #[serde(default = "yes")]
    pub background: bool,
    /// Overlay layer (above windows) instead of the bottom layer (desktop).
    #[serde(default)]
    pub always_on_top: bool,
    #[serde(default)]
    pub style: WidgetStyle,
    #[serde(default)]
    pub options: BTreeMap<String, String>,
}

fn yes() -> bool {
    true
}

impl WidgetConfig {
    pub fn option(&self, key: &str) -> String {
        if let Some(v) = self.options.get(key) {
            return v.clone();
        }
        self.kind
            .options()
            .iter()
            .find(|o| o.key == key)
            .map(|o| o.default.to_string())
            .unwrap_or_default()
    }

    pub fn option_bool(&self, key: &str) -> bool {
        self.option(key) == "true"
    }

    pub fn font_size(&self) -> f64 {
        if self.style.font_size > 0.0 { self.style.font_size } else { self.kind.default_font_size() }
    }

    pub fn font_weight(&self) -> i32 {
        if self.style.font_weight > 0 { self.style.font_weight } else { self.kind.default_font_weight() }
    }

    pub fn overlaps(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        x < self.x + self.width && self.x < x + w && y < self.y + self.height && self.y < y + h
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Layout {
    #[serde(default = "default_grid")]
    pub grid_size: i32,
    #[serde(default)]
    pub widgets: Vec<WidgetConfig>,
}

fn default_grid() -> i32 {
    20
}

impl Default for Layout {
    fn default() -> Self {
        Layout { grid_size: default_grid(), widgets: Vec::new() }
    }
}

pub fn config_dir() -> PathBuf {
    gtk::glib::user_config_dir().join("glanz")
}

pub fn config_path() -> PathBuf {
    config_dir().join("widgets.json")
}

/// Exists while an editor is open; running overlays hide themselves meanwhile.
pub fn edit_lock_path() -> PathBuf {
    config_dir().join(".editing")
}

/// True while an editor process holds the lock. A lock left behind by a
/// killed editor (its pid no longer exists) counts as released.
pub fn editor_active() -> bool {
    std::fs::read_to_string(edit_lock_path())
        .ok()
        .and_then(|pid| pid.trim().parse::<u32>().ok())
        .is_some_and(|pid| std::path::Path::new(&format!("/proc/{pid}")).exists())
}

impl Layout {
    pub fn load() -> Layout {
        match std::fs::read_to_string(config_path()) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                eprintln!("glanz: bad config {}: {e}", config_path().display());
                Layout::default()
            }),
            Err(_) => Layout::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(config_dir())?;
        let tmp = config_dir().join("widgets.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, config_path())
    }

    pub fn next_id(&self) -> u32 {
        self.widgets.iter().map(|w| w.id).max().map_or(1, |m| m + 1)
    }

    /// True if the rect is free of every widget except `ignore`.
    pub fn is_free(&self, ignore: Option<u32>, x: i32, y: i32, w: i32, h: i32) -> bool {
        self.widgets
            .iter()
            .filter(|o| Some(o.id) != ignore)
            .all(|o| !o.overlaps(x, y, w, h))
    }

    /// First free grid-aligned spot for a w×h rect, scanning rows top-down.
    pub fn find_free_spot(&self, w: i32, h: i32, screen_w: i32, screen_h: i32) -> Option<(i32, i32)> {
        let g = self.grid_size.max(1);
        // Leave room under the edit bar (~90px), rounded up to the grid.
        let mut y = (90 + g - 1) / g * g;
        while y + h <= screen_h {
            let mut x = g;
            while x + w <= screen_w {
                if self.is_free(None, x, y, w, h) {
                    return Some((x, y));
                }
                x += g;
            }
            y += g;
        }
        None
    }

    pub fn snap(&self, v: f64) -> i32 {
        let g = self.grid_size.max(1) as f64;
        ((v / g).round() * g) as i32
    }
}
