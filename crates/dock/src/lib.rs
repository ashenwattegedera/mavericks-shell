//! Mavericks floating bottom dock layer surface with pointer-distance spring magnification
//! and live running application indicators.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use libadwaita as adw;
use mavericks_config::MavericksConfig;
use mavericks_design::DesignTokens;
use mavericks_ipc::compositor::WindowInfo;
use mavericks_motion::{DockMagnificationConfig, Spring, SpringState, target_scale_for_distance};
use window_tracker::{TrackerCommand, normalize_app_id};

/// Controller handle for updating running window indicators and dynamic dock entries.
#[derive(Clone)]
pub struct DockHandle {
    window: gtk4::ApplicationWindow,
    dock_box: gtk4::Box,
    animator: Rc<RefCell<DockAnimator>>,
    running_windows: Rc<RefCell<Vec<WindowInfo>>>,
    pinned_keys: Rc<HashSet<String>>,
    dynamic_keys: Rc<RefCell<Vec<String>>>,
    tracker_tx: Sender<TrackerCommand>,
}

impl DockHandle {
    pub fn window(&self) -> &gtk4::ApplicationWindow {
        &self.window
    }

    /// Updates running indicator dots and dynamic unpinned app buttons from live Wayland toplevels.
    pub fn update_toplevels(&self, windows: &[WindowInfo]) {
        *self.running_windows.borrow_mut() = windows.to_vec();

        let running_set: HashSet<String> = windows
            .iter()
            .map(|w| normalize_app_id(&w.app_id))
            .filter(|id| !id.is_empty())
            .collect();

        // Collect unique unpinned running app_ids in stable order.
        let mut next_dynamic = Vec::new();
        let mut seen_dynamic = HashSet::new();
        for win in windows {
            let norm = normalize_app_id(&win.app_id);
            if norm.is_empty()
                || self.pinned_keys.contains(&norm)
                || !seen_dynamic.insert(norm.clone())
            {
                continue;
            }
            next_dynamic.push(norm);
        }

        let dynamic_changed = *self.dynamic_keys.borrow() != next_dynamic;
        if dynamic_changed {
            self.rebuild_dynamic_items(&next_dynamic);
            *self.dynamic_keys.borrow_mut() = next_dynamic;
        }

        let anim = self.animator.borrow();
        for item in &anim.items {
            if running_set.contains(&item.app_key) {
                item.indicator.remove_css_class("dock-indicator-hidden");
            } else {
                item.indicator.add_css_class("dock-indicator-hidden");
            }
        }
    }

    fn rebuild_dynamic_items(&self, next_dynamic: &[String]) {
        let mut anim = self.animator.borrow_mut();
        while let Some(last) = anim.items.last() {
            if last.pinned {
                break;
            }
            let removed = anim.items.pop().expect("checked last");
            self.dock_box.remove(&removed.container);
        }

        let base_size = anim.base_size;
        for app_key in next_dynamic {
            let entry = resolve_dock_entry(app_key);
            let item = build_dock_item(
                &entry,
                false,
                base_size,
                &self.running_windows,
                &self.tracker_tx,
            );
            self.dock_box.append(&item.container);
            anim.items.push(item);
        }
    }
}

#[derive(Clone)]
struct DockAppEntry {
    app_key: String,
    name: String,
    app_info: Option<gio::AppInfo>,
    fallback_icon: String,
    fallback_cmd: Option<&'static [&'static str]>,
}

struct DockItemAnim {
    app_key: String,
    pinned: bool,
    container: gtk4::Box,
    button: gtk4::Button,
    image: gtk4::Image,
    indicator: gtk4::Box,
    state: SpringState,
}

struct DockAnimator {
    spring: Spring,
    base_size: i32,
    reduced_motion: bool,
    magnification_enabled: bool,
    config: DockMagnificationConfig,
    items: Vec<DockItemAnim>,
    last_frame_us: Option<i64>,
    tick_active: bool,
}

impl DockAnimator {
    fn set_targets_from_pointer(&mut self, dock_box: &gtk4::Box, pointer_x: f64) {
        if !self.magnification_enabled {
            self.reset_targets();
            return;
        }
        for item in &mut self.items {
            let target = match item.button.compute_bounds(dock_box) {
                Some(bounds) => {
                    let center_x = f64::from(bounds.x()) + f64::from(bounds.width()) * 0.5;
                    let distance_px = (pointer_x - center_x).abs();
                    target_scale_for_distance(distance_px, &self.config)
                }
                None => 1.0,
            };
            item.state.set_target(target);
        }
    }

    fn reset_targets(&mut self) {
        for item in &mut self.items {
            item.state.set_target(1.0);
        }
    }

