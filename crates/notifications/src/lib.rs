//! Mavericks Notification Centre drawer and auto-dismissing toast overlay (`Layer::Overlay`).

pub mod daemon;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;
use mavericks_design::DesignTokens;
use mavericks_ipc::system::{NotificationRecord, NotificationUrgency};

pub use daemon::{NotificationDaemon, NotificationEvent};

const TOAST_TTL_SECS: u32 = 5;
type UnreadCallback = Rc<dyn Fn(usize)>;

/// Controller handle for managing notification toasts and the Notification Centre drawer.
#[derive(Clone)]
pub struct NotificationCentreHandle {
    drawer_window: gtk4::ApplicationWindow,
    toast_window: gtk4::ApplicationWindow,
    toast_box: gtk4::Box,
    history_box: gtk4::Box,
    empty_label: gtk4::Label,
    records: Rc<RefCell<Vec<NotificationRecord>>>,
    do_not_disturb: Rc<Cell<bool>>,
    local_test_seq: Rc<Cell<u32>>,
    unread_changed: Rc<RefCell<Option<UnreadCallback>>>,
}

impl NotificationCentreHandle {
    pub fn show(&self) {
        self.drawer_window.present();
    }

    pub fn hide(&self) {
        self.drawer_window.set_visible(false);
    }

    pub fn is_visible(&self) -> bool {
        self.drawer_window.is_visible()
    }

    pub fn toggle(&self) {
        if self.is_visible() {
            self.hide();
        } else {
            self.show();
        }
    }

    pub fn set_do_not_disturb(&self, enabled: bool) {
        self.do_not_disturb.set(enabled);
    }

    pub fn unread_count(&self) -> usize {
        self.records.borrow().len()
    }

    pub fn on_unread_changed(&self, cb: impl Fn(usize) + 'static) {
        *self.unread_changed.borrow_mut() = Some(Rc::new(cb));
    }

    pub fn push_notification(&self, record: NotificationRecord) {
        {
            let mut list = self.records.borrow_mut();
            list.retain(|r| r.id != record.id);
            list.insert(0, record.clone());
        }
        self.rebuild_history();

        let show_toast =
            !self.do_not_disturb.get() || record.urgency == NotificationUrgency::Critical;
        if show_toast {
            self.show_toast(&record);
        }
    }

    pub fn close_notification(&self, id: u32) {
        self.records.borrow_mut().retain(|r| r.id != id);
        self.rebuild_history();
    }

    pub fn clear_all(&self) {
        self.records.borrow_mut().clear();
        self.rebuild_history();
    }

    fn show_toast(&self, record: &NotificationRecord) {
        let card = build_notification_card(record, false, None);
        card.add_css_class("mavericks-notification-toast");
        self.toast_box.append(&card);
        self.toast_window.present();

        let toast_box_w = self.toast_box.downgrade();
        let toast_win_w = self.toast_window.downgrade();
        let card_w = card.downgrade();
        glib::timeout_add_seconds_local_once(TOAST_TTL_SECS, move || {
            if let (Some(box_w), Some(c)) = (toast_box_w.upgrade(), card_w.upgrade())
                && c.parent().is_some()
            {
                box_w.remove(&c);
            }
            if let (Some(box_w), Some(win_w)) = (toast_box_w.upgrade(), toast_win_w.upgrade())
                && box_w.first_child().is_none()
            {
                win_w.set_visible(false);
            }
        });
    }

    fn rebuild_history(&self) {
        while let Some(child) = self.history_box.first_child() {
            self.history_box.remove(&child);
        }

        let records = self.records.borrow().clone();
        self.empty_label.set_visible(records.is_empty());

        for rec in &records {
            let id = rec.id;
            let handle = self.clone();
            let card = build_notification_card(
                rec,
                true,
                Some(Box::new(move || {
                    handle.close_notification(id);
                })),
            );
            self.history_box.append(&card);
        }

        if let Some(cb) = self.unread_changed.borrow().as_ref() {
            cb(records.len());
        }
    }
}

