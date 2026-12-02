//! Wayland foreign toplevel window tracker (`zwlr_foreign_toplevel_manager_v1`).

use std::collections::HashMap;
use std::os::fd::{AsFd, AsRawFd};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use mavericks_ipc::compositor::{WindowId, WindowInfo, WindowState, WorkspaceId};
use wayland_client::backend::ObjectId;
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
};

/// Commands sent from the GTK shell thread to the Wayland tracker thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackerCommand {
    Activate(WindowId),
    Close(WindowId),
    Shutdown,
}

/// Handle to the running foreign-toplevel Wayland tracker background thread.
pub struct WindowTracker {
    cmd_tx: Sender<TrackerCommand>,
    snapshot_rx: Receiver<Vec<WindowInfo>>,
    _join: Option<JoinHandle<()>>,
}

impl WindowTracker {
    /// Spawns the tracker thread. Gracefully degrades to an empty window list if
    /// `zwlr_foreign_toplevel_manager_v1` is unavailable on the current compositor.
    pub fn start() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (snapshot_tx, snapshot_rx) = mpsc::channel();

        let join = thread::Builder::new()
            .name("mavericks-window-tracker".to_string())
            .spawn(move || {
                if let Err(err) = run_tracker_loop(cmd_rx, snapshot_tx) {
                    tracing::warn!(%err, "window-tracker exited");
                }
            })
            .ok();

        Self {
            cmd_tx,
            snapshot_rx,
            _join: join,
        }
    }

    /// Requests the compositor to focus/activate `window_id`.
    pub fn activate(&self, window_id: WindowId) {
        let _ = self.cmd_tx.send(TrackerCommand::Activate(window_id));
    }

    /// Requests the compositor to close `window_id`.
    pub fn close(&self, window_id: WindowId) {
        let _ = self.cmd_tx.send(TrackerCommand::Close(window_id));
    }

    /// Returns a clone of the command sender so shell widgets can issue window actions.
    pub fn command_sender(&self) -> Sender<TrackerCommand> {
        self.cmd_tx.clone()
    }

    /// Drains pending snapshots and returns the most recent `Vec<WindowInfo>`, if any.
    pub fn try_latest_snapshot(&self) -> Option<Vec<WindowInfo>> {
        let mut latest = None;
        while let Ok(snapshot) = self.snapshot_rx.try_recv() {
            latest = Some(snapshot);
        }
        latest
    }
}

impl Drop for WindowTracker {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(TrackerCommand::Shutdown);
    }
}

/// Normalizes an application or `.desktop` ID for case-insensitive matching.
pub fn normalize_app_id(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    trimmed
        .strip_suffix(".desktop")
        .unwrap_or(&trimmed)
        .to_string()
}

/// Parses a Wayland `zwlr_foreign_toplevel_handle_v1::Event::State` byte array into
/// `(WindowState, focused)`.
pub fn parse_toplevel_states(bytes: &[u8]) -> (WindowState, bool) {
    let mut maximized = false;
    let mut minimized = false;
    let mut fullscreen = false;
    let mut activated = false;

    for &chunk in bytes.as_chunks::<4>().0 {
        let val = u32::from_ne_bytes(chunk);
        match val {
            0 => maximized = true,
            1 => minimized = true,
            2 => activated = true,
            3 => fullscreen = true,
            _ => {}
        }
    }

    let state = if fullscreen {
        WindowState::Fullscreen
    } else if minimized {
        WindowState::Minimized
    } else if maximized {
        WindowState::Maximized
    } else {
        WindowState::Normal
    };

    (state, activated)
}

#[derive(Debug, Clone)]
struct TrackedWindow {
    id: WindowId,
    handle: ZwlrForeignToplevelHandleV1,
    app_id: String,
    title: String,
    state: WindowState,
    focused: bool,
}

struct TrackerState {
    manager: Option<ZwlrForeignToplevelManagerV1>,
    seat: Option<wl_seat::WlSeat>,
    next_id: u64,
    windows: HashMap<ObjectId, TrackedWindow>,
    order: Vec<ObjectId>,
    snapshot_tx: Sender<Vec<WindowInfo>>,
}

impl TrackerState {
    fn emit_snapshot(&self) {
        let list: Vec<WindowInfo> = self
            .order
            .iter()
            .filter_map(|oid| self.windows.get(oid))
            .map(|w| WindowInfo {
                id: w.id,
                app_id: w.app_id.clone(),
                title: w.title.clone(),
                workspace: WorkspaceId(0),
                state: w.state,
                focused: w.focused,
            })
            .collect();
        let _ = self.snapshot_tx.send(list);
    }

    fn find_by_window_id(&self, target: WindowId) -> Option<&TrackedWindow> {
        self.windows.values().find(|w| w.id == target)
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for TrackerState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            if interface == ZwlrForeignToplevelManagerV1::interface().name
                && state.manager.is_none()
            {
                let mgr = registry.bind::<ZwlrForeignToplevelManagerV1, _, _>(
                    name,
                    version.min(3),
                    qh,
                    (),
                );
                state.manager = Some(mgr);
                tracing::info!(
                    version = version.min(3),
                    "bound zwlr_foreign_toplevel_manager_v1"
                );
            } else if interface == wl_seat::WlSeat::interface().name && state.seat.is_none() {
                let seat = registry.bind::<wl_seat::WlSeat, _, _>(name, version.min(5), qh, ());
                state.seat = Some(seat);
            }
        }
    }
}

