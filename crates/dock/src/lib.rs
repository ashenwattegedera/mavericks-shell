//! Mavericks floating bottom dock layer surface with frame-clock spring hover magnification.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use libadwaita as adw;
use mavericks_design::DesignTokens;
use mavericks_motion::{Spring, SpringState};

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
    dock_box.set_valign(gtk4::Align::Center);
    dock_box.set_halign(gtk4::Align::Center);

    let base_size = tokens.dock.icon_size;
    let hover_scale = (tokens.dock.max_hover_scale_percent as f64 / 100.0).max(1.0);

    for item in STARTER_ITEMS {
        let widget = build_dock_button(item, base_size, hover_scale, reduced_motion);
        dock_box.append(&widget);
    }

    window.set_child(Some(&dock_box));
    window
}

fn build_dock_button(
    spec: &DockItemSpec,
    base_size: i32,
    hover_scale: f64,
    reduced_motion: bool,
) -> gtk4::Button {
    let image = gtk4::Image::from_icon_name(spec.icon_name);
    image.set_pixel_size(base_size);

    let button = gtk4::Button::builder()
        .child(&image)
        .tooltip_text(spec.name)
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

    attach_spring_hover(&button, &image, base_size, hover_scale, reduced_motion);
    button
}

fn attach_spring_hover(
    button: &gtk4::Button,
    image: &gtk4::Image,
    base_size: i32,
    hover_scale: f64,
    reduced_motion: bool,
) {
    struct AnimController {
        spring: Spring,
        state: SpringState,
        last_frame_us: Option<i64>,
        tick_active: bool,
    }

    let ctrl = Rc::new(RefCell::new(AnimController {
        spring: Spring::responsive(),
        state: SpringState::new(1.0),
        last_frame_us: None,
        tick_active: false,
    }));

    let motion = gtk4::EventControllerMotion::new();

    let schedule_tick = {
        let button_weak = button.downgrade();
        let image_weak = image.downgrade();
        let ctrl_rc = Rc::clone(&ctrl);

        move |target: f64| {
            let mut c = ctrl_rc.borrow_mut();
            c.state.set_target(target);
            if c.tick_active {
                return;
            }
            c.last_frame_us = None;
            c.tick_active = true;
            drop(c);

            let Some(btn) = button_weak.upgrade() else {
                return;
            };
            let ctrl_tick = Rc::clone(&ctrl_rc);
            let image_tick = image_weak.clone();

            btn.add_tick_callback(move |_widget, frame_clock| {
                let Some(img) = image_tick.upgrade() else {
                    return glib::ControlFlow::Break;
                };

                let now_us = frame_clock.frame_time();
                let mut c = ctrl_tick.borrow_mut();
                let dt_secs = match c.last_frame_us {
                    Some(prev) if now_us > prev => (now_us - prev) as f64 / 1_000_000.0,
                    _ => 1.0 / 60.0,
                };
                c.last_frame_us = Some(now_us);

                let spring = c.spring;
                let settled =
                    spring.step_and_settle(&mut c.state, dt_secs, reduced_motion, 0.002, 0.01);
                let px = (base_size as f64 * c.state.position).round() as i32;
                img.set_pixel_size(px.max(base_size));

                if settled {
                    c.tick_active = false;
                    c.last_frame_us = None;
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
    };

    let enter_sched = schedule_tick.clone();
    motion.connect_enter(move |_, _, _| {
        enter_sched(hover_scale);
    });

    let leave_sched = schedule_tick;
    motion.connect_leave(move |_| {
        leave_sched(1.0);
    });

    button.add_controller(motion);
}
