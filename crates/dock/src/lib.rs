//! Mavericks floating bottom dock layer surface with pointer-distance spring magnification.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use libadwaita as adw;
use mavericks_design::DesignTokens;
use mavericks_motion::{DockMagnificationConfig, Spring, SpringState, target_scale_for_distance};

struct DockItemSpec {
    name: &'static str,
    icon_name: &'static str,
    command: &'static [&'static str],
}

const STARTER_ITEMS: &[DockItemSpec] = &[
    DockItemSpec {
        name: "Files",
        icon_name: "org.gnome.Nautilus",
        command: &["nautilus"],
    },
    DockItemSpec {
        name: "Terminal",
        icon_name: "org.gnome.Console",
        command: &["kgx"],
    },
    DockItemSpec {
        name: "Text Editor",
        icon_name: "org.gnome.TextEditor",
        command: &["gnome-text-editor"],
    },
    DockItemSpec {
        name: "Web",
        icon_name: "firefox",
        command: &["firefox"],
    },
];

struct DockItemAnim {
    button: gtk4::Button,
    image: gtk4::Image,
    state: SpringState,
}

struct DockAnimator {
    spring: Spring,
    base_size: i32,
    reduced_motion: bool,
    config: DockMagnificationConfig,
    items: Vec<DockItemAnim>,
    last_frame_us: Option<i64>,
    tick_active: bool,
}

impl DockAnimator {
    fn set_targets_from_pointer(&mut self, dock_box: &gtk4::Box, pointer_x: f64) {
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
    reduced_motion: bool,
) -> gtk4::ApplicationWindow {
    let window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Mavericks Dock")
        .decorated(false)
        .build();

    window.add_css_class("mavericks-layer-window");

    // Layer-shell initialization MUST happen before presenting the window.
    window.init_layer_shell();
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

    let mut anim_items = Vec::with_capacity(STARTER_ITEMS.len());
    for item in STARTER_ITEMS {
        let (button, image) = build_dock_button(item, base_size);
        dock_box.append(&button);
        anim_items.push(DockItemAnim {
            button,
            image,
            state: SpringState::new(1.0),
        });
    }

    let animator = Rc::new(RefCell::new(DockAnimator {
        spring: Spring::responsive(),
        base_size,
        reduced_motion,
        config: DockMagnificationConfig::new(max_scale, influence_radius_px),
        items: anim_items,
        last_frame_us: None,
        tick_active: false,
    }));

    attach_shared_magnification(&dock_box, animator);

    window.set_child(Some(&dock_box));
    window
}

fn build_dock_button(spec: &DockItemSpec, base_size: i32) -> (gtk4::Button, gtk4::Image) {
    let image = gtk4::Image::from_icon_name(spec.icon_name);
    image.set_pixel_size(base_size);

    let button = gtk4::Button::builder()
        .child(&image)
        .tooltip_text(spec.name)
        .valign(gtk4::Align::End)
        .css_classes(["dock-item"])
        .build();

    let cmd = spec.command;
    let item_name = spec.name;
    button.connect_clicked(move |_| {
        if let Some((bin, args)) = cmd.split_first() {
            match std::process::Command::new(bin).args(args).spawn() {
                Ok(_) => tracing::info!(app = item_name, bin, "launched dock item"),
                Err(err) => {
                    tracing::warn!(app = item_name, bin, %err, "failed to launch dock item")
                }
            }
        }
    });

    (button, image)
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
