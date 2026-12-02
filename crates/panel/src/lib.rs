//! Mavericks translucent top panel layer surface.

use gtk4::glib;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use libadwaita as adw;
use mavericks_design::DesignTokens;
use mavericks_ipc::menu::{FocusedAppMenu, MenuIntegrationType, MenuItem, MenuModel};

/// Builds the Mavericks top panel as a Wayland layer-shell surface with positive exclusive zone.
pub fn build_panel(app: &adw::Application, tokens: &DesignTokens) -> gtk4::ApplicationWindow {
    let window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Mavericks Panel")
        .default_height(tokens.panel.height)
        .decorated(false)
        .build();

    window.add_css_class("mavericks-layer-window");

    // Layer-shell initialization MUST happen before presenting the window.
    window.init_layer_shell();
    window.set_layer(Layer::Top);
    window.set_namespace(Some("mavericks-panel"));
    window.set_anchor(Edge::Top, true);
    window.set_anchor(Edge::Left, true);
    window.set_anchor(Edge::Right, true);
    window.set_anchor(Edge::Bottom, false);
    window.auto_exclusive_zone_enable();

    let root = gtk4::CenterBox::new();
    root.add_css_class("mavericks-panel");
    root.add_css_class("shell-surface");
    root.set_height_request(tokens.panel.height);

    // Start region: System menu + active application placeholder.
    let start_box = gtk4::Box::new(gtk4::Orientation::Horizontal, tokens.spacing.small as i32);
    start_box.set_valign(gtk4::Align::Center);

    let system_menu = build_system_menu_button(app);
    let fallback_app = default_focused_menu();
    let active_app_label = gtk4::Label::new(Some(&fallback_app.application_name));
    active_app_label.add_css_class("panel-app-title");

    start_box.append(&system_menu);
    start_box.append(&active_app_label);
    root.set_start_widget(Some(&start_box));

    // End region: system status icons + live clock.
    let end_box = gtk4::Box::new(gtk4::Orientation::Horizontal, tokens.spacing.medium as i32);
    end_box.set_valign(gtk4::Align::Center);

    for icon_name in [
        "network-wireless-signal-excellent-symbolic",
        "audio-volume-high-symbolic",
        "battery-good-symbolic",
    ] {
        let icon = gtk4::Image::from_icon_name(icon_name);
        icon.add_css_class("panel-status");
        end_box.append(&icon);
    }

    let clock_label = gtk4::Label::new(Some(&current_clock_text()));
    clock_label.add_css_class("panel-clock");
    end_box.append(&clock_label);

    let clock_ref = clock_label.downgrade();
    glib::timeout_add_seconds_local(1, move || match clock_ref.upgrade() {
        Some(label) => {
            label.set_text(&current_clock_text());
            glib::ControlFlow::Continue
        }
        None => glib::ControlFlow::Break,
    });

    root.set_end_widget(Some(&end_box));
    window.set_child(Some(&root));
    window
}

fn build_system_menu_button(app: &adw::Application) -> gtk4::MenuButton {
    let popover_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    popover_box.set_margin_top(6);
    popover_box.set_margin_bottom(6);
    popover_box.set_margin_start(6);
    popover_box.set_margin_end(6);

    let about_btn = gtk4::Button::with_label("About Mavericks");
    about_btn.add_css_class("flat");
    let info_label = gtk4::Label::new(Some("Mavericks Shell Lab 0.1"));
    info_label.set_visible(false);
    info_label.add_css_class("dim-label");

    let info_ref = info_label.downgrade();
    about_btn.connect_clicked(move |_| {
        if let Some(lbl) = info_ref.upgrade() {
            lbl.set_visible(!lbl.is_visible());
        }
    });

    let quit_btn = gtk4::Button::with_label("Quit Shell");
    quit_btn.add_css_class("flat");
    let app_weak = app.downgrade();
    quit_btn.connect_clicked(move |_| {
        if let Some(app) = app_weak.upgrade() {
            app.quit();
        }
    });

    popover_box.append(&about_btn);
    popover_box.append(&info_label);
    popover_box.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    popover_box.append(&quit_btn);

    let popover = gtk4::Popover::builder().child(&popover_box).build();

    gtk4::MenuButton::builder()
        .label("Mavericks")
        .popover(&popover)
        .css_classes(["panel-button"])
        .build()
}

fn default_focused_menu() -> FocusedAppMenu {
    FocusedAppMenu {
        application_id: "dev.mavericks.Shell".to_string(),
        application_name: "Mavericks".to_string(),
        integration_type: MenuIntegrationType::Fallback,
        menu_model: MenuModel {
            sections: vec![MenuItem {
                id: "app".to_string(),
                label: "Mavericks".to_string(),
                enabled: true,
                children: Vec::new(),
            }],
        },
    }
}

fn current_clock_text() -> String {
    glib::DateTime::now_local()
        .ok()
        .and_then(|dt| dt.format("%a %b %e  %H:%M:%S").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "--:--:--".to_string())
}
