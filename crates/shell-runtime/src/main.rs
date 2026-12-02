use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use control_centre::SystemStatusService;
use desktop::DesktopHandle;
use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use mavericks_config::MavericksConfig;
use mavericks_design::DesignTokens;
use mavericks_ipc::compositor::WindowInfo;
use mavericks_ipc::system::SystemStatusSnapshot;
use notifications::{NotificationDaemon, NotificationEvent};
use panel::PanelHandle;
use tracing_subscriber::EnvFilter;
use window_tracker::WindowTracker;

struct OutputSurfaces {
    monitor: Option<gdk::Monitor>,
    desktop: DesktopHandle,
    panel: PanelHandle,
}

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
        let Some(display) = gdk::Display::default() else {
            tracing::error!("no default GDK display available");
            app.quit();
            return;
        };

        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&mavericks_design::base_css(&tokens));
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let tracker = WindowTracker::start();
        let status_service = SystemStatusService::start();
        let notification_daemon = NotificationDaemon::start();

        let outputs: Rc<RefCell<Vec<OutputSurfaces>>> = Rc::new(RefCell::new(Vec::new()));
        let latest_windows: Rc<RefCell<Vec<WindowInfo>>> = Rc::new(RefCell::new(Vec::new()));
        let latest_status: Rc<RefCell<SystemStatusSnapshot>> =
            Rc::new(RefCell::new(SystemStatusSnapshot::default()));

        let launcher_handle = launcher::build_launcher(app, &tokens);
        let control_centre =
            control_centre::build_control_centre(app, &tokens, status_service.command_sender());
        let notification_centre = notifications::build_notification_centre(app, &tokens);

        let outputs_unread = Rc::clone(&outputs);
        notification_centre.on_unread_changed(move |count| {
            for out in outputs_unread.borrow().iter() {
                out.panel.set_unread_notifications(count);
            }
        });

        let monitors = display.monitors();
        let primary_monitor = monitors
            .item(0)
            .and_then(|obj| obj.downcast::<gdk::Monitor>().ok());

        let dock_handle = dock::build_dock(
            app,
            &tokens,
            &config,
            tracker.command_sender(),
            primary_monitor.as_ref(),
        );

        let sync_outputs = {
            let app_weak = app.downgrade();
            let tokens = tokens.clone();
            let desktop_cfg = config.desktop.clone();
            let outputs = Rc::clone(&outputs);
            let latest_windows = Rc::clone(&latest_windows);
            let latest_status = Rc::clone(&latest_status);
            let notif_handle = notification_centre.clone();
            let monitors = monitors.clone();

            Rc::new(move || {
                let Some(app) = app_weak.upgrade() else {
                    return;
                };
                let mut current_monitors = Vec::new();
                for idx in 0..monitors.n_items() {
                    if let Some(mon) = monitors
                        .item(idx)
                        .and_then(|obj| obj.downcast::<gdk::Monitor>().ok())
                    {
                        current_monitors.push(mon);
                    }
                }

                let mut list = outputs.borrow_mut();

                // Close and remove surfaces whose monitor disconnected (or fallback if real monitors exist).
                list.retain(|entry| {
                    let keep = match &entry.monitor {
                        Some(mon) => current_monitors.iter().any(|m| m == mon),
                        None => current_monitors.is_empty(),
                    };
                    if !keep {
                        entry.desktop.window().close();
                        entry.panel.window().close();
                    }
                    keep
                });

                let windows = latest_windows.borrow();
                let focused = windows.iter().find(|w| w.focused);
                let status = latest_status.borrow();
                let unread = notif_handle.unread_count();

                if current_monitors.is_empty() {
                    if list.is_empty() {
                        let desktop_handle =
                            desktop::build_desktop(&app, &tokens, &desktop_cfg, None);
                        let panel_handle = panel::build_panel(&app, &tokens, None);
                        panel_handle.set_focused_window(focused);
                        panel_handle.set_system_status(&status);
                        panel_handle.set_unread_notifications(unread);
                        desktop_handle.window().present();
                        panel_handle.window().present();
                        list.push(OutputSurfaces {
                            monitor: None,
                            desktop: desktop_handle,
                            panel: panel_handle,
                        });
                    }
                    return;
                }

                for mon in current_monitors {
                    if list.iter().any(|e| e.monitor.as_ref() == Some(&mon)) {
                        continue;
                    }
                    tracing::info!(
                        connector = mon.connector().as_deref().unwrap_or("unknown"),
                        "attaching desktop and panel surfaces to monitor"
                    );
                    let desktop_handle =
                        desktop::build_desktop(&app, &tokens, &desktop_cfg, Some(&mon));
                    let panel_handle = panel::build_panel(&app, &tokens, Some(&mon));
                    panel_handle.set_focused_window(focused);
                    panel_handle.set_system_status(&status);
                    panel_handle.set_unread_notifications(unread);
                    desktop_handle.window().present();
                    panel_handle.window().present();
                    list.push(OutputSurfaces {
                        monitor: Some(mon),
                        desktop: desktop_handle,
                        panel: panel_handle,
                    });
                }
            })
        };

        sync_outputs();
        let sync_hotplug = Rc::clone(&sync_outputs);
        monitors.connect_items_changed(move |_, _, _, _| {
            sync_hotplug();
        });

        dock_handle.window().present();

        // Register mutually-exclusive shell overlay actions.
        let toggle_launcher = gio::SimpleAction::new("toggle-launcher", None);
        {
            let launcher = launcher_handle.clone();
            let cc = control_centre.clone();
            let nc = notification_centre.clone();
            toggle_launcher.connect_activate(move |_, _| {
                cc.hide();
                nc.hide();
                launcher.toggle();
            });
        }
        app.add_action(&toggle_launcher);

        let toggle_cc = gio::SimpleAction::new("toggle-control-centre", None);
        {
            let launcher = launcher_handle.clone();
            let cc = control_centre.clone();
            let nc = notification_centre.clone();
            toggle_cc.connect_activate(move |_, _| {
                launcher.hide();
                nc.hide();
                cc.toggle();
            });
        }
        app.add_action(&toggle_cc);

        let toggle_notif = gio::SimpleAction::new("toggle-notifications", None);
        {
            let launcher = launcher_handle.clone();
            let cc = control_centre.clone();
            let nc = notification_centre.clone();
            toggle_notif.connect_activate(move |_, _| {
                launcher.hide();
                cc.hide();
                nc.toggle();
            });
        }
        app.add_action(&toggle_notif);

        let toggle_edit_mode = gio::SimpleAction::new("toggle-edit-mode", None);
        {
            let outputs_edit = Rc::clone(&outputs);
            toggle_edit_mode.connect_activate(move |_, _| {
                for out in outputs_edit.borrow().iter() {
                    out.desktop.toggle_edit_mode();
                }
            });
        }
        app.add_action(&toggle_edit_mode);

        tracing::info!(
            notif_bus = ?notification_daemon.bus_name,
            "mavericks-shell Phase 2B runtime initialized"
        );

        glib::timeout_add_local(Duration::from_millis(50), move || {
            if let Some(windows) = tracker.try_latest_snapshot() {
                let focused = windows.iter().find(|w| w.focused);
                for out in outputs.borrow().iter() {
                    out.panel.set_focused_window(focused);
                }
                dock_handle.update_toplevels(&windows);
                *latest_windows.borrow_mut() = windows;
            }

            if let Some(status) = status_service.try_latest_snapshot() {
                control_centre.apply_status(&status);
                notification_centre.set_do_not_disturb(status.do_not_disturb);
                for out in outputs.borrow().iter() {
                    out.panel.set_system_status(&status);
                }
                *latest_status.borrow_mut() = status;
            }

            for event in notification_daemon.drain_events() {
                match event {
                    NotificationEvent::Added(rec) => notification_centre.push_notification(rec),
                    NotificationEvent::Closed(id) => notification_centre.close_notification(id),
                }
            }

            glib::ControlFlow::Continue
        });
    });

    app.run()
}