delegate_noop!(TrackerState: ignore wl_seat::WlSeat);

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for TrackerState {
    fn event(
        state: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } => {
                let oid = toplevel.id();
                state.next_id += 1;
                let id = WindowId(state.next_id);
                state.windows.insert(
                    oid.clone(),
                    TrackedWindow {
                        id,
                        handle: toplevel,
                        app_id: String::new(),
                        title: String::new(),
                        state: WindowState::Normal,
                        focused: false,
                    },
                );
                state.order.push(oid);
            }
            zwlr_foreign_toplevel_manager_v1::Event::Finished => {
                tracing::info!("zwlr_foreign_toplevel_manager_v1 finished");
                state.windows.clear();
                state.order.clear();
                state.emit_snapshot();
            }
            _ => {}
        }
    }

    event_created_child!(TrackerState, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for TrackerState {
    fn event(
        state: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let oid = handle.id();
        match event {
            zwlr_foreign_toplevel_handle_v1::Event::Title { title } => {
                if let Some(w) = state.windows.get_mut(&oid) {
                    w.title = title;
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::AppId { app_id } => {
                if let Some(w) = state.windows.get_mut(&oid) {
                    w.app_id = app_id;
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::State { state: raw } => {
                let (win_state, focused) = parse_toplevel_states(&raw);
                if let Some(w) = state.windows.get_mut(&oid) {
                    w.state = win_state;
                    w.focused = focused;
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::Done => {
                state.emit_snapshot();
            }
            zwlr_foreign_toplevel_handle_v1::Event::Closed => {
                state.windows.remove(&oid);
                state.order.retain(|id| id != &oid);
                handle.destroy();
                state.emit_snapshot();
            }
            _ => {}
        }
    }
}

fn run_tracker_loop(
    cmd_rx: Receiver<TrackerCommand>,
    snapshot_tx: Sender<Vec<WindowInfo>>,
) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("Wayland connect failed: {e}"))?;
    let display = conn.display();
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let _registry = display.get_registry(&qh, ());

    let mut state = TrackerState {
        manager: None,
        seat: None,
        next_id: 0,
        windows: HashMap::new(),
        order: Vec::new(),
        snapshot_tx,
    };

    queue
        .roundtrip(&mut state)
        .map_err(|e| format!("initial roundtrip failed: {e}"))?;

    if state.manager.is_none() {
        tracing::warn!(
            "zwlr_foreign_toplevel_manager_v1 is not advertised by compositor; \
             window focus and dock running indicators disabled"
        );
    }

    // Second roundtrip delivers initial toplevels bound by the manager.
    queue
        .roundtrip(&mut state)
        .map_err(|e| format!("toplevel roundtrip failed: {e}"))?;
    state.emit_snapshot();

    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                TrackerCommand::Activate(id) => {
                    if let (Some(win), Some(seat)) = (state.find_by_window_id(id), &state.seat) {
                        win.handle.activate(seat);
                    }
                }
                TrackerCommand::Close(id) => {
                    if let Some(win) = state.find_by_window_id(id) {
                        win.handle.close();
                    }
                }
                TrackerCommand::Shutdown => return Ok(()),
            }
        }

        queue
            .dispatch_pending(&mut state)
            .map_err(|e| format!("dispatch_pending failed: {e}"))?;
        let _ = conn.flush();

        if let Some(guard) = conn.prepare_read() {
            let mut pfd = libc::pollfd {
                fd: conn.as_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let poll_res = unsafe { libc::poll(&mut pfd, 1, 50) };
            if poll_res > 0 {
                let _ = guard.read();
            } else {
                drop(guard);
            }
        }

        queue
            .dispatch_pending(&mut state)
            .map_err(|e| format!("post-read dispatch failed: {e}"))?;
    }
}

#[cfg(test)]
mod tests {
    use mavericks_ipc::compositor::WindowState;

    use super::{normalize_app_id, parse_toplevel_states};

    fn encode_states(vals: &[u32]) -> Vec<u8> {
        vals.iter().flat_map(|v| v.to_ne_bytes()).collect()
    }

    #[test]
    fn parses_toplevel_states_correctly() {
        assert_eq!(parse_toplevel_states(&[]), (WindowState::Normal, false));
        assert_eq!(
            parse_toplevel_states(&encode_states(&[2])),
            (WindowState::Normal, true)
        );
        assert_eq!(
            parse_toplevel_states(&encode_states(&[0, 2])),
            (WindowState::Maximized, true)
        );
        assert_eq!(
            parse_toplevel_states(&encode_states(&[1])),
            (WindowState::Minimized, false)
        );
        assert_eq!(
            parse_toplevel_states(&encode_states(&[3, 0, 2])),
            (WindowState::Fullscreen, true)
        );
    }

    #[test]
    fn normalizes_app_ids_and_desktop_suffixes() {
        assert_eq!(
            normalize_app_id("org.gnome.Nautilus.desktop"),
            "org.gnome.nautilus"
        );
        assert_eq!(normalize_app_id("org.gnome.Nautilus"), "org.gnome.nautilus");
        assert_eq!(normalize_app_id("  Firefox.DESKTOP "), "firefox");
    }
}
