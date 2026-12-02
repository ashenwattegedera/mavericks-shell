//! Keyboard-first Spotlight-style application launcher (`Layer::Overlay`).

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;
use mavericks_design::DesignTokens;

const MAX_RESULTS: usize = 10;

/// Cloneable controller handle for showing, hiding, and toggling the launcher overlay.
#[derive(Clone)]
pub struct LauncherHandle {
    window: gtk4::ApplicationWindow,
    search_entry: gtk4::SearchEntry,
    reload_apps: Rc<dyn Fn()>,
}

impl LauncherHandle {
    pub fn show(&self) {
        (self.reload_apps)();
        self.search_entry.set_text("");
        self.window.present();
        self.search_entry.grab_focus();
    }

    pub fn hide(&self) {
        self.window.set_visible(false);
    }

    pub fn toggle(&self) {
        if self.window.is_visible() {
            self.hide();
        } else {
            self.show();
        }
    }
}

#[derive(Clone)]
struct AppEntry {
    name: String,
    description: String,
    id: String,
    info: gio::AppInfo,
}

/// Scores how well an application matches `query`. Smaller score = higher priority.
pub fn score_app_match(query: &str, name: &str, description: &str, id: &str) -> Option<u32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let name_l = name.to_ascii_lowercase();
    if name_l.starts_with(&q) {
        return Some(0);
    }
    if name_l.contains(&q) {
        return Some(1);
    }
    let id_l = id.to_ascii_lowercase();
    if id_l.contains(&q) {
        return Some(2);
    }
    let desc_l = description.to_ascii_lowercase();
    if desc_l.contains(&q) {
        return Some(3);
    }
    None
}

