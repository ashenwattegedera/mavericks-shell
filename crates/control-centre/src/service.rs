//! Background system status service communicating with NetworkManager, BlueZ,
//! UPower, WirePlumber (`wpctl`), and `systemd-logind`.

use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use mavericks_ipc::system::{ControlAction, SystemStatusSnapshot};
use zbus::blocking::{Connection, Proxy};

const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Handle to the background system status and control worker thread.
pub struct SystemStatusService {
    action_tx: Sender<ControlAction>,
    snapshot_rx: Receiver<SystemStatusSnapshot>,
    _join: Option<JoinHandle<()>>,
}

impl SystemStatusService {
    pub fn start() -> Self {
        let (action_tx, action_rx) = mpsc::channel();
        let (snapshot_tx, snapshot_rx) = mpsc::channel();

        let join = thread::Builder::new()
            .name("mavericks-system-status".to_string())
            .spawn(move || run_service_loop(action_rx, snapshot_tx))
            .ok();

        Self {
            action_tx,
            snapshot_rx,
            _join: join,
        }
    }

    pub fn command_sender(&self) -> Sender<ControlAction> {
        self.action_tx.clone()
    }

    pub fn try_latest_snapshot(&self) -> Option<SystemStatusSnapshot> {
        let mut latest = None;
        while let Ok(snapshot) = self.snapshot_rx.try_recv() {
            latest = Some(snapshot);
        }
        latest
    }
}

/// Parses `wpctl get-volume @DEFAULT_AUDIO_SINK@` output into `(volume_percent, muted)`.
pub fn parse_wpctl_volume(output: &str) -> Option<(u8, bool)> {
    let muted = output.contains("[MUTED]");
    let after_prefix = output.split("Volume:").nth(1)?;
    let num_token = after_prefix.split_whitespace().next()?;
    let linear: f64 = num_token.parse().ok()?;
    let percent = (linear * 100.0).round().clamp(0.0, 150.0) as u8;
    Some((percent.min(100), muted))
}

