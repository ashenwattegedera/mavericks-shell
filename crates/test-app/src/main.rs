use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;

fn main() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id("dev.mavericks.TestApp")
        .build();

    app.connect_activate(|app| {
        open_test_window(app, 1);
    });

    app.run()
}

fn open_test_window(app: &adw::Application, index: u32) {
    let header = adw::HeaderBar::new();

    let status_label = gtk4::Label::new(Some("Window Focus: active"));
    status_label.add_css_class("title-3");

    let subtitle = gtk4::Label::new(Some(
        "Use this floating window in nested labwc to test panel exclusive zone, \
         dock overlap, window focus, and restarting mavericks-shell independently.",
    ));
    subtitle.set_wrap(true);
    subtitle.set_justify(gtk4::Justification::Center);
    subtitle.add_css_class("dim-label");

    let spawn_btn = gtk4::Button::with_label("Open Another Window");
    spawn_btn.add_css_class("suggested-action");
    spawn_btn.add_css_class("pill");

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
    content.set_margin_top(24);
    content.set_margin_bottom(24);
    content.set_margin_start(24);
    content.set_margin_end(24);
    content.set_valign(gtk4::Align::Center);
    content.append(&status_label);
    content.append(&subtitle);
    content.append(&spawn_btn);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(format!("Mavericks Test Window #{index}"))
        .default_width(480)
        .default_height(320)
        .content(&toolbar)
        .build();

    let status_weak = status_label.downgrade();
    window.connect_is_active_notify(move |win| {
        if let Some(lbl) = status_weak.upgrade() {
            if win.is_active() {
                lbl.set_text("Window Focus: active");
            } else {
                lbl.set_text("Window Focus: inactive");
            }
        }
    });

    let app_weak = app.downgrade();
    spawn_btn.connect_clicked(move |_| {
        if let Some(app) = app_weak.upgrade() {
            open_test_window(&app, index + 1);
        }
    });

    window.present();
}
