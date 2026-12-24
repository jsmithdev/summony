use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use glib::subclass::prelude::*;
use gtk4::prelude::*;
use modron::{Item, ItemAction};

use super::later;

const FALLBACK_ICON: &str = "application-x-symbolic";

mod row {
    use glib::prelude::*;
    use glib::subclass::prelude::*;
    use glib_macros::Properties;
    use std::cell::RefCell;

    use super::ItemAction;

    #[derive(Properties, Default)]
    #[properties(wrapper_type = super::ResultRow)]
    pub struct RowImpl {
        #[property(get, construct_only)]
        title: RefCell<String>,
        #[property(get, construct_only)]
        subtitle: RefCell<Option<String>>,
        #[property(get, construct_only)]
        icon: RefCell<Option<String>>,
        /// Secondary actions for the right-click menu. Not a glib
        /// property: `ItemAction` is not GValue-compatible.
        pub(super) extra_actions: RefCell<Vec<ItemAction>>,
    }

    #[glib::derived_properties]
    impl ObjectImpl for RowImpl {}

    #[glib::object_subclass]
    impl ObjectSubclass for RowImpl {
        const NAME: &'static str = "SummonyResultRow";
        type Type = super::ResultRow;
    }
}

glib::wrapper! {
    pub struct ResultRow(ObjectSubclass<row::RowImpl>);
}

impl ResultRow {
    pub(super) fn new(item: &Item) -> Self {
        let row = glib::Object::builder::<Self>()
            .property("title", item.title.clone())
            .property("subtitle", item.subtitle.clone())
            .property("icon", item.icon.clone())
            .build();
        row.imp()
            .extra_actions
            .borrow_mut()
            .clone_from(&item.extra_actions);
        row
    }

    /// The item's secondary actions (right-click menu); empty for most
    /// items.
    pub(super) fn extra_actions(&self) -> Vec<ItemAction> {
        self.imp().extra_actions.borrow().clone()
    }
}

#[derive(Debug)]
enum IconSource {
    Themed(String),
    Path(PathBuf),
    Fallback,
}

fn resolve_icon(icon: Option<&str>) -> IconSource {
    let icon = icon
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match icon {
        Some(name) if name.contains('/') || name.starts_with('.') => {
            IconSource::Path(PathBuf::from(name))
        }
        Some(name) => IconSource::Themed(name.to_string()),
        None => IconSource::Fallback,
    }
}

fn apply_icon(image: &gtk4::Image, icon: Option<&str>) {
    match resolve_icon(icon) {
        IconSource::Themed(name) => image.set_from_gicon(&gtk4::gio::ThemedIcon::new(&name)),
        IconSource::Path(path) => image.set_from_file(Some(path)),
        IconSource::Fallback => image.set_from_gicon(&gtk4::gio::ThemedIcon::new(FALLBACK_ICON)),
    }
}

