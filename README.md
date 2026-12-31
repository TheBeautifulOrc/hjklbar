# hjklbar

> **Moved:** hjklbar is now part of [hjkland](https://github.com/TheBeautifulOrc/hjkland), with its whole history.
> The package `hjkland-git` replaces `hjklbar-git`. Nothing new happens here.

*Pronounced "hykelbar".* A status bar for Hyprland with drop-downs you can drive from the keyboard, vim-style.
Rust, GTK 4, layer-shell.

## Install

On Arch, from a clone of this repo:

    cd arch && makepkg -si

To update, run `git pull` first. This builds the last commit, not uncommitted edits. If you use rustup and have no
toolchain yet, run `rustup default stable` once.

Hyprland (`hyprland.lua`):

    hl.on("hyprland.start", function() hl.exec_cmd("hjklbar") end)
    hl.bind("SUPER + TAB", hl.dsp.exec_cmd("hjklbar toggle"))

## Use

| Key | In the bar | In a drop-down |
|---|---|---|
| Left/Right, h/l | previous/next item | change a value, else previous/next drop-down |
| Down, j, Enter, Space | open | Down/j: next control; Enter/Space: activate |
| Up, k | | previous control, then back to the bar |
| Tab, Shift+Tab | next/previous item | next/previous drop-down |
| 0-9 | go to workspace | |
| i | | start typing into a field |
| Esc | leave | stop typing, else back to the bar |

`h` `j` `k` `l` work like the arrow keys everywhere, including sliders and the calendar, and nothing traps them:
type-in fields work like in vim. Moving onto one doesn't type; `i` (or a click) starts typing, Esc or Enter stops.
The Wi-Fi password field and a newly added list entry start typing by themselves, because that was the choice made.
Fields for program names suggest programs from `$PATH` while typing: Ctrl+J/Ctrl+K (also Ctrl+L/Ctrl+H,
Ctrl+N/Ctrl+P) pick, Enter takes. A name that isn't a program turns red, with a warning sign.

A slider that can be off turns off and on with a right-click or Enter; moving it turns it back on.
"Restore defaults" at the top of the settings acts only when held for 2 seconds (mouse, Enter or Space).
Shutting down and restarting need a second press to confirm. Sleep and Hibernate only show up if the machine can.
Mouse: click an item to open it, scroll on volume or brightness. A click anywhere else, also on another screen,
closes the bar and focuses the window under it. That click doesn't reach the window itself: while the bar is
active it holds the keyboard, so every screen is covered by an invisible layer that catches clicks.

    hjklbar               start the bar
    hjklbar toggle        enter or leave the bar
    hjklbar open NAME     open one drop-down (hjklbar --help lists the names)
    hjklbar quit          stop the bar

## Configuration

- **Look:** `~/.config/hjklbar/style.css` is loaded on top of [`src/style.css`](src/style.css).
- **Settings program:** the gear opens this machine's settings. They come from a separate program,
  `$HJKLBAR_SETTINGS` or else `~/.config/system/device`; without one the gear is hidden. With one, the display
  drop-down saves through it, and the power drop-down shows what keeps the machine from going to sleep by itself.
  The protocol is described [below](#settings-program).
- **Testing:** `HJKLBAR_DRY_RUN=1` logs every change to the system instead of making it.

## How it works

One process draws a bar on every monitor. Background threads and system services deliver readings; `Ctx` keeps the
newest of each and tells the widgets that listen to them. A drop-down is built when it opens and dropped when it
closes, so only what is on screen is kept up to date.

```mermaid
flowchart LR
    subgraph sources["sources/ (threads and services)"]
        sys["sys.rs<br/>CPU, memory, GPU,<br/>battery, backlight"]
        hypr["hypr.rs<br/>workspaces, monitors"]
        audio["audio.rs<br/>outputs, microphones"]
        net["network.rs<br/>NetworkManager"]
        bt["bluetooth.rs<br/>BlueZ"]
    end
    ctx["ctx.rs: Ctx<br/>newest readings + listeners"]
    bar["bar.rs<br/>one bar per monitor:<br/>pills + navigation"]
    panels["panels/<br/>one drop-down at a time"]
    sys -- "channel, every second" --> ctx
    hypr -- "channel, on each event" --> ctx
    audio -- "channel, on each event" --> ctx
    net -- "D-Bus signal → refresh" --> ctx
    bt -- "D-Bus signal → refresh" --> ctx
    ctx -- "notify(Topic)" --> bar
    ctx -- "notify(Topic)" --> panels
    panels -- "changes" --> sources
```

Readings arrive per **topic** (`Sys`, `Audio`, `Net`, `Bt`, `Hypr`, `Display`). A widget registers with
`ctx.on(topic, widget, update)`: `update` runs once right away and again on each change of that topic, until the
widget is gone. That one pattern keeps every pill and drop-down current.

### What it talks to

```mermaid
flowchart LR
    hjklbar(("hjklbar"))
    hjklbar <-- "socket: requests<br/>socket2: events" --> Hyprland
    hjklbar <-- "pactl, pactl subscribe" --> PipeWire["PipeWire / PulseAudio"]
    hjklbar <-- "system bus" --> NM["NetworkManager"]
    hjklbar <-- "system bus" --> BlueZ
    hjklbar -- "system bus: sleep, power off,<br/>brightness" --> logind
    hjklbar -- "reads" --> kernel["/proc, /sys<br/>(nvidia-smi for NVIDIA)"]
    hjklbar <-- "JSON on stdin/stdout" --> device["settings program<br/>(~/.config/system/device)"]
    hjklbar -- "reads" --> css["~/.config/hjklbar/style.css"]
    hjklbar -- "writes without a<br/>settings program" --> mon["~/.config/hypr/monitors.lua"]
```

### Keys

Each bar takes the keyboard only while it is active (entered with `hjklbar toggle` or a click). Keys go to
`Bar::key` before the focused control sees them, which is what makes h/j/k/l work everywhere:

```mermaid
flowchart TD
    key["key pressed"] --> open{"drop-down open?"}
    open -- no --> barkeys["h/l: item · j/Enter: open · 0-9: workspace · Esc: leave"]
    open -- yes --> field{"on a type-in field?"}
    field -- "typing (after i)" --> typing["the field gets the key<br/>Esc: stop typing"]
    field -- "not typing" --> i{"i?"}
    i -- yes --> start["start typing"]
    i -- no --> move
    field -- no --> move["j/k: next/previous control<br/>h/l: change the value, or the next drop-down<br/>Esc: back to the bar"]
```

### Files

| File | What it does |
|---|---|
| `main.rs` | Command line, one instance per session, a bar for each monitor as they come and go |
| `ctx.rs` | `Ctx`: newest readings, listeners by topic, refreshes, the display change waiting for confirmation |
| `bar.rs` | A bar: its pills, entering and leaving, keyboard navigation, opening drop-downs |
| `panels/mod.rs` | The list of items (`Kind`) and the shared parts of drop-downs |
| `panels/*.rs` | One file per group of drop-downs: `workspaces`, `system` (CPU, memory, GPU, battery), `controls` (brightness, sound), `network` (Wi-Fi, Bluetooth), `display`, `clock`, `power`, `settings` |
| `sources/*.rs` | Everything that reads or changes the system: `sys`, `hypr`, `audio`, `network`, `bluetooth`, `displays` (monitor setup), `settings` (the settings program), `dbus` (shared D-Bus helpers, logind) |
| `widgets/mod.rs` | Building blocks: labels, rows, sliders, graphs |
| `widgets/entry.rs` | Type-in fields: vim-style insert mode, program fields with completion |
| `widgets/search.rs` | A choice from many options: a drop-down list with a search field |
| `widgets/stepper.rs`, `widgets/rows.rs` | A choice picked with Left/Right; lists of clickable rows |
| `style.css` | The look; `~/.config/hjklbar/style.css` goes on top |

### Display changes

A new monitor setup is applied right away and reverted after 10 seconds unless confirmed: "Keep until logout",
"Keep and save" or "Revert". The countdown lives in `Ctx`, so it still reverts if the drop-down or its monitor is gone.

### Settings program

The gear drop-down shows what a separate program describes, so the bar knows nothing about a machine's
configuration files. The program is called with one argument and talks JSON:

| Command | In | Out |
|---|---|---|
| `pages` | | `[{"title", "place", "fields": [field, …]}, …]`; `place: "display"` shows a page in the display drop-down instead |
| `save` | `{"id": value, …}`, all or some fields | `{"ok", "message", "system"}`; `system`: changes need the password |
| `monitors` | `[{"name", "enabled", "mode", "x", "y", "scale", "transform"}, …]` | the file it wrote |
| `apply-system` | | opens a terminal that applies system changes |
| `why` | | `["reason", …]`: what keeps the machine from sleeping by itself |

A field is `{"id", "label", "type", "value", "default", "help"}`; `help` shows when the pointer rests on it, so the
drop-down itself carries no explanations.

- `type`: `text` (with `placeholder`), `switch`, `choice` (with `options`), `search` (a drop-down with a search field for many
  options, with `choices`: `[{"value", "label"}, …]`), `slider` (with `min`, `max`, `step`,
  `unit`; with `can_be_off` the value may be `false`), `list` (values are lists of strings, `add` names the add
  button) or `heading` (just `label`). Each heading starts a card that holds the fields below it.
- `complete: "programs"` on `text` and `list`: suggest programs and mark names that aren't one.
- `default`: the value meaning "as shared". At its default a field shows its value grey, and its hover text names
  the default; a field set to something else has its name highlighted.
- `disabled`: always greyed out; `disabled_by: {"id", "value"}` greys it out while that field has that value.
- `screen` (on a `choice` in a page placed in the display drop-down): the field belongs to that screen and shows in
  its settings there, saved as soon as it changes.

The bar remembers the last page while it runs.

### Notes

- Graphics: Intel usage counts only your own processes. AMD reads sysfs, NVIDIA uses `nvidia-smi`. Process lists
  and GPU details are only gathered while their drop-down is open.
- `cargo test` covers the parsers and the logic without a screen; `cargo clippy` is clean; `cargo fmt` keeps the
  formatting (`rustfmt.toml`).
