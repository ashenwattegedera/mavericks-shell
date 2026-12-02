use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use mavericks_config::MavericksConfig;
use mavericks_design::DesignTokens;
use tracing_subscriber::EnvFilter;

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

        let tokens = DesignTokens::dark();
        let config = MavericksConfig::default();

        if let Some(display) = gdk::Display::default() {
            let provider = gtk4::CssProvider::new();
            provider.load_from_string(&mavericks_design::base_css(&tokens));
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let desktop_win = desktop::build_desktop(app, &tokens);
        let panel_win = panel::build_panel(app, &tokens);
        let dock_win = dock::build_dock(app, &tokens, config.animation.reduced_motion);

        desktop_win.present();
        panel_win.present();
        dock_win.present();
        tracing::info!("mavericks-shell desktop background, panel, and dock presented");
    });

    app.run()
}
