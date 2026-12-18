use std::{env, thread, time::Duration};
use x11rb::connection::Connection;
use x11rb::protocol::randr;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const GAP: i32 = 8;
const OVERLAY_COLOR: u32 = 0x3b82f6;
const OVERLAY_OPACITY: u32 = 0x55000000;

type AppResult<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    Left, Right, Top, Bottom, TopLeft, TopRight, BottomLeft, BottomRight, Center,
}

struct Atoms {
    active_window: Atom, workarea: Atom, frame_extents: Atom, moveresize: Atom,
    wm_state: Atom, max_vert: Atom, max_horz: Atom, opacity: Atom, win_type: Atom, win_type_dock: Atom,
}

fn print_help() {
    println!(
        "obsnap {VERSION} - Multi-monitor Aero-snap daemon & CLI for Openbox\n\n\
         USAGE:\n  obsnap [COMMAND | OPTION]\n\n\
         COMMANDS:\n  \
           daemon         Run background drag-snap daemon (default if no args)\n  \
           left           Snap active window to left half\n  \
           right          Snap active window to right half\n  \
           top            Snap active window to top half\n  \
           bottom         Snap active window to bottom half\n  \
           top-left       Snap active window to top-left quarter\n  \
           top-right      Snap active window to top-right quarter\n  \
           bottom-left    Snap active window to bottom-left quarter\n  \
           bottom-right   Snap active window to bottom-right quarter\n  \
           center         Resize (80%x80%) and center active window\n\n\
         OPTIONS:\n  \
           -h, --help     Print this help message\n  \
           -v, --version  Print version information\n\n\
         TIP: Hold Shift while dragging a window to temporarily bypass edge snapping."
    );
}

