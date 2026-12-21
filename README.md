# Glanz

Desktop widgets for Wayland. Put a clock, the weather, synced lyrics, images,
a volume slider or launcher buttons anywhere on your desktop. You arrange them
in a visual editor that snaps to a grid.

Glanz draws each widget on its own [layer-shell](https://wayland.app/protocols/wlr-layer-shell-unstable-v1)
surface. Widgets sit on the desktop behind your windows, or above everything if
you pin them. It works on Hyprland, Sway, river, niri, KDE Plasma and other
compositors that support `wlr-layer-shell`.

## Widgets

| Widget  | What it shows | Options |
|---------|---------------|---------|
| **Media player** | Album art, title, artist, seekable progress bar, previous / play-pause / next (any MPRIS player) | layout (full / compact / simple / album cover), show or hide art, album name, progress bar, times, controls; player |
| **Audio visualizer** | Bars that move with whatever is playing (via [cava](https://github.com/karlstav/cava)) | style (bars / mirrored / wave), bar count, color, gradient, gap, rounded bars, frame rate |
| **System monitor** | CPU, memory, CPU temperature, NVIDIA GPU | style (bars / rings / graphs of the last minute), which metrics, color, update interval |
| **Calendar** | Month grid with today highlighted | week start, today color, month arrows, days of other months, week numbers |
| **Battery & network** | Charge and time left, Wi-Fi name and signal (or wired), live download/upload speed | row or column layout, show or hide each part, icons |
| **Clock**   | Current time, optionally the date | time format, show date, date format |
| **Weather** | Conditions from [wttr.in](https://wttr.in) | location (blank = auto), units, detail level, refresh interval |
| **Lyrics**  | Synced lyrics for the playing track, from [lrclib.net](https://lrclib.net) | player, timing offset, show track name when no lyrics are found |
| **Sticker** | Any image | path, fit (contain / cover / stretch / scale down) |
| **Volume**  | Default output volume slider | show icon, show percent |
| **Button**  | Runs a shell command when clicked | label, icon, command |

Every widget can also be styled from the editor:

- **Background:** on/off, color, opacity
- **Shape:** corner rounding, padding, border width and color
- **Text:** font, size, weight, italic, color, shadow, alignment
- **Behaviour:** whole-widget opacity, always on top

## Requirements

Build:

- Rust (edition 2024, so 1.85 or newer)
- GTK 4.12 or newer and [gtk4-layer-shell](https://github.com/wmww/gtk4-layer-shell), with their development files

```sh
# Arch
sudo pacman -S rust gtk4 gtk4-layer-shell
# Fedora
sudo dnf install rust cargo gtk4-devel gtk4-layer-shell-devel
# Debian / Ubuntu (24.04+)
sudo apt install cargo libgtk-4-dev libgtk4-layer-shell-dev
```

Runtime tools, needed only by the widgets that use them:

| Tool | Used by |
|------|---------|
| `curl` | Weather, Lyrics, Media player (album art) |
| `playerctl` | Lyrics, Media player |
| `wpctl` (WirePlumber / PipeWire) | Volume |
| `cava` | Audio visualizer |
| `iw` | Battery & network (Wi-Fi name) |
| `nvidia-smi` | System monitor (GPU, optional) |

## Install

```sh
git clone https://github.com/rydbyte/Glanz.git
cd Glanz
cargo install --path .
```

This installs the `glanz` binary to `~/.cargo/bin`.

## Usage

```sh
glanz          # show your widgets
glanz --edit   # open the editor
```

Run `glanz` once at login. It watches its config and reloads whenever the
layout changes, so you never need to restart it. While the editor is open, the
running widgets hide and come back when you close it.

Start it with your compositor. For example, on Hyprland (`hyprland.conf`):

```ini
exec-once = glanz
bind = SUPER, W, exec, glanz --edit
```

On Sway:

```ini
exec glanz
bindsym $mod+w exec glanz --edit
```

### Rendering

Glanz uses GTK's software (cairo) renderer by default. Starting the GPU
renderers (Vulkan / GL) takes 0.2–2 seconds, which is longer than everything
else at startup, and these small surfaces don't gain anything from them. To use
a GPU renderer anyway, set it yourself, e.g. `GSK_RENDERER=vulkan glanz`.
Programs that Glanz launches (button commands etc.) never inherit the default.

### Editor

The editor covers the screen with a snapping grid and puts a toolbar at the top.

- **Add:** pick a widget type in the dropdown, then click **Add**.
- **Select:** click a widget.
- **Move:** drag it, or use the arrow keys to nudge it one grid cell.
- **Resize:** drag its bottom-right corner.
- **Settings:** click the ⚙ button. It opens the selected widget's options and
  styling, plus the grid size. Changes preview live.
- **Delete:** press <kbd>Del</kbd>, or use the trash button in settings.
- **Move the toolbar:** the ⇅ button flips it to the bottom edge if it covers a widget.
- **Save:** <kbd>Ctrl</kbd>+<kbd>S</kbd> or **Save**. **Done** saves and closes.
  <kbd>Esc</kbd> or **Cancel** closes without saving.

Widgets can't overlap. Dragging one into another slides it along whichever
axis is free.

## Configuration

Everything lives in `~/.config/glanz/` (or `$XDG_CONFIG_HOME/glanz/`):

| File | Purpose |
|------|---------|
| `widgets.json` | The layout. The editor writes it, and you can edit it by hand too. |
| `style.css` | Optional GTK CSS. It overrides both the built-in look and the editor's style settings. |

### Custom CSS

Each widget's container has these classes:

- `.widget`
- `.widget-<type>` (e.g. `.widget-clock`)
- `.wid-<id>` (the `id` from `widgets.json`)
- `.has-bg` when its background is on

For example:

```css
/* every clock */
.widget-clock .clock { letter-spacing: 2px; }

/* only widget 3 */
.wid-3 { background-image: linear-gradient(135deg, #3a1c71, #d76d77); }
```

### Compositor rules

The widgets' layer-shell namespace is `glanz`, and the editor's is
`glanz_editor`. You can use these in compositor rules, e.g. to blur behind
widgets on Hyprland:

```ini
layerrule = blur, glanz
layerrule = ignorezero, glanz
```

## Project layout

```
src/
├── main.rs           # argument parsing, app startup, CSS loading
├── config.rs         # layout, widget kinds, options, styles (widgets.json)
├── appearance.rs     # generates per-widget CSS from style settings
├── widget_loader.rs  # run mode: one layer surface per widget, live reload
├── editor.rs         # the editor: grid, drag/resize, settings popover
├── style.css         # built-in look
└── widgets/          # one file per widget type
```

### Adding a widget

1. Add a variant to `WidgetKind` in `config.rs`. Fill in its `name`,
   `default_cells` and `options` (each option's type picks its editor control).
2. Create `src/widgets/<name>.rs` with a `build(&WidgetConfig) -> gtk::Widget`
   function. For periodic updates, use `widgets::every`; for external commands
   that must not block the UI, use `widgets::run_output`.
3. Hook it up in `build_widget` in `widget_loader.rs`.