pub(super) fn build_factory() -> gtk4::SignalListItemFactory {
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(move |_factory, obj| {
        let Some(item) = obj.downcast_ref::<gtk4::ListItem>() else {
            return;
        };
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(12)
            .build();
        row.add_css_class("result-row");
        let icon = gtk4::Image::builder().build();
        icon.add_css_class("result-icon");
        icon.set_pixel_size(24);
        let text = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .build();
        text.set_hexpand(true);
        let title = gtk4::Label::builder().build();
        title.add_css_class("result-title");
        title.set_xalign(0.0);
        title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let subtitle = gtk4::Label::builder().build();
        subtitle.add_css_class("result-subtitle");
        subtitle.add_css_class("dim-label");
        subtitle.set_xalign(0.0);
        subtitle.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        text.append(&title);
        text.append(&subtitle);
        row.append(&icon);
        row.append(&text);
        item.set_child(Some(&row));
        // Right-click: the item's secondary actions (e.g. an app's
        // "New Window"), in a popover anchored to the row.
        let item_weak = item.downgrade();
        let row_weak = row.downgrade();
        let click = gtk4::GestureClick::new();
        click.set_button(3);
        click.set_propagation_phase(gtk4::PropagationPhase::Capture);
        click.connect_released(move |_gesture, _n_press, _x, _y| {
            let Some(list_item) = item_weak.upgrade() else {
                return;
            };
            let Some(row) = list_item.item().and_downcast::<ResultRow>() else {
                return;
            };
            let actions = row.extra_actions();
            let Some(anchor) = row_weak.upgrade() else {
                return;
            };
            show_actions_popover(&anchor.upcast(), actions);
        });
        row.add_controller(click);
    });
    factory.connect_bind(move |_factory, obj| {
        let Some(item) = obj.downcast_ref::<gtk4::ListItem>() else {
            return;
        };
        let Some(row) = item.item().and_downcast::<ResultRow>() else {
            return;
        };
        let Some(row_box) = item.child() else { return };
        if let Some(icon) = row_box.first_child().and_downcast::<gtk4::Image>() {
            apply_icon(&icon, row.icon().as_deref());
        }
        if let Some(text) = row_box.last_child().and_downcast::<gtk4::Box>() {
            if let Some(title) = text.first_child().and_downcast::<gtk4::Label>() {
                title.set_text(&row.title());
            }
            if let Some(subtitle) = text.last_child().and_downcast::<gtk4::Label>() {
                subtitle.set_text(row.subtitle().as_deref().unwrap_or_default());
                subtitle.set_visible(row.subtitle().is_some());
            }
        }
    });
    factory
}

