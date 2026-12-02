use gtk4::glib;
use gtk4::prelude::*;

use crate::DesktopWidget;

/// Desktop clock widget displaying current local time and date.
pub struct ClockWidget {
    container: gtk4::Box,
}

impl ClockWidget {
    pub fn new() -> Self {
        let container = gtk4::Box::new(gtk4::Orientation::Vertical, 4);

        let title = gtk4::Label::new(Some("CLOCK"));
        title.set_halign(gtk4::Align::Start);
        title.add_css_class("widget-title");

        let (time_str, date_str) = current_clock_parts();
        let time_label = gtk4::Label::new(Some(&time_str));
        time_label.set_halign(gtk4::Align::Start);
        time_label.add_css_class("widget-clock-time");

        let date_label = gtk4::Label::new(Some(&date_str));
        date_label.set_halign(gtk4::Align::Start);
        date_label.add_css_class("widget-clock-date");

        container.append(&title);
        container.append(&time_label);
        container.append(&date_label);

        let time_weak = time_label.downgrade();
        let date_weak = date_label.downgrade();
        glib::timeout_add_seconds_local(1, move || {
            let (Some(tl), Some(dl)) = (time_weak.upgrade(), date_weak.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            let (t, d) = current_clock_parts();
            tl.set_text(&t);
            dl.set_text(&d);
            glib::ControlFlow::Continue
        });

        Self { container }
    }
}

impl Default for ClockWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopWidget for ClockWidget {
    fn id(&self) -> &'static str {
        "clock"
    }

    fn title(&self) -> &'static str {
        "Clock"
    }

    fn widget(&self) -> gtk4::Widget {
        self.container.clone().upcast()
    }
}

fn current_clock_parts() -> (String, String) {
    match glib::DateTime::now_local() {
        Ok(dt) => {
            let time = dt
                .format("%H:%M")
                .map(|s| s.to_string())
                .unwrap_or_else(|_| "--:--".to_string());
            let date = dt
                .format("%A, %B %e")
                .map(|s| s.to_string())
                .unwrap_or_else(|_| String::new());
            (time, date)
        }
        Err(_) => ("--:--".to_string(), String::new()),
    }
}
