use std::time::Duration;

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use mavericks_config::MavericksConfig;
use mavericks_design::DesignTokens;
use tracing_subscriber::EnvFilter;
use window_tracker::WindowTracker;

fn main() -> glib::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let app = adw::Application::builder()
        .application_id("dev.mavericks.Shell")
        .build();

    app.connect_activate(|app| {
        if !gtk4_layer_shell::is_supported() {
            tracing::error!(
                "zwlr_layer_shell_v1 is not supported on this Wayland display. \
                 Launch inside nested labwc via lab/scripts/run-shell.sh (not host GNOME)."
            );
            app.quit();
            return;
        }

        let (config, from_file) = match MavericksConfig::load_from_default_path() {
            Ok(res) => res,
            Err(err) => {
                tracing::warn!(%err, "failed to load config file; using defaults");
                (MavericksConfig::default(), false)
            }
        };
        tracing::info!(
            loaded_from_file = from_file,
            "loaded Mavericks configuration"
        );

        let tokens = DesignTokens::dark();
        if let Some(display) = gdk::Display::default() {
            let provider = gtk4::CssProvider::new();
            provider.load_from_string(&mavericks_design::base_css(&tokens));
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let tracker = WindowTracker::start();
        let desktop_handle = desktop::build_desktop(app, &tokens, &config.desktop);
        let panel_handle = panel::build_panel(app, &tokens);
        let dock_handle = dock::build_dock(app, &tokens, &config, tracker.command_sender());
        let launcher_handle = launcher::build_launcher(app, &tokens);

        let toggle_launcher = gio::SimpleAction::new("toggle-launcher", None);
        let launcher_for_action = launcher_handle.clone();
        toggle_launcher.connect_activate(move |_, _| {
            launcher_for_action.toggle();
        });
        app.add_action(&toggle_launcher);

        let toggle_edit_mode = gio::SimpleAction::new("toggle-edit-mode", None);
        let desktop_for_action = desktop_handle.clone();
        toggle_edit_mode.connect_activate(move |_, _| {
            desktop_for_action.toggle_edit_mode();
        });
        app.add_action(&toggle_edit_mode);

        desktop_handle.window().present();
        panel_handle.window().present();
        dock_handle.window().present();
        tracing::info!(
            "mavericks-shell desktop, panel, dock, launcher, and window-tracker initialized"
        );

        glib::timeout_add_local(Duration::from_millis(50), move || {
            if let Some(windows) = tracker.try_latest_snapshot() {
                let focused = windows.iter().find(|w| w.focused);
                panel_handle.set_focused_window(focused);
                dock_handle.update_toplevels(&windows);
            }
            glib::ControlFlow::Continue
        });
    });

    app.run()
}