/// Builds the Mavericks Spotlight application launcher on `Layer::Overlay`.
pub fn build_launcher(app: &adw::Application, tokens: &DesignTokens) -> LauncherHandle {
    let window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Mavericks Launcher")
        .default_width(560)
        .decorated(false)
        .visible(false)
        .build();

    window.add_css_class("mavericks-layer-window");

    // Layer-shell initialization MUST happen before presenting the window.
    window.init_layer_shell();
    window.set_layer(Layer::Overlay);
    window.set_namespace(Some("mavericks-launcher"));
    window.set_anchor(Edge::Top, true);
    window.set_anchor(Edge::Bottom, false);
    window.set_anchor(Edge::Left, false);
    window.set_anchor(Edge::Right, false);
    window.set_margin(Edge::Top, 120);
    window.set_keyboard_mode(KeyboardMode::Exclusive);

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, tokens.spacing.medium as i32);
    card.add_css_class("mavericks-launcher");
    card.set_size_request(560, -1);

    let search_entry = gtk4::SearchEntry::new();
    search_entry.set_placeholder_text(Some("Search applications…"));
    search_entry.add_css_class("launcher-entry");

    let list_box = gtk4::ListBox::new();
    list_box.add_css_class("launcher-list");
    list_box.set_selection_mode(gtk4::SelectionMode::Single);
    list_box.set_activate_on_single_click(true);

    let scroller = gtk4::ScrolledWindow::builder()
        .child(&list_box)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(420)
        .build();

    card.append(&search_entry);
    card.append(&scroller);
    window.set_child(Some(&card));

    let all_apps: Rc<RefCell<Vec<AppEntry>>> = Rc::new(RefCell::new(discover_apps()));
    let visible_apps: Rc<RefCell<Vec<AppEntry>>> = Rc::new(RefCell::new(Vec::new()));

    let populate_list = {
        let all_apps = Rc::clone(&all_apps);
        let visible_apps = Rc::clone(&visible_apps);
        let list_weak = list_box.downgrade();

        Rc::new(move |query: &str| {
            let Some(list) = list_weak.upgrade() else {
                return;
            };
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }

            let mut matched: Vec<(u32, AppEntry)> = all_apps
                .borrow()
                .iter()
                .filter_map(|entry| {
                    score_app_match(query, &entry.name, &entry.description, &entry.id)
                        .map(|score| (score, entry.clone()))
                })
                .collect();

            matched.sort_by(|(sa, a), (sb, b)| sa.cmp(sb).then_with(|| a.name.cmp(&b.name)));
            matched.truncate(MAX_RESULTS);

            let mut vis = visible_apps.borrow_mut();
            vis.clear();
            for (_, entry) in matched {
                let row = build_app_row(&entry);
                list.append(&row);
                vis.push(entry);
            }

            if let Some(first_row) = list.row_at_index(0) {
                list.select_row(Some(&first_row));
            }
        })
    };

    populate_list("");

    let populate_on_search = Rc::clone(&populate_list);
    search_entry.connect_search_changed(move |entry| {
        populate_on_search(&entry.text());
    });

    let launch_index = {
        let visible_apps = Rc::clone(&visible_apps);
        let win_weak = window.downgrade();
        Rc::new(move |idx: usize| {
            if let Some(entry) = visible_apps.borrow().get(idx) {
                if let Err(err) = entry.info.launch(&[], gio::AppLaunchContext::NONE) {
                    tracing::warn!(app = %entry.name, %err, "failed to launch application");
                } else {
                    tracing::info!(app = %entry.name, id = %entry.id, "launched application from launcher");
                }
            }
            if let Some(win) = win_weak.upgrade() {
                win.set_visible(false);
            }
        })
    };

    let launch_row = Rc::clone(&launch_index);
    list_box.connect_row_activated(move |_, row| {
        if let Ok(idx) = usize::try_from(row.index()) {
            launch_row(idx);
        }
    });

    let key_ctrl = gtk4::EventControllerKey::new();
    key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);

    let list_weak = list_box.downgrade();
    let win_weak = window.downgrade();
    let launch_enter = Rc::clone(&launch_index);
    key_ctrl.connect_key_pressed(move |_, key, _, _| match key {
        gdk::Key::Escape => {
            if let Some(win) = win_weak.upgrade() {
                win.set_visible(false);
            }
            glib::Propagation::Stop
        }
        gdk::Key::Down => {
            if let Some(list) = list_weak.upgrade() {
                let next_idx = list.selected_row().map_or(0, |r| r.index() + 1);
                if let Some(row) = list.row_at_index(next_idx) {
                    list.select_row(Some(&row));
                }
            }
            glib::Propagation::Stop
        }
        gdk::Key::Up => {
            if let Some(list) = list_weak.upgrade() {
                let prev_idx = list.selected_row().map_or(0, |r| (r.index() - 1).max(0));
                if let Some(row) = list.row_at_index(prev_idx) {
                    list.select_row(Some(&row));
                }
            }
            glib::Propagation::Stop
        }
        gdk::Key::Return | gdk::Key::KP_Enter => {
            if let Some(list) = list_weak.upgrade() {
                let idx = list
                    .selected_row()
                    .and_then(|r| usize::try_from(r.index()).ok())
                    .unwrap_or(0);
                launch_enter(idx);
            }
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    window.add_controller(key_ctrl);

    let reload_apps = Rc::new(move || {
        *all_apps.borrow_mut() = discover_apps();
        populate_list("");
    });

    LauncherHandle {
        window,
        search_entry,
        reload_apps,
    }
}

fn discover_apps() -> Vec<AppEntry> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();

    for info in gio::AppInfo::all() {
        if !info.should_show() {
            continue;
        }
        let name = info.display_name().to_string();
        let id = info
            .id()
            .map(|s| s.to_string())
            .unwrap_or_else(|| name.clone());
        let dedup_key = id.to_ascii_lowercase();
        if !seen.insert(dedup_key) {
            continue;
        }
        let description = info
            .description()
            .map(|s| s.to_string())
            .unwrap_or_default();

        apps.push(AppEntry {
            name,
            description,
            id,
            info,
        });
    }

    apps.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    apps
}

fn build_app_row(entry: &AppEntry) -> gtk4::ListBoxRow {
    let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    hbox.set_margin_top(2);
    hbox.set_margin_bottom(2);

    let image = match entry.info.icon() {
        Some(gicon) => gtk4::Image::from_gicon(&gicon),
        None => gtk4::Image::from_icon_name("application-x-executable"),
    };
    image.set_pixel_size(32);

    let text_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let title = gtk4::Label::new(Some(&entry.name));
    title.set_halign(gtk4::Align::Start);
    title.add_css_class("heading");
    text_box.append(&title);

    if !entry.description.is_empty() {
        let subtitle = gtk4::Label::new(Some(&entry.description));
        subtitle.set_halign(gtk4::Align::Start);
        subtitle.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        subtitle.add_css_class("dim-label");
        text_box.append(&subtitle);
    }

    hbox.append(&image);
    hbox.append(&text_box);

    let row = gtk4::ListBoxRow::new();
    row.add_css_class("launcher-row");
    row.set_child(Some(&hbox));
    row
}

#[cfg(test)]
mod tests {
    use super::score_app_match;

    #[test]
    fn scores_prefix_above_substring_and_description() {
        assert_eq!(
            score_app_match("fi", "Files", "Manage files", "org.gnome.Nautilus"),
            Some(0)
        );
        assert_eq!(
            score_app_match("ile", "Files", "Manage files", "org.gnome.Nautilus"),
            Some(1)
        );
        assert_eq!(
            score_app_match("nautilus", "Files", "Manage files", "org.gnome.Nautilus"),
            Some(2)
        );
        assert_eq!(
            score_app_match("manage", "Files", "Manage files", "org.gnome.Nautilus"),
            Some(3)
        );
        assert_eq!(
            score_app_match("xyz", "Files", "Manage files", "org.gnome.Nautilus"),
            None
        );
    }
}
