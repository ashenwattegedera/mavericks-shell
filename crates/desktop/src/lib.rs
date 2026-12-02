//! Mavericks `Layer::Background` desktop wallpaper surface, widget system, and Edit Mode.

pub mod widgets;

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;
use mavericks_config::DesktopConfig;
use mavericks_design::DesignTokens;

use crate::widgets::{CalendarWidget, ClockWidget, SystemMonitorWidget};

/// Trait implemented by built-in desktop widgets hosted on the desktop layer.
pub trait DesktopWidget {
    fn id(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn widget(&self) -> gtk4::Widget;
}

struct WidgetSlot {
    id: &'static str,
    card: gtk4::Box,
    edit_bar: gtk4::Box,
    enabled: Cell<bool>,
}

/// Controller handle for the desktop background layer and widget Edit Mode.
#[derive(Clone)]
pub struct DesktopHandle {
    window: gtk4::ApplicationWindow,
    edit_mode: Rc<Cell<bool>>,
    apply_edit_state: Rc<dyn Fn(bool)>,
}

impl DesktopHandle {
    pub fn window(&self) -> &gtk4::ApplicationWindow {
        &self.window
    }

    pub fn set_edit_mode(&self, enabled: bool) {
        self.edit_mode.set(enabled);
        (self.apply_edit_state)(enabled);
    }

    pub fn toggle_edit_mode(&self) {
        let next = !self.edit_mode.get();
        self.set_edit_mode(next);
    }
}

/// Builds the full-output Mavericks desktop background surface on `Layer::Background`.
///
/// Uses `exclusive_zone = -1` so the wallpaper spans behind both the top panel
/// and floating dock without reserving layout space, and `KeyboardMode::None`
/// so normal windows never lose keyboard focus to the desktop backdrop.
pub fn build_desktop(
    app: &adw::Application,
    tokens: &DesignTokens,
    config: &DesktopConfig,
    monitor: Option<&gdk::Monitor>,
) -> DesktopHandle {
    let window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Mavericks Desktop")
        .decorated(false)
        .build();

    window.add_css_class("mavericks-layer-window");

    // Layer-shell initialization MUST happen before presenting the window.
    window.init_layer_shell();
    if let Some(mon) = monitor {
        window.set_monitor(Some(mon));
    }
    window.set_layer(Layer::Background);
    window.set_namespace(Some("mavericks-desktop"));
    window.set_anchor(Edge::Top, true);
    window.set_anchor(Edge::Bottom, true);
    window.set_anchor(Edge::Left, true);
    window.set_anchor(Edge::Right, true);
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(KeyboardMode::None);

    let overlay = gtk4::Overlay::new();
    let backdrop = build_wallpaper_backdrop(config.wallpaper_path.as_deref());
    overlay.set_child(Some(&backdrop));

    let widget_column = gtk4::Box::new(gtk4::Orientation::Vertical, tokens.spacing.large as i32);
    widget_column.set_halign(gtk4::Align::End);
    widget_column.set_valign(gtk4::Align::Start);
    widget_column.set_margin_top(tokens.panel.height + 24);
    widget_column.set_margin_end(24);
    widget_column.set_margin_bottom(tokens.dock.height + 28);
    widget_column.set_size_request(280, -1);

    let built_widgets: Vec<Box<dyn DesktopWidget>> = vec![
        Box::new(ClockWidget::new()),
        Box::new(CalendarWidget::new()),
        Box::new(SystemMonitorWidget::new()),
    ];

    let slots: Rc<RefCell<Vec<WidgetSlot>>> = Rc::new(RefCell::new(Vec::new()));
    let edit_mode = Rc::new(Cell::new(false));

    let edit_banner = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    edit_banner.add_css_class("widget-edit-banner");
    edit_banner.set_halign(gtk4::Align::Center);
    edit_banner.set_valign(gtk4::Align::Start);
    edit_banner.set_margin_top(tokens.panel.height + 16);
    edit_banner.set_visible(false);

    let banner_label = gtk4::Label::new(Some("Desktop Edit Mode"));
    banner_label.add_css_class("heading");
    edit_banner.append(&banner_label);

    let sync_slots = {
        let slots = Rc::clone(&slots);
        let col_weak = widget_column.downgrade();
        let edit_mode = Rc::clone(&edit_mode);
        let widgets_enabled = config.widgets_enabled;

        Rc::new(move || {
            let Some(col) = col_weak.upgrade() else {
                return;
            };
            let is_edit = edit_mode.get();
            for slot in slots.borrow().iter() {
                let visible = (widgets_enabled || is_edit) && (is_edit || slot.enabled.get());
                slot.card.set_visible(visible);
                slot.edit_bar.set_visible(is_edit);
                if is_edit {
                    slot.card.add_css_class("widget-edit-active");
                } else {
                    slot.card.remove_css_class("widget-edit-active");
                }
                if slot.card.parent().is_none() {
                    col.append(&slot.card);
                }
            }
        })
    };

    for widget_impl in built_widgets {
        let id = widget_impl.id();
        let enabled_cfg = config
            .widgets
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.enabled)
            .unwrap_or(true);

        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        card.add_css_class("mavericks-widget-card");

        let edit_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        edit_bar.set_visible(false);

        let toggle = gtk4::CheckButton::with_label(widget_impl.title());
        toggle.set_active(enabled_cfg);
        toggle.set_hexpand(true);

        let up_btn = gtk4::Button::from_icon_name("go-up-symbolic");
        up_btn.add_css_class("flat");
        up_btn.set_tooltip_text(Some("Move widget up"));

        let down_btn = gtk4::Button::from_icon_name("go-down-symbolic");
        down_btn.add_css_class("flat");
        down_btn.set_tooltip_text(Some("Move widget down"));

        edit_bar.append(&toggle);
        edit_bar.append(&up_btn);
        edit_bar.append(&down_btn);

        card.append(&edit_bar);
        card.append(&widget_impl.widget());
        widget_column.append(&card);

        let slot = WidgetSlot {
            id,
            card: card.clone(),
            edit_bar,
            enabled: Cell::new(enabled_cfg),
        };
        slots.borrow_mut().push(slot);

        let slots_toggle = Rc::clone(&slots);
        let sync_toggle = Rc::clone(&sync_slots);
        toggle.connect_toggled(move |btn| {
            if let Some(s) = slots_toggle.borrow().iter().find(|s| s.id == id) {
                s.enabled.set(btn.is_active());
            }
            sync_toggle();
        });

        let col_up = widget_column.downgrade();
        let card_up = card.downgrade();
        up_btn.connect_clicked(move |_| {
            if let (Some(col), Some(c)) = (col_up.upgrade(), card_up.upgrade())
                && let Some(prev) = c.prev_sibling()
            {
                col.reorder_child_after(&c, prev.prev_sibling().as_ref());
            }
        });

        let col_down = widget_column.downgrade();
        let card_down = card.downgrade();
        down_btn.connect_clicked(move |_| {
            if let (Some(col), Some(c)) = (col_down.upgrade(), card_down.upgrade())
                && let Some(next) = c.next_sibling()
            {
                col.reorder_child_after(&c, Some(&next));
            }
        });
    }

