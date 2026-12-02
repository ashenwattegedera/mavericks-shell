//! `org.freedesktop.Notifications` D-Bus server with `dev.mavericks.Notifications` fallback.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

use mavericks_ipc::system::{NotificationRecord, NotificationUrgency};
use zbus::blocking::{Connection, connection::Builder};
use zbus::zvariant::OwnedValue;

/// Events emitted from the D-Bus notification daemon to the GTK shell thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationEvent {
    Added(NotificationRecord),
    Closed(u32),
}

struct NotificationInterface {
    next_id: u32,
    tx: Sender<NotificationEvent>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl NotificationInterface {
    fn get_capabilities(&self) -> Vec<String> {
        vec![
            "body".to_string(),
            "icon-static".to_string(),
            "persistence".to_string(),
        ]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "mavericks-shell".to_string(),
            "Mavericks".to_string(),
            "0.2.0".to_string(),
            "1.2".to_string(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        _actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        _expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id > 0 {
            replaces_id
        } else {
            self.next_id = self.next_id.saturating_add(1).max(1);
            self.next_id
        };

        let urgency_byte = hints
            .get("urgency")
            .and_then(|val| {
                val.downcast_ref::<u8>()
                    .ok()
                    .or_else(|| val.downcast_ref::<u32>().ok().map(|v| v as u8))
            })
            .unwrap_or(1);

        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let record = NotificationRecord {
            id,
            app_name: if app_name.is_empty() {
                "Application".to_string()
            } else {
                app_name.to_string()
            },
            app_icon: if app_icon.is_empty() {
                "dialog-information-symbolic".to_string()
            } else {
                app_icon.to_string()
            },
            summary: summary.to_string(),
            body: body.to_string(),
            urgency: parse_urgency(urgency_byte),
            timestamp_unix_secs: now_secs,
        };

        let _ = self.tx.send(NotificationEvent::Added(record));
        id
    }

    fn close_notification(&mut self, id: u32) {
        let _ = self.tx.send(NotificationEvent::Closed(id));
    }
}

/// Maps FreeDesktop notification urgency byte (`0` = low, `1` = normal, `2` = critical).
pub fn parse_urgency(val: u8) -> NotificationUrgency {
    match val {
        0 => NotificationUrgency::Low,
        2 => NotificationUrgency::Critical,
        _ => NotificationUrgency::Normal,
    }
}

/// Live session D-Bus notification daemon.
pub struct NotificationDaemon {
    _connection: Option<Connection>,
    rx: Receiver<NotificationEvent>,
    pub bus_name: Option<String>,
}

impl NotificationDaemon {
    /// Starts the notification interface on session D-Bus.
    ///
    /// Attempts `org.freedesktop.Notifications` first; if another desktop daemon
    /// (such as host GNOME) already owns it, falls back to `dev.mavericks.Notifications`.
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();

        if let Some(conn) = try_bind_name("org.freedesktop.Notifications", tx.clone()) {
            tracing::info!("registered D-Bus interface on org.freedesktop.Notifications");
            return Self {
                _connection: Some(conn),
                rx,
                bus_name: Some("org.freedesktop.Notifications".to_string()),
            };
        }

        if let Some(conn) = try_bind_name("dev.mavericks.Notifications", tx) {
            tracing::info!(
                "org.freedesktop.Notifications already owned; registered fallback on \
                 dev.mavericks.Notifications (test with: busctl --user call \
                 dev.mavericks.Notifications /org/freedesktop/Notifications \
                 org.freedesktop.Notifications Notify susssasa{{sv}}i ...)"
            );
            return Self {
                _connection: Some(conn),
                rx,
                bus_name: Some("dev.mavericks.Notifications".to_string()),
            };
        }

        tracing::warn!("could not connect to session D-Bus; D-Bus notifications disabled");
        Self {
            _connection: None,
            rx,
            bus_name: None,
        }
    }

    pub fn drain_events(&self) -> Vec<NotificationEvent> {
        let mut events = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            events.push(ev);
        }
        events
    }
}

fn try_bind_name(bus_name: &str, tx: Sender<NotificationEvent>) -> Option<Connection> {
    let iface = NotificationInterface { next_id: 0, tx };
    Builder::session()
        .ok()?
        .name(bus_name)
        .ok()?
        .serve_at("/org/freedesktop/Notifications", iface)
        .ok()?
        .build()
        .ok()
}

#[cfg(test)]
mod tests {
    use mavericks_ipc::system::NotificationUrgency;

    use super::parse_urgency;

    #[test]
    fn maps_freedesktop_urgency_bytes() {
        assert_eq!(parse_urgency(0), NotificationUrgency::Low);
        assert_eq!(parse_urgency(1), NotificationUrgency::Normal);
        assert_eq!(parse_urgency(2), NotificationUrgency::Critical);
        assert_eq!(parse_urgency(99), NotificationUrgency::Normal);
    }
}