fn run_service_loop(action_rx: Receiver<ControlAction>, snapshot_tx: Sender<SystemStatusSnapshot>) {
    let conn = match Connection::system() {
        Ok(c) => Some(c),
        Err(err) => {
            tracing::warn!(%err, "system D-Bus connection failed; using partial status");
            None
        }
    };

    let mut dnd = false;
    let mut snapshot = collect_snapshot(conn.as_ref(), dnd);
    let _ = snapshot_tx.send(snapshot.clone());
    let mut last_poll = Instant::now();

    loop {
        match action_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(action) => {
                apply_action(conn.as_ref(), action, &mut dnd);
                snapshot = collect_snapshot(conn.as_ref(), dnd);
                let _ = snapshot_tx.send(snapshot.clone());
                last_poll = Instant::now();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if last_poll.elapsed() >= POLL_INTERVAL {
                    let next = collect_snapshot(conn.as_ref(), dnd);
                    if next != snapshot {
                        snapshot = next;
                        let _ = snapshot_tx.send(snapshot.clone());
                    }
                    last_poll = Instant::now();
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn collect_snapshot(conn: Option<&Connection>, do_not_disturb: bool) -> SystemStatusSnapshot {
    let mut snap = SystemStatusSnapshot {
        do_not_disturb,
        ..SystemStatusSnapshot::default()
    };

    if let Some((vol, muted)) = read_wpctl_volume() {
        snap.volume_percent = vol;
        snap.muted = muted;
    }

    if let Some(c) = conn {
        if let Some(wifi) = read_nm_wifi(c) {
            snap.wifi_enabled = wifi;
        }
        if let Some(bt) = read_bluez_powered(c) {
            snap.bluetooth_enabled = bt;
        }
        if let Some((pct, charging)) = read_upower_battery(c) {
            snap.battery_percent = Some(pct);
            snap.battery_charging = charging;
        }
    }

    snap
}

fn apply_action(conn: Option<&Connection>, action: ControlAction, dnd: &mut bool) {
    match action {
        ControlAction::SetWifi(enabled) => {
            if let Some(c) = conn
                && let Ok(proxy) = Proxy::new(
                    c,
                    "org.freedesktop.NetworkManager",
                    "/org/freedesktop/NetworkManager",
                    "org.freedesktop.NetworkManager",
                )
                && let Err(err) = proxy.set_property("WirelessEnabled", enabled)
            {
                tracing::warn!(%err, "failed to toggle NetworkManager WirelessEnabled");
            }
        }
        ControlAction::SetBluetooth(enabled) => {
            if let Some(c) = conn
                && let Ok(proxy) =
                    Proxy::new(c, "org.bluez", "/org/bluez/hci0", "org.bluez.Adapter1")
                && let Err(err) = proxy.set_property("Powered", enabled)
            {
                tracing::warn!(%err, "failed to toggle BlueZ Powered");
            }
        }
        ControlAction::SetVolume(pct) => {
            let clamped = pct.min(100);
            let arg = format!("{clamped}%");
            if let Err(err) = Command::new("wpctl")
                .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &arg])
                .output()
            {
                tracing::warn!(%err, "wpctl set-volume failed");
            }
        }
        ControlAction::SetMuted(muted) => {
            let flag = if muted { "1" } else { "0" };
            if let Err(err) = Command::new("wpctl")
                .args(["set-mute", "@DEFAULT_AUDIO_SINK@", flag])
                .output()
            {
                tracing::warn!(%err, "wpctl set-mute failed");
            }
        }
        ControlAction::SetDoNotDisturb(val) => {
            *dnd = val;
        }
        ControlAction::SessionLock => {
            if let Some(c) = conn
                && let Ok(proxy) = Proxy::new(
                    c,
                    "org.freedesktop.login1",
                    "/org/freedesktop/login1",
                    "org.freedesktop.login1.Manager",
                )
                && let Err(err) = proxy.call::<_, _, ()>("LockSessions", &())
            {
                tracing::warn!(%err, "logind LockSessions failed");
            }
        }
        ControlAction::SessionSuspend => {
            if let Some(c) = conn
                && let Ok(proxy) = Proxy::new(
                    c,
                    "org.freedesktop.login1",
                    "/org/freedesktop/login1",
                    "org.freedesktop.login1.Manager",
                )
                && let Err(err) = proxy.call::<_, _, ()>("Suspend", &(true,))
            {
                tracing::warn!(%err, "logind Suspend failed");
            }
        }
    }
}

fn read_wpctl_volume() -> Option<(u8, bool)> {
    let out = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_wpctl_volume(&text)
}

fn read_nm_wifi(conn: &Connection) -> Option<bool> {
    let proxy = Proxy::new(
        conn,
        "org.freedesktop.NetworkManager",
        "/org/freedesktop/NetworkManager",
        "org.freedesktop.NetworkManager",
    )
    .ok()?;
    proxy.get_property::<bool>("WirelessEnabled").ok()
}

fn read_bluez_powered(conn: &Connection) -> Option<bool> {
    let proxy = Proxy::new(conn, "org.bluez", "/org/bluez/hci0", "org.bluez.Adapter1").ok()?;
    proxy.get_property::<bool>("Powered").ok()
}

fn read_upower_battery(conn: &Connection) -> Option<(u8, bool)> {
    let proxy = Proxy::new(
        conn,
        "org.freedesktop.UPower",
        "/org/freedesktop/UPower/devices/DisplayDevice",
        "org.freedesktop.UPower.Device",
    )
    .ok()?;
    let present = proxy.get_property::<bool>("IsPresent").ok()?;
    if !present {
        return None;
    }
    let pct = proxy.get_property::<f64>("Percentage").ok()?;
    let state = proxy.get_property::<u32>("State").unwrap_or(0);
    // UPower Device State: 1 = Charging, 4 = Fully charged.
    let charging = state == 1 || state == 4;
    Some((pct.round().clamp(0.0, 100.0) as u8, charging))
}

#[cfg(test)]
mod tests {
    use super::parse_wpctl_volume;

    #[test]
    fn parses_wpctl_volume_and_mute_state() {
        assert_eq!(parse_wpctl_volume("Volume: 0.65\n"), Some((65, false)));
        assert_eq!(
            parse_wpctl_volume("Volume: 0.40 [MUTED]\n"),
            Some((40, true))
        );
        assert_eq!(parse_wpctl_volume("Volume: 0.00\n"), Some((0, false)));
        assert_eq!(parse_wpctl_volume("invalid"), None);
    }
}