    let done_btn = gtk4::Button::with_label("Done");
    done_btn.add_css_class("suggested-action");
    done_btn.add_css_class("pill");
    edit_banner.append(&done_btn);

    let banner_weak = edit_banner.downgrade();
    let sync_apply = Rc::clone(&sync_slots);
    let apply_edit_state: Rc<dyn Fn(bool)> = Rc::new(move |enabled: bool| {
        if let Some(banner) = banner_weak.upgrade() {
            banner.set_visible(enabled);
        }
        sync_apply();
    });

    let edit_mode_done = Rc::clone(&edit_mode);
    let apply_done = Rc::clone(&apply_edit_state);
    done_btn.connect_clicked(move |_| {
        edit_mode_done.set(false);
        apply_done(false);
    });

    sync_slots();
    overlay.add_overlay(&widget_column);
    overlay.add_overlay(&edit_banner);
    window.set_child(Some(&overlay));

    DesktopHandle {
        window,
        edit_mode,
        apply_edit_state,
    }
}

fn build_wallpaper_backdrop(wallpaper_path: Option<&str>) -> gtk4::Box {
    let container = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    container.add_css_class("mavericks-desktop-bg");
    container.set_hexpand(true);
    container.set_vexpand(true);

    if let Some(raw_path) = wallpaper_path {
        let path = Path::new(raw_path);
        if path.is_file() {
            let picture = gtk4::Picture::for_filename(path);
            picture.set_content_fit(gtk4::ContentFit::Cover);
            picture.set_can_shrink(true);
            picture.set_hexpand(true);
            picture.set_vexpand(true);
            container.append(&picture);
        } else {
            tracing::warn!(
                wallpaper = raw_path,
                "configured wallpaper_path not found; using gradient fallback"
            );
        }
    }

    container
}
