# Ruztpi Paint (`rpaint`)

A small pixel painting and screenshot program in classic Windows style for Alpine Linux on Raspberry Pi 1 (ARMv6) with X11. It draws with the CPU through x11rb; no GTK, Qt, Xlib or GPU toolkit is required.

![A drawing in Ruztpi Paint](docs/rpaint.png)

## Features

- Select, eraser, fill, colour picker, zoom, pencil, brush, text, line, rectangle and ellipse
- Left button paints the foreground colour, right button the background colour; double click a palette colour to type any `#rrggbb`
- Move, cut, copy and paste a selection; crop to it
- Change the canvas size by dragging the squares at its right edge, bottom edge or corner
- Zoom 25% to 800% with a pixel grid
- Pen pressure of a drawing tablet: the brush and eraser get thinner with a lighter touch, tapering smoothly along the stroke. With a tablet connected, Paint starts with the widest brush. The pencil stays one pixel
- While painting, only the changed part of the window is redrawn
- Undo and redo; flip, rotate, invert, canvas size up to 2048 x 2048
- Opens PNG, BMP, JPEG and GIF; saves PNG, BMP and JPEG
- Takes screenshots and opens them for editing
- Interface in Indonesian, or in English when the locale is English

Copy and paste work inside one window of rpaint; the system clipboard is not used.

Text typed with an Arabic, Russian or Greek keyboard layout is written as typed. Arabic letters are joined and run from right to left, ending at the place that was clicked.

## Screenshots

`rpaint --screenshot` waits a moment, captures the whole screen and opens it in Ruztpi Paint. The menu entry **Ruztpi Screenshot** runs exactly this. Nothing is written until you save; the suggested name carries the local time of the capture, `screenshot-YYYYmmdd-HHMMSS.png` (for example `screenshot-20261225-140915.png`), in `~/Gambar`, or `~/Pictures/` where there is no `~/Gambar`.

`--window` captures only the active window with its frame, as the window manager names it in `_NET_ACTIVE_WINDOW`; what lies on top of it is captured too. Without an active window the whole screen is captured.

`--area` captures a rectangle: the screen freezes, the pointer becomes a cross, and you drag over the part you want. `Esc` or the right button cancels.

| Command | Result |
|---|---|
| `rpaint --screenshot` | Capture and open in Paint |
| `rpaint --screenshot --window` | Capture the active window and open it |
| `rpaint --screenshot --delay 5` | The same as the first, after 5 seconds |
| `rpaint --screenshot --save [FILE]` | Capture and save without a window; prints the path |

Inside rpaint, **File > Take screenshot** hides the window first. Binding the Print Screen key is the job of the desktop (rdesk runs `rpaint --screenshot` for Print Screen; Alt+Print Screen is meant for `--window`).

## Keyboard

| Key | Action |
|---|---|
| S E F K Z P B T L R O | Choose a tool, in the order listed above |
| Ctrl+N / O / S / Q | New, open, save, quit |
| Ctrl+Z / Y | Undo, redo |
| Ctrl+X / C / V / A, Delete | Cut, copy, paste, select all, delete |
| Arrows (Shift: 10 px) | Move the selection, or scroll |
| + / -, Ctrl+wheel, Ctrl+1 | Zoom in, out, actual size |
| Ctrl+G / R / I / E | Grid, rotate, invert, canvas size |
| Shift while drawing | Square, circle, or 45 degree line |
| Enter / Escape | Finish, or cancel typed text |

## Install

On Alpine 3.25 armhf with [apkrepo](https://apkrepo.sutriadi.com) added:

```sh
apk update
apk add rpaint
```

Texts use DejaVu Sans (`font-dejavu`, installed with the package).

## Build and release

```sh
cargo test --locked
cargo build --locked --release
```

GitHub Actions tests every pull request and push to main and builds an ARMv6 hard-float musl binary. The version in `Cargo.toml` decides the release: when a build on main succeeds and the tag `v<version>` does not exist yet, the workflow creates the tag and its GitHub Release. Published tags are never moved or reused.

Icons are original artwork; `python3 assets/make_icons.py` regenerates them.

## License

MIT

## Project responsibilities

See [PROJECT-RESPONSIBILITIES.md](PROJECT-RESPONSIBILITIES.md).
