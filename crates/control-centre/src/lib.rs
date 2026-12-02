//! Mavericks Control Centre (`Layer::Overlay`) and system integration service.

pub mod service;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;
use mavericks_design::DesignTokens;
use mavericks_ipc::system::{ControlAction, SystemStatusSnapshot};

pub use service::SystemStatusService;

/// Controller handle for toggling and updating the Control Centre overlay.
#[derive(Clone)]
pub struct ControlCentreHandle {
    window: gtk4::ApplicationWindow,
    apply_snapshot: Rc<dyn Fn(&SystemStatusSnapshot)>,
}

impl ControlCentreHandle {
    pub fn show(&self) {
        self.window.present();
    }

    pub fn hide(&self) {
        self.window.set_visible(false);
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    pub fn toggle(&self) {
        if self.is_visible() {
            self.hide();
        } else {
            self.show();
        }
    }

    pub fn apply_status(&self, snapshot: &SystemStatusSnapshot) {
        (self.apply_snapshot)(snapshot);
    }
}

/// Builds the Mavericks Control Centre popover overlay (`Layer::Overlay`).
pub fn build_control_centre(
    app: &adw::Application,
    tokens: &DesignTokens,
    action_tx: Sender<ControlAction>,
) -> ControlCentreHandle {
    let window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Mavericks Control Centre")
        .default_width(340)
        .decorated(false)
        .visible(false)
        .build();

    window.add_css_class("mavericks-layer-window");

    // Layer-shell initialization MUST happen before presenting the window.
    window.init_layer_shell();
    window.set_layer(Layer::Overlay);
    window.set_namespace(Some("mavericks-control-centre"));
    window.set_anchor(Edge::Top, true);
    window.set_anchor(Edge::Right, true);
    window.set_anchor(Edge::Left, false);
    window.set_anchor(Edge::Bottom, false);
    window.set_margin(Edge::Top, tokens.panel.height + 8);
    window.set_margin(Edge::Right, 12);
    window.set_keyboard_mode(KeyboardMode::OnDemand);

    let root = gtk4::Box::new(gtk4::Orientation::Vertical, tokens.spacing.large as i32);
    root.add_css_class("mavericks-control-centre");
    root.set_size_request(340, -1);

    let header = gtk4::Label::new(Some("Control Centre"));
    header.set_halign(gtk4::Align::Start);
    header.add_css_class("title-4");
    root.append(&header);

    // Quick toggle tiles row: Wi-Fi, Bluetooth, Do Not Disturb.
    let tiles_box = gtk4::Box::new(gtk4::Orientation::Horizontal, tokens.spacing.medium as i32);
    tiles_box.set_homogeneous(true);

    let wifi_btn = build_tile_button("network-wireless-symbolic", "Wi-Fi");
    let bt_btn = build_tile_button("bluetooth-active-symbolic", "Bluetooth");
    let dnd_btn = build_tile_button("notifications-disabled-symbolic", "Focus");

    tiles_box.append(&wifi_btn);
    tiles_box.append(&bt_btn);
    tiles_box.append(&dnd_btn);
    root.append(&tiles_box);

    // Audio section.
    let audio_section = gtk4::Box::new(gtk4::Orientation::Vertical, tokens.spacing.medium as i32);
    audio_section.add_css_class("cc-section");

    let audio_header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let mute_btn = gtk4::ToggleButton::new();
    mute_btn.set_icon_name("audio-volume-high-symbolic");
    mute_btn.add_css_class("flat");
    mute_btn.set_tooltip_text(Some("Mute / Unmute"));

    let audio_title = gtk4::Label::new(Some("Sound"));
    audio_title.set_halign(gtk4::Align::Start);
    audio_title.set_hexpand(true);
    audio_title.add_css_class("heading");

    let volume_lbl = gtk4::Label::new(Some("50%"));
    volume_lbl.add_css_class("widget-metric-value");

    audio_header.append(&mute_btn);
    audio_header.append(&audio_title);
    audio_header.append(&volume_lbl);

    let volume_scale = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 0.0, 100.0, 1.0);
    volume_scale.set_draw_value(false);
    volume_scale.set_value(50.0);

    audio_section.append(&audio_header);
    audio_section.append(&volume_scale);
    root.append(&audio_section);

    // Power & Session section.
    let session_section =
        gtk4::Box::new(gtk4::Orientation::Horizontal, tokens.spacing.medium as i32);
    session_section.add_css_class("cc-section");

    let battery_icon = gtk4::Image::from_icon_name("battery-good-symbolic");
    let battery_lbl = gtk4::Label::new(Some("AC Power"));
    battery_lbl.set_halign(gtk4::Align::Start);
    battery_lbl.set_hexpand(true);
    battery_lbl.add_css_class("widget-metric-label");

    let lock_btn = gtk4::Button::from_icon_name("system-lock-screen-symbolic");
    lock_btn.add_css_class("flat");
    lock_btn.set_tooltip_text(Some("Lock Session"));

    let suspend_btn = gtk4::Button::from_icon_name("system-suspend-symbolic");
    suspend_btn.add_css_class("flat");
    suspend_btn.set_tooltip_text(Some("Suspend"));

    session_section.append(&battery_icon);
    session_section.append(&battery_lbl);
    session_section.append(&lock_btn);
    session_section.append(&suspend_btn);
    root.append(&session_section);

    window.set_child(Some(&root));

    let updating_from_snapshot = Rc::new(Cell::new(false));