/// Present the item's secondary actions as a popover of flat buttons
/// anchored to the row; clicking one activates the action and closes
/// the launcher (like Enter).
pub(super) fn show_actions_popover(anchor: &gtk4::Widget, actions: Vec<ItemAction>) {
    if actions.is_empty() {
        return;
    }
    let popover = gtk4::Popover::new();
    popover.set_has_arrow(false);
    popover.set_position(gtk4::PositionType::Bottom);
    popover.set_parent(anchor);
    popover.add_css_class("item-menu-popover");
    let menu = gtk4::ListBox::new();
    menu.set_selection_mode(gtk4::SelectionMode::None);
    menu.add_css_class("item-menu");
    menu.add_css_class("boxed-list");
    menu.set_hexpand(true);
    menu.set_halign(gtk4::Align::Fill);
    let popover_weak = popover.downgrade();
    let buttons: Rc<std::cell::RefCell<Vec<gtk4::Button>>> =
        Rc::new(std::cell::RefCell::new(Vec::new()));
    let selected = Rc::new(Cell::new(0usize));
    for ItemAction { label, action } in actions {
        let label_widget = gtk4::Label::new(Some(&label));
        label_widget.set_xalign(0.0);
        label_widget.set_hexpand(true);
        let button = gtk4::Button::builder().child(&label_widget).build();
        button.add_css_class("flat");
        button.set_hexpand(true);
        button.set_halign(gtk4::Align::Fill);
        let popover_weak = popover_weak.clone();
        button.connect_clicked(move |_| {
            if let Some(popover) = popover_weak.upgrade() {
                popover.popdown();
            }
            let action = action.clone();
            later(move |s| s.ui.activate_action(&action));
        });
        menu.append(&button);
        buttons.borrow_mut().push(button);
    }
    popover.set_child(Some(&menu));
    let popover_weak = popover.downgrade();
    popover.connect_closed(move |_| {
        if let Some(popover) = popover_weak.upgrade() {
            popover.unparent();
        }
    });
    popover.popup();

    // Popovers normally focus their first focusable child, but the GTK4
    // ListBox may consume Enter without activating a button. Handle the
    // menu keys explicitly so Return/Enter and arrow navigation work.
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let buttons_for_keys = buttons.clone();
    let selected_for_keys = selected.clone();
    let popover_for_keys = popover.downgrade();
    keys.connect_key_pressed(move |_controller, keyval, _code, _state| match keyval {
        gtk4::gdk::Key::Up => {
            let buttons = buttons_for_keys.borrow();
            if buttons.is_empty() {
                return glib::Propagation::Proceed;
            }
            let next = if selected_for_keys.get() == 0 {
                buttons.len() - 1
            } else {
                selected_for_keys.get() - 1
            };
            selected_for_keys.set(next);
            if let Some(button) = buttons.get(next) {
                button.grab_focus();
            }
            glib::Propagation::Stop
        }
        gtk4::gdk::Key::Down => {
            let buttons = buttons_for_keys.borrow();
            if buttons.is_empty() {
                return glib::Propagation::Proceed;
            }
            let next = (selected_for_keys.get() + 1) % buttons.len();
            selected_for_keys.set(next);
            if let Some(button) = buttons.get(next) {
                button.grab_focus();
            }
            glib::Propagation::Stop
        }
        gtk4::gdk::Key::Return | gtk4::gdk::Key::KP_Enter => {
            let buttons = buttons_for_keys.borrow();
            let focused = buttons
                .iter()
                .find(|button| button.has_focus())
                .or_else(|| buttons.get(selected_for_keys.get()));
            if let Some(button) = focused {
                button.emit_clicked();
            }
            glib::Propagation::Stop
        }
        gtk4::gdk::Key::Escape => {
            if let Some(popover) = popover_for_keys.upgrade() {
                popover.popdown();
            }
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    popover.add_controller(keys);

    if let Some(button) = buttons.borrow().first() {
        button.grab_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use modron::Action;

    fn item(title: &str, subtitle: Option<&str>, icon: Option<&str>) -> Item {
        let mut item = Item::new("id-1", title, Action::CopyText(title.to_string()));
        item.subtitle = subtitle.map(str::to_string);
        item.icon = icon.map(str::to_string);
        item
    }

    #[test]
    fn row_carries_display_fields() {
        let row = ResultRow::new(&item("Firefox", Some("Web browser"), Some("firefox")));
        assert_eq!(row.title(), "Firefox");
        assert_eq!(row.subtitle().as_deref(), Some("Web browser"));
        assert_eq!(row.icon().as_deref(), Some("firefox"));
    }

    #[test]
    fn row_without_optional_fields() {
        let row = ResultRow::new(&item("Plain", None, None));
        assert_eq!(row.title(), "Plain");
        assert!(row.subtitle().is_none());
        assert!(row.icon().is_none());
    }

    #[test]
    fn row_preserves_secondary_actions() {
        let mut item = item("Firefox", None, None);
        item.extra_actions.push(ItemAction {
            label: "New Window".to_string(),
            action: Action::LaunchAppAction {
                app: "firefox.desktop".to_string(),
                action_id: "new-window".to_string(),
                command: "firefox --new-window".to_string(),
            },
        });

        let row = ResultRow::new(&item);

        assert_eq!(row.extra_actions(), item.extra_actions);
    }

    #[test]
    fn icon_resolution() {
        assert!(matches!(
            resolve_icon(Some("firefox")),
            IconSource::Themed(_)
        ));
        assert!(matches!(
            resolve_icon(Some("/home/u/icon.png")),
            IconSource::Path(_)
        ));
        assert!(matches!(
            resolve_icon(Some("./icon.png")),
            IconSource::Path(_)
        ));
        assert!(matches!(resolve_icon(None), IconSource::Fallback));
        assert!(matches!(resolve_icon(Some("")), IconSource::Fallback));
        match resolve_icon(Some("org.kde.Konsole,utilities-terminal")) {
            IconSource::Themed(name) => assert_eq!(name, "org.kde.Konsole"),
            other => panic!("expected themed icon, got {other:?}"),
        }
    }
}
