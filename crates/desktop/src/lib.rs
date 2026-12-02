//! Mavericks Layer::Background desktop wallpaper surface.

use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;
use mavericks_design::DesignTokens;

/// Builds the full-output Mavericks desktop background surface on `Layer::Background`.
///
/// Uses `exclusive_zone = -1` so the wallpaper spans behind both the top panel
/// and floating dock without reserving layout space, and `KeyboardMode::None`
/// so normal windows never lose keyboard focus to the desktop backdrop.
pub fn build_desktop(app: &adw::Application, _tokens: &DesignTokens) -> gtk4::ApplicationWindow {
    let window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Mavericks Desktop")
        .decorated(false)
        .build();

    window.add_css_class("mavericks-layer-window");

    // Layer-shell initialization MUST happen before presenting the window.
    window.init_layer_shell();
    window.set_layer(Layer::Background);
    window.set_namespace(Some("mavericks-desktop"));
    window.set_anchor(Edge::Top, true);
    window.set_anchor(Edge::Bottom, true);
    window.set_anchor(Edge::Left, true);
    window.set_anchor(Edge::Right, true);
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(KeyboardMode::None);

    let backdrop = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    backdrop.add_css_class("mavericks-desktop-bg");
    backdrop.set_hexpand(true);
    backdrop.set_vexpand(true);

    window.set_child(Some(&backdrop));
    window
}