    let tx_wifi = action_tx.clone();
    let guard_wifi = Rc::clone(&updating_from_snapshot);
    wifi_btn.connect_toggled(move |btn| {
        if !guard_wifi.get() {
            let _ = tx_wifi.send(ControlAction::SetWifi(btn.is_active()));
        }
        set_active_tile_style(btn, btn.is_active());
    });

    let tx_bt = action_tx.clone();
    let guard_bt = Rc::clone(&updating_from_snapshot);
    bt_btn.connect_toggled(move |btn| {
        if !guard_bt.get() {
            let _ = tx_bt.send(ControlAction::SetBluetooth(btn.is_active()));
        }
        set_active_tile_style(btn, btn.is_active());
    });

    let tx_dnd = action_tx.clone();
    let guard_dnd = Rc::clone(&updating_from_snapshot);
    dnd_btn.connect_toggled(move |btn| {
        if !guard_dnd.get() {
            let _ = tx_dnd.send(ControlAction::SetDoNotDisturb(btn.is_active()));
        }
        set_active_tile_style(btn, btn.is_active());
    });

    let tx_mute = action_tx.clone();
    let guard_mute = Rc::clone(&updating_from_snapshot);
    mute_btn.connect_toggled(move |btn| {
        if !guard_mute.get() {
            let _ = tx_mute.send(ControlAction::SetMuted(btn.is_active()));
        }
    });

    let tx_vol = action_tx.clone();
    let guard_vol = Rc::clone(&updating_from_snapshot);
    let vol_lbl_weak = volume_lbl.downgrade();
    volume_scale.connect_value_changed(move |scale| {
        let pct = scale.value().round().clamp(0.0, 100.0) as u8;
        if let Some(lbl) = vol_lbl_weak.upgrade() {
            lbl.set_text(&format!("{pct}%"));
        }
        if !guard_vol.get() {
            let _ = tx_vol.send(ControlAction::SetVolume(pct));
        }
    });

    let tx_lock = action_tx.clone();
    let win_lock = window.downgrade();
    lock_btn.connect_clicked(move |_| {
        let _ = tx_lock.send(ControlAction::SessionLock);
        if let Some(w) = win_lock.upgrade() {
            w.set_visible(false);
        }
    });

    let tx_susp = action_tx;
    let win_susp = window.downgrade();
    suspend_btn.connect_clicked(move |_| {
        let _ = tx_susp.send(ControlAction::SessionSuspend);
        if let Some(w) = win_susp.upgrade() {
            w.set_visible(false);
        }
    });

    let key_ctrl = gtk4::EventControllerKey::new();
    let win_esc = window.downgrade();
    key_ctrl.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            if let Some(w) = win_esc.upgrade() {
                w.set_visible(false);
            }
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    window.add_controller(key_ctrl);

    let apply_snapshot: Rc<dyn Fn(&SystemStatusSnapshot)> = {
        let wifi_w = wifi_btn.downgrade();
        let bt_w = bt_btn.downgrade();
        let dnd_w = dnd_btn.downgrade();
        let mute_w = mute_btn.downgrade();
        let scale_w = volume_scale.downgrade();
        let vol_lbl_w = volume_lbl.downgrade();
        let bat_lbl_w = battery_lbl.downgrade();
        let guard = updating_from_snapshot;

        Rc::new(move |snap: &SystemStatusSnapshot| {
            guard.set(true);
            if let Some(b) = wifi_w.upgrade() {
                b.set_active(snap.wifi_enabled);
                set_active_tile_style(&b, snap.wifi_enabled);
            }
            if let Some(b) = bt_w.upgrade() {
                b.set_active(snap.bluetooth_enabled);
                set_active_tile_style(&b, snap.bluetooth_enabled);
            }
            if let Some(b) = dnd_w.upgrade() {
                b.set_active(snap.do_not_disturb);
                set_active_tile_style(&b, snap.do_not_disturb);
            }
            if let Some(m) = mute_w.upgrade() {
                m.set_active(snap.muted);
                m.set_icon_name(if snap.muted {
                    "audio-volume-muted-symbolic"
                } else {
                    "audio-volume-high-symbolic"
                });
            }
            if let Some(s) = scale_w.upgrade() {
                s.set_value(f64::from(snap.volume_percent));
            }
            if let Some(l) = vol_lbl_w.upgrade() {
                l.set_text(&format!("{}%", snap.volume_percent));
            }
            if let Some(l) = bat_lbl_w.upgrade() {
                let text = match snap.battery_percent {
                    Some(pct) if snap.battery_charging => format!("{pct}% (Charging)"),
                    Some(pct) => format!("{pct}%"),
                    None => "AC Power".to_string(),
                };
                l.set_text(&text);
            }
            guard.set(false);
        })
    };

    ControlCentreHandle {
        window,
        apply_snapshot,
    }
}

fn build_tile_button(icon_name: &str, label: &str) -> gtk4::ToggleButton {
    let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    vbox.set_halign(gtk4::Align::Center);
    let icon = gtk4::Image::from_icon_name(icon_name);
    icon.set_pixel_size(18);
    let text = gtk4::Label::new(Some(label));
    vbox.append(&icon);
    vbox.append(&text);

    let btn = gtk4::ToggleButton::new();
    btn.set_child(Some(&vbox));
    btn.add_css_class("cc-tile");
    btn
}

fn set_active_tile_style(btn: &gtk4::ToggleButton, active: bool) {
    if active {
        btn.add_css_class("cc-tile-active");
    } else {
        btn.remove_css_class("cc-tile-active");
    }
}
