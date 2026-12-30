# hjklbar

*Pronounced "hykelbar".* A status bar for Hyprland with drop-downs you can drive from the keyboard. Rust, GTK 4, layer-shell.

## Install

On Arch, from a clone of this repo:

    cd arch && makepkg -si

To update, run `git pull` first. This builds the last commit, not uncommitted edits. If you use rustup and have no
toolchain yet, run `rustup default stable` once.

Hyprland (`hyprland.lua`):

    hl.on("hyprland.start", function() hl.exec_cmd("hjklbar") end)
    hl.bind("SUPER + TAB", hl.dsp.exec_cmd("hjklbar toggle"))

## Keys

| Key | In the bar | In a drop-down |
|---|---|---|
| Left/Right, h/l | previous/next item | change a value, else previous/next drop-down |
| Down, j, Enter, Space | open | Down/j: next control; Enter/Space: activate |
| Up, k | | previous control, then back to the bar |
| Tab, Shift+Tab | next/previous item | next/previous drop-down |
| 0-9 | go to workspace | |
| Esc | leave | back to the bar |

`h` `j` `k` `l` work like the arrow keys everywhere, including sliders and the calendar, except while typing
a password. Shutting down and restarting need a second press to confirm.
Sleep and Hibernate only show up if the machine can do it.

Mouse: click an item to open it, click elsewhere to close, scroll on volume or brightness.
`hjklbar open NAME` opens a drop-down directly; `hjklbar --help` lists the names.

## Notes

- Colors, sizes and fonts: `~/.config/hjklbar/style.css` is loaded on top of `src/style.css`.
- Display changes revert after 10 s unless confirmed. "Keep and save" hands them to the settings program (below) if
  there is one, else rewrites `~/.config/hypr/monitors.lua`; the previous file goes to
  `~/.local/state/hjklbar/monitors.lua.bak`.
- The gear opens this machine's settings. They come from a separate program, `$HJKLBAR_SETTINGS` or else
  `~/.config/system/device`; without one the gear is hidden. It describes its pages of fields and saves them, talking
  JSON (see `src/settings.rs`).
- Graphics: Intel usage counts only your own processes. AMD reads sysfs, NVIDIA uses `nvidia-smi`.
- `HJKLBAR_DRY_RUN=1` logs every change to the system instead of making it.

## Code

`sys.rs`, `hypr.rs`, `audio.rs`, `dbus.rs` read the system; `settings.rs` talks to the settings program; `ctx.rs` holds the state and tells widgets
about changes; `bar.rs` is the bar and its navigation; `panels.rs` has one function per drop-down.