    fn step_all(&mut self, now_us: i64) -> bool {
        let dt_secs = match self.last_frame_us {
            Some(prev) if now_us > prev => (now_us - prev) as f64 / 1_000_000.0,
            _ => 1.0 / 60.0,
        };
        self.last_frame_us = Some(now_us);

        let mut all_settled = true;
        for item in &mut self.items {
            let settled = self.spring.step_and_settle(
                &mut item.state,
                dt_secs,
                self.reduced_motion,
                0.002,
                0.01,
            );
            if !settled {
                all_settled = false;
            }
            let px = (f64::from(self.base_size) * item.state.position).round() as i32;
            item.image.set_pixel_size(px.max(self.base_size));
        }
        all_settled
    }
}

/// Builds the Mavericks floating bottom dock with zero exclusive zone.
pub fn build_dock(
    app: &adw::Application,
    tokens: &DesignTokens,
    config: &MavericksConfig,
    tracker_tx: Sender<TrackerCommand>,
    monitor: Option<&gdk::Monitor>,
) -> DockHandle {
    let window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Mavericks Dock")
        .decorated(false)
        .build();

    window.add_css_class("mavericks-layer-window");

    // Layer-shell initialization MUST happen before presenting the window.
    window.init_layer_shell();
    if let Some(mon) = monitor {
        window.set_monitor(Some(mon));
    }
    window.set_layer(Layer::Top);
    window.set_namespace(Some("mavericks-dock"));
    window.set_anchor(Edge::Bottom, true);
    window.set_anchor(Edge::Top, false);
    window.set_anchor(Edge::Left, false);
    window.set_anchor(Edge::Right, false);
    // Floating dock reserves no permanent workspace space.
    window.set_exclusive_zone(0);
    window.set_margin(Edge::Bottom, tokens.dock.bottom_margin);

    let dock_box = gtk4::Box::new(gtk4::Orientation::Horizontal, tokens.dock.item_spacing);
    dock_box.add_css_class("mavericks-dock");
    dock_box.add_css_class("shell-surface");
    dock_box.set_valign(gtk4::Align::End);
    dock_box.set_halign(gtk4::Align::Center);

    let base_size = tokens.dock.icon_size;
    let max_scale = (f64::from(tokens.dock.max_hover_scale_percent) / 100.0).max(1.0);
    let influence_radius_px = f64::from(tokens.dock.influence_radius_px);

    let running_windows: Rc<RefCell<Vec<WindowInfo>>> = Rc::new(RefCell::new(Vec::new()));
    let mut pinned_keys = HashSet::new();
    let mut anim_items = Vec::with_capacity(config.dock.pinned_apps.len());

    for raw_id in &config.dock.pinned_apps {
        let entry = resolve_dock_entry(raw_id);
        pinned_keys.insert(entry.app_key.clone());
        let item = build_dock_item(&entry, true, base_size, &running_windows, &tracker_tx);
        dock_box.append(&item.container);
        anim_items.push(item);
    }

    let animator = Rc::new(RefCell::new(DockAnimator {
        spring: Spring::responsive(),
        base_size,
        reduced_motion: config.animation.reduced_motion,
        magnification_enabled: config.dock.magnification,
        config: DockMagnificationConfig::new(max_scale, influence_radius_px),
        items: anim_items,
        last_frame_us: None,
        tick_active: false,
    }));

    attach_shared_magnification(&dock_box, Rc::clone(&animator));

    window.set_child(Some(&dock_box));

    DockHandle {
        window,
        dock_box,
        animator,
        running_windows,
        pinned_keys: Rc::new(pinned_keys),
        dynamic_keys: Rc::new(RefCell::new(Vec::new())),
        tracker_tx,
    }
}

fn resolve_dock_entry(raw_id: &str) -> DockAppEntry {
    let app_key = normalize_app_id(raw_id);

    let app_info = gio::AppInfo::all()
        .into_iter()
        .find(|info| info.id().is_some_and(|id| normalize_app_id(&id) == app_key));

    if let Some(ref info) = app_info {
        let name = info.display_name().to_string();
        return DockAppEntry {
            app_key,
            name,
            app_info,
            fallback_icon: "application-x-executable".to_string(),
            fallback_cmd: None,
        };
    }

    let (name, fallback_icon, fallback_cmd): (&str, &str, Option<&'static [&'static str]>) =
        match app_key.as_str() {
            "org.gnome.nautilus" => ("Files", "org.gnome.Nautilus", Some(&["nautilus"])),
            "org.gnome.console" => ("Terminal", "org.gnome.Console", Some(&["kgx"])),
            "org.gnome.texteditor" => (
                "Text Editor",
                "org.gnome.TextEditor",
                Some(&["gnome-text-editor"]),
            ),
            "firefox" => ("Web", "firefox", Some(&["firefox"])),
            _ => (
                app_key.rsplit('.').next().unwrap_or(&app_key),
                "application-x-executable",
                None,
            ),
        };

    let name = name.to_string();
    DockAppEntry {
        app_key,
        name,
        app_info: None,
        fallback_icon: fallback_icon.to_string(),
        fallback_cmd,
    }
}

