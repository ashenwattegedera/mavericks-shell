use gtk4::glib;
use gtk4::prelude::*;

use crate::DesktopWidget;

/// Desktop calendar widget showing the current month view.
pub struct CalendarWidget {
    container: gtk4::Box,
}

impl CalendarWidget {
    pub fn new() -> Self {
        let container = gtk4::Box::new(gtk4::Orientation::Vertical, 6);

        let month_title = glib::DateTime::now_local()
            .ok()
            .and_then(|dt| dt.format("%B %Y").ok())
            .map(|s| s.to_string().to_ascii_uppercase())
            .unwrap_or_else(|| "CALENDAR".to_string());

        let title = gtk4::Label::new(Some(&month_title));
        title.set_halign(gtk4::Align::Start);
        title.add_css_class("widget-title");

        let calendar = gtk4::Calendar::new();
        calendar.set_show_heading(false);
        calendar.set_show_day_names(true);

        container.append(&title);
        container.append(&calendar);

        Self { container }
    }
}

impl Default for CalendarWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopWidget for CalendarWidget {
    fn id(&self) -> &'static str {
        "calendar"
    }

    fn title(&self) -> &'static str {
        "Calendar"
    }

    fn widget(&self) -> gtk4::Widget {
        self.container.clone().upcast()
    }
}
