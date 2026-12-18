# obsnap

A single-binary, pure-Rust window snapping daemon and CLI for **Openbox** (and other EWMH X11 window managers).

## Features
- **Aero-style drag snapping** to screen edges and corners (left, right, top, bottom, and all 4 quarters)
- **Translucent snap preview overlay** (when paired with a compositor like `picom`)
- **Multi-monitor aware** via X11 RandR (snaps independently on each monitor, including inner seams)
- **Hold `Shift` while dragging** to temporarily bypass edge snapping
- **CLI mode** (`obsnap left`, `obsnap center`, etc.) for custom keybindings

## Build & Install
```bash
cargo build --release
sudo install -m 755 target/release/obsnap /usr/local/bin/obsnap
```

## Openbox Setup
1. **Disable desktop edge-warping** in `~/.config/openbox/rc.xml` under `<mouse>`:
   ```xml
   <screenEdgeWarpTime>0</screenEdgeWarpTime>
   <screenEdgeWarpMouse>false</screenEdgeWarpMouse>
   ```
2. **Start the daemon** in `~/.config/openbox/autostart`:
   ```bash
   (sleep 2 && pgrep -x obsnap >/dev/null || obsnap daemon) &
   ```