fn main() -> AppResult<()> {
    let args: Vec<String> = env::args().collect();
    if args.len() > 1 {
        match args[1].as_str() {
            "-h" | "--help" | "help" => { print_help(); return Ok(()); }
            "-v" | "--version" | "version" => { println!("obsnap {VERSION}"); return Ok(()); }
            _ => {}
        }
    }

    let (conn, screen_num) = RustConnection::connect(None)?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;

    let atoms = Atoms {
        active_window: conn.intern_atom(false, b"_NET_ACTIVE_WINDOW")?.reply()?.atom,
        workarea: conn.intern_atom(false, b"_NET_WORKAREA")?.reply()?.atom,
        frame_extents: conn.intern_atom(false, b"_NET_FRAME_EXTENTS")?.reply()?.atom,
        moveresize: conn.intern_atom(false, b"_NET_MOVERESIZE_WINDOW")?.reply()?.atom,
        wm_state: conn.intern_atom(false, b"_NET_WM_STATE")?.reply()?.atom,
        max_vert: conn.intern_atom(false, b"_NET_WM_STATE_MAXIMIZED_VERT")?.reply()?.atom,
        max_horz: conn.intern_atom(false, b"_NET_WM_STATE_MAXIMIZED_HORZ")?.reply()?.atom,
        opacity: conn.intern_atom(false, b"_NET_WM_WINDOW_OPACITY")?.reply()?.atom,
        win_type: conn.intern_atom(false, b"_NET_WM_WINDOW_TYPE")?.reply()?.atom,
        win_type_dock: conn.intern_atom(false, b"_NET_WM_WINDOW_TYPE_DOCK")?.reply()?.atom,
    };

    if args.len() > 1 {
        let zone = match args[1].as_str() {
            "left" => Some(Zone::Left), "right" => Some(Zone::Right),
            "top" => Some(Zone::Top), "bottom" => Some(Zone::Bottom),
            "top-left" => Some(Zone::TopLeft), "top-right" => Some(Zone::TopRight),
            "bottom-left" => Some(Zone::BottomLeft), "bottom-right" => Some(Zone::BottomRight),
            "center" => Some(Zone::Center), "daemon" => None,
            other => {
                eprintln!("Unknown command: '{other}'\nRun 'obsnap --help' for usage.");
                std::process::exit(1);
            }
        };
        if let Some(z) = zone {
            if let Some(win) = get_active_window(&conn, root, &atoms)? {
                let ptr = conn.query_pointer(root)?.reply()?;
                snap_window(&conn, root, win, &atoms, z, ptr.root_x as i32, ptr.root_y as i32)?;
            }
            return Ok(());
        }
    }

    let overlay = create_overlay(&conn, screen, &atoms)?;
    let (mut overlay_visible, mut last_zone, mut last_mon, mut moved) = (false, None, (0, 0, 0, 0), false);
    let (mut tracked_win, mut start_pos): (Option<Window>, Option<(i16, i16)>) = (None, None);
    println!("obsnap {VERSION} daemon running (hold Shift to bypass snap)...");

    loop {
        let ptr = conn.query_pointer(root)?.reply()?;
        let (px, py) = (ptr.root_x as i32, ptr.root_y as i32);
        let shift = ptr.mask.contains(KeyButMask::SHIFT);

        if ptr.mask.contains(KeyButMask::BUTTON1) {
            if tracked_win.is_none() {
                if let Some(win) = get_active_window(&conn, root, &atoms)? {
                    if let Some(pos) = get_window_pos(&conn, root, win)? {
                        tracked_win = Some(win); start_pos = Some(pos); moved = false;
                    }
                }
            } else if let (Some(win), Some((sx, sy))) = (tracked_win, start_pos) {
                if !moved {
                    if let Some((cx, cy)) = get_window_pos(&conn, root, win)? {
                        if (cx - sx).abs() > 5 || (cy - sy).abs() > 5 { moved = true; }
                    }
                }
                if moved {
                    let mon = get_monitor_workarea(&conn, root, &atoms, px, py)?;
                    let cur = if shift { None } else { detect_zone(px, py, mon.0, mon.1, mon.2, mon.3) };
                    if cur != last_zone || mon != last_mon {
                        last_zone = cur; last_mon = mon;
                        if let Some(z) = cur {
                            let (ox, oy, ow, oh) = calc_zone_rect(z, mon.0, mon.1, mon.2, mon.3);
                            conn.configure_window(overlay, &ConfigureWindowAux::new().x(ox).y(oy).width(ow.max(10) as u32).height(oh.max(10) as u32).stack_mode(StackMode::ABOVE))?;
                            if !overlay_visible { conn.map_window(overlay)?; overlay_visible = true; }
                            conn.flush()?;
                        } else if overlay_visible {
                            conn.unmap_window(overlay)?; overlay_visible = false; conn.flush()?;
                        }
                    }
                }
            }
        } else {
            if overlay_visible { conn.unmap_window(overlay)?; overlay_visible = false; conn.flush()?; }
            if let (Some(win), true, Some(z), false) = (tracked_win, moved, last_zone, shift) {
                snap_window(&conn, root, win, &atoms, z, px, py)?;
            }
            tracked_win = None; start_pos = None; moved = false; last_zone = None;
        }
        thread::sleep(Duration::from_millis(16));
    }
}
fn create_overlay(conn: &RustConnection, screen: &Screen, atoms: &Atoms) -> AppResult<Window> {
    let win = conn.generate_id()?;
    let aux = CreateWindowAux::new().background_pixel(OVERLAY_COLOR).border_pixel(0x60a5fa).override_redirect(1);
    conn.create_window(x11rb::COPY_DEPTH_FROM_PARENT, win, screen.root, 0, 0, 100, 100, 2, WindowClass::INPUT_OUTPUT, 0, &aux)?;
    conn.change_property32(PropMode::REPLACE, win, atoms.opacity, AtomEnum::CARDINAL, &[OVERLAY_OPACITY])?;
    conn.change_property32(PropMode::REPLACE, win, atoms.win_type, AtomEnum::ATOM, &[atoms.win_type_dock])?;
    conn.flush()?;
    Ok(win)
}

fn calc_zone_rect(zone: Zone, wx: i32, wy: i32, ww: i32, wh: i32) -> (i32, i32, i32, i32) {
    let (hw, hh, fw, fh) = ((ww - GAP * 3) / 2, (wh - GAP * 3) / 2, ww - GAP * 2, wh - GAP * 2);
    match zone {
        Zone::Left => (wx + GAP, wy + GAP, hw, fh),
        Zone::Right => (wx + GAP * 2 + hw, wy + GAP, hw, fh),
        Zone::Top => (wx + GAP, wy + GAP, fw, hh),
        Zone::Bottom => (wx + GAP, wy + GAP * 2 + hh, fw, hh),
        Zone::TopLeft => (wx + GAP, wy + GAP, hw, hh),
        Zone::TopRight => (wx + GAP * 2 + hw, wy + GAP, hw, hh),
        Zone::BottomLeft => (wx + GAP, wy + GAP * 2 + hh, hw, hh),
        Zone::BottomRight => (wx + GAP * 2 + hw, wy + GAP * 2 + hh, hw, hh),
        Zone::Center => {
            let (cw, ch) = ((ww as f32 * 0.80) as i32, (wh as f32 * 0.80) as i32);
            (wx + (ww - cw) / 2, wy + (wh - ch) / 2, cw, ch)
        }
    }
}