fn build_dock_item(
    entry: &DockAppEntry,
    pinned: bool,
    base_size: i32,
    running_windows: &Rc<RefCell<Vec<WindowInfo>>>,
    tracker_tx: &Sender<TrackerCommand>,
) -> DockItemAnim {
    let image = match entry.app_info.as_ref().and_then(|info| info.icon()) {
        Some(gicon) => gtk4::Image::from_gicon(&gicon),
        None => gtk4::Image::from_icon_name(&entry.fallback_icon),
    };
    image.set_pixel_size(base_size);

    let button = gtk4::Button::builder()
        .child(&image)
        .tooltip_text(&entry.name)
        .valign(gtk4::Align::End)
        .css_classes(["dock-item"])
        .build();

    let indicator = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    indicator.add_css_class("dock-indicator");
    indicator.add_css_class("dock-indicator-hidden");
    indicator.set_halign(gtk4::Align::Center);

    let container = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    container.set_valign(gtk4::Align::End);
    container.append(&button);
    container.append(&indicator);

    let app_key = entry.app_key.clone();
    let app_name = entry.name.clone();
    let app_info = entry.app_info.clone();
    let fallback_cmd = entry.fallback_cmd;
    let windows_rc = Rc::clone(running_windows);
    let tx = tracker_tx.clone();

    button.connect_clicked(move |_| {
        let windows = windows_rc.borrow();
        let matching: Vec<&WindowInfo> = windows
            .iter()
            .filter(|w| normalize_app_id(&w.app_id) == app_key)
            .collect();

        if !matching.is_empty() {
            let next_target = if let Some(focused_idx) = matching.iter().position(|w| w.focused) {
                matching[(focused_idx + 1) % matching.len()].id
            } else {
                matching[0].id
            };
            let _ = tx.send(TrackerCommand::Activate(next_target));
            tracing::info!(app = %app_name, window = next_target.0, "activated running dock item");
            return;
        }
        drop(windows);

        if let Some(ref info) = app_info {
            match info.launch(&[], gio::AppLaunchContext::NONE) {
                Ok(()) => tracing::info!(app = %app_name, "launched dock item via GAppInfo"),
                Err(err) => tracing::warn!(app = %app_name, %err, "failed to launch GAppInfo"),
            }
        } else if let Some((bin, args)) = fallback_cmd.and_then(|cmd| cmd.split_first()) {
            match std::process::Command::new(bin).args(args).spawn() {
                Ok(_) => tracing::info!(app = %app_name, bin, "launched dock item"),
                Err(err) => {
                    tracing::warn!(app = %app_name, bin, %err, "failed to launch dock item")
                }
            }
        }
    });

    DockItemAnim {
        app_key: entry.app_key.clone(),
        pinned,
        container,
        button,
        image,
        indicator,
        state: SpringState::new(1.0),
    }
}

fn attach_shared_magnification(dock_box: &gtk4::Box, animator: Rc<RefCell<DockAnimator>>) {
    let motion = gtk4::EventControllerMotion::new();

    let ensure_tick = |box_ref: &gtk4::Box, anim_rc: &Rc<RefCell<DockAnimator>>| {
        let mut anim = anim_rc.borrow_mut();
        if anim.tick_active {
            return;
        }
        anim.last_frame_us = None;
        anim.tick_active = true;
        drop(anim);

        let anim_tick = Rc::clone(anim_rc);
        box_ref.add_tick_callback(move |_widget, frame_clock| {
            let now_us = frame_clock.frame_time();
            let mut anim = anim_tick.borrow_mut();
            let settled = anim.step_all(now_us);
            if settled {
                anim.tick_active = false;
                anim.last_frame_us = None;
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    };

    let enter_box = dock_box.downgrade();
    let enter_anim = Rc::clone(&animator);
    motion.connect_enter(move |_, x, _| {
        if let Some(box_widget) = enter_box.upgrade() {
            enter_anim
                .borrow_mut()
                .set_targets_from_pointer(&box_widget, x);
            ensure_tick(&box_widget, &enter_anim);
        }
    });

    let move_box = dock_box.downgrade();
    let move_anim = Rc::clone(&animator);
    motion.connect_motion(move |_, x, _| {
        if let Some(box_widget) = move_box.upgrade() {
            move_anim
                .borrow_mut()
                .set_targets_from_pointer(&box_widget, x);
            ensure_tick(&box_widget, &move_anim);
        }
    });

    let leave_box = dock_box.downgrade();
    let leave_anim = animator;
    motion.connect_leave(move |_| {
        if let Some(box_widget) = leave_box.upgrade() {
            leave_anim.borrow_mut().reset_targets();
            ensure_tick(&box_widget, &leave_anim);
        }
    });

    dock_box.add_controller(motion);
}