/// Builds the Notification Centre drawer and toast overlay surfaces (`Layer::Overlay`).
pub fn build_notification_centre(
    app: &adw::Application,
    tokens: &DesignTokens,
) -> NotificationCentreHandle {
    let drawer_window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Mavericks Notifications")
        .default_width(360)
        .decorated(false)
        .visible(false)
        .build();

    drawer_window.add_css_class("mavericks-layer-window");
    drawer_window.init_layer_shell();
    drawer_window.set_layer(Layer::Overlay);
    drawer_window.set_namespace(Some("mavericks-notification-centre"));
    drawer_window.set_anchor(Edge::Top, true);
    drawer_window.set_anchor(Edge::Right, true);
    drawer_window.set_anchor(Edge::Left, false);
    drawer_window.set_anchor(Edge::Bottom, false);
    drawer_window.set_margin(Edge::Top, tokens.panel.height + 8);
    drawer_window.set_margin(Edge::Right, 12);
    drawer_window.set_keyboard_mode(KeyboardMode::OnDemand);

    let toast_window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Mavericks Notification Toasts")
        .default_width(360)
        .decorated(false)
        .visible(false)
        .build();

    toast_window.add_css_class("mavericks-layer-window");
    toast_window.init_layer_shell();
    toast_window.set_layer(Layer::Overlay);
    toast_window.set_namespace(Some("mavericks-notification-toasts"));
    toast_window.set_anchor(Edge::Top, true);
    toast_window.set_anchor(Edge::Right, true);
    toast_window.set_anchor(Edge::Left, false);
    toast_window.set_anchor(Edge::Bottom, false);
    toast_window.set_margin(Edge::Top, tokens.panel.height + 8);
    toast_window.set_margin(Edge::Right, 12);
    toast_window.set_keyboard_mode(KeyboardMode::None);

    let toast_box = gtk4::Box::new(gtk4::Orientation::Vertical, tokens.spacing.medium as i32);
    toast_box.set_size_request(360, -1);
    toast_window.set_child(Some(&toast_box));

    let drawer_root = gtk4::Box::new(gtk4::Orientation::Vertical, tokens.spacing.medium as i32);
    drawer_root.add_css_class("mavericks-notification-centre");
    drawer_root.set_size_request(360, -1);

    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let title = gtk4::Label::new(Some("Notifications"));
    title.set_halign(gtk4::Align::Start);
    title.set_hexpand(true);
    title.add_css_class("title-4");

    let test_btn = gtk4::Button::with_label("Send Test");
    test_btn.add_css_class("flat");

    let clear_btn = gtk4::Button::with_label("Clear All");
    clear_btn.add_css_class("flat");

    header.append(&title);
    header.append(&test_btn);
    header.append(&clear_btn);
    drawer_root.append(&header);

    let empty_label = gtk4::Label::new(Some("No notifications"));
    empty_label.add_css_class("dim-label");
    empty_label.set_margin_top(16);
    empty_label.set_margin_bottom(16);

    let history_box = gtk4::Box::new(gtk4::Orientation::Vertical, tokens.spacing.medium as i32);
    let scroller_content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    scroller_content.append(&empty_label);
    scroller_content.append(&history_box);

    let scroller = gtk4::ScrolledWindow::builder()
        .child(&scroller_content)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(420)
        .build();

    drawer_root.append(&scroller);
    drawer_window.set_child(Some(&drawer_root));

    let key_ctrl = gtk4::EventControllerKey::new();
    let win_esc = drawer_window.downgrade();
    key_ctrl.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            if let Some(w) = win_esc.upgrade() {
                w.set_visible(false);
            }
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    drawer_window.add_controller(key_ctrl);

    let handle = NotificationCentreHandle {
        drawer_window,
        toast_window,
        toast_box,
        history_box,
        empty_label,
        records: Rc::new(RefCell::new(Vec::new())),
        do_not_disturb: Rc::new(Cell::new(false)),
        local_test_seq: Rc::new(Cell::new(9000)),
        unread_changed: Rc::new(RefCell::new(None)),
    };

    let clear_handle = handle.clone();
    clear_btn.connect_clicked(move |_| {
        clear_handle.clear_all();
    });

    let test_handle = handle.clone();
    test_btn.connect_clicked(move |_| {
        let next = test_handle.local_test_seq.get().saturating_add(1);
        test_handle.local_test_seq.set(next);
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        test_handle.push_notification(NotificationRecord {
            id: next,
            app_name: "Mavericks Shell".to_string(),
            app_icon: "preferences-system-notifications-symbolic".to_string(),
            summary: format!("Test Notification #{next}"),
            body: "Delivered through Mavericks Notification Centre.".to_string(),
            urgency: NotificationUrgency::Normal,
            timestamp_unix_secs: now_secs,
        });
    });

    handle
}

fn build_notification_card(
    record: &NotificationRecord,
    in_history: bool,
    on_dismiss: Option<Box<dyn Fn()>>,
) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    if in_history {
        card.add_css_class("notification-card");
    }
    if record.urgency == NotificationUrgency::Critical {
        card.add_css_class("notification-critical");
    }

    let icon = gtk4::Image::from_icon_name(&record.app_icon);
    icon.set_pixel_size(24);
    icon.set_valign(gtk4::Align::Start);

    let text_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text_box.set_hexpand(true);

    let app_lbl = gtk4::Label::new(Some(&record.app_name));
    app_lbl.set_halign(gtk4::Align::Start);
    app_lbl.add_css_class("widget-title");

    let summary_lbl = gtk4::Label::new(Some(&record.summary));
    summary_lbl.set_halign(gtk4::Align::Start);
    summary_lbl.set_wrap(true);
    summary_lbl.add_css_class("heading");

    text_box.append(&app_lbl);
    text_box.append(&summary_lbl);

    if !record.body.is_empty() {
        let body_lbl = gtk4::Label::new(Some(&record.body));
        body_lbl.set_halign(gtk4::Align::Start);
        body_lbl.set_wrap(true);
        body_lbl.add_css_class("dim-label");
        text_box.append(&body_lbl);
    }

    card.append(&icon);
    card.append(&text_box);

    if let Some(dismiss_cb) = on_dismiss {
        let dismiss_btn = gtk4::Button::from_icon_name("window-close-symbolic");
        dismiss_btn.add_css_class("flat");
        dismiss_btn.set_valign(gtk4::Align::Start);
        dismiss_btn.set_tooltip_text(Some("Dismiss"));
        dismiss_btn.connect_clicked(move |_| dismiss_cb());
        card.append(&dismiss_btn);
    }

    card
}