fn detect_zone(px: i32, py: i32, wx: i32, wy: i32, ww: i32, wh: i32) -> Option<Zone> {
    let m = 24;
    match (px >= wx && px <= wx + m, px <= wx + ww && px >= wx + ww - m, py >= wy && py <= wy + m, py <= wy + wh && py >= wy + wh - m) {
        (true, _, true, _) => Some(Zone::TopLeft),
        (_, true, true, _) => Some(Zone::TopRight),
        (true, _, _, true) => Some(Zone::BottomLeft),
        (_, true, _, true) => Some(Zone::BottomRight),
        (true, _, _, _) => Some(Zone::Left),
        (_, true, _, _) => Some(Zone::Right),
        (_, _, true, _) => Some(Zone::Top),
        (_, _, _, true) => Some(Zone::Bottom),
        _ => None,
    }
}

fn snap_window(conn: &RustConnection, root: Window, win: Window, atoms: &Atoms, zone: Zone, px: i32, py: i32) -> AppResult<()> {
    let unmax = ClientMessageEvent::new(32, win, atoms.wm_state, [0, atoms.max_vert, atoms.max_horz, 2, 0]);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, unmax)?;
    let (wx, wy, ww, wh) = get_monitor_workarea(conn, root, atoms, px, py)?;
    let (fl, fr, ft, fb) = get_frame_extents(conn, win, atoms)?;
    let (tx, ty, rw, rh) = calc_zone_rect(zone, wx, wy, ww, wh);
    let (tw, th) = (rw - (fl + fr), rh - (ft + fb));
    let flags = (1 << 8) | (1 << 9) | (1 << 10) | (1 << 11) | (2 << 12);
    let ev = ClientMessageEvent::new(32, win, atoms.moveresize, [flags, tx.max(0) as u32, ty.max(0) as u32, tw.max(100) as u32, th.max(100) as u32]);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev)?;
    conn.flush()?;
    Ok(())
}

fn get_active_window(conn: &RustConnection, root: Window, atoms: &Atoms) -> AppResult<Option<Window>> {
    let r = conn.get_property(false, root, atoms.active_window, AtomEnum::WINDOW, 0, 1)?.reply()?;
    Ok(r.value32().and_then(|mut it| it.next()).filter(|&w| w != 0))
}

fn get_window_pos(conn: &RustConnection, root: Window, win: Window) -> AppResult<Option<(i16, i16)>> {
    Ok(conn.translate_coordinates(win, root, 0, 0)?.reply().ok().map(|c| (c.dst_x, c.dst_y)))
}

fn get_monitor_workarea(conn: &RustConnection, root: Window, atoms: &Atoms, px: i32, py: i32) -> AppResult<(i32, i32, i32, i32)> {
    let (wx, wy, ww, wh) = get_global_workarea(conn, root, atoms)?;
    if let Ok(reply) = randr::get_monitors(conn, root, true)?.reply() {
        for m in reply.monitors {
            let (mx, my, mw, mh) = (m.x as i32, m.y as i32, m.width as i32, m.height as i32);
            if px >= mx && px < mx + mw && py >= my && py < my + mh {
                let x1 = mx.max(wx);
                let y1 = my.max(wy);
                let x2 = (mx + mw).min(wx + ww);
                let y2 = (my + mh).min(wy + wh);
                return Ok((x1, y1, (x2 - x1).max(100), (y2 - y1).max(100)));
            }
        }
    }
    Ok((wx, wy, ww, wh))
}

fn get_global_workarea(conn: &RustConnection, root: Window, atoms: &Atoms) -> AppResult<(i32, i32, i32, i32)> {
    let r = conn.get_property(false, root, atoms.workarea, AtomEnum::CARDINAL, 0, 4)?.reply()?;
    let v: Vec<u32> = r.value32().map(|it| it.collect()).unwrap_or_default();
    if v.len() >= 4 { Ok((v[0] as i32, v[1] as i32, v[2] as i32, v[3] as i32)) }
    else { let s = &conn.setup().roots[0]; Ok((0, 0, s.width_in_pixels as i32, s.height_in_pixels as i32)) }
}

fn get_frame_extents(conn: &RustConnection, win: Window, atoms: &Atoms) -> AppResult<(i32, i32, i32, i32)> {
    let r = conn.get_property(false, win, atoms.frame_extents, AtomEnum::CARDINAL, 0, 4)?.reply()?;
    let v: Vec<u32> = r.value32().map(|it| it.collect()).unwrap_or_default();
    if v.len() >= 4 { Ok((v[0] as i32, v[1] as i32, v[2] as i32, v[3] as i32)) }
    else { Ok((0, 0, 0, 0)) }
}
