use std::path::PathBuf;

use elephant::Item;
use gtk4::prelude::*;

const FALLBACK_ICON: &str = "application-x-symbolic";

mod row {
    use glib::prelude::*;
    use glib::subclass::prelude::*;
    use glib_macros::Properties;
    use std::cell::RefCell;

    #[derive(Properties, Default)]
    #[properties(wrapper_type = super::ResultRow)]
    pub struct RowImpl {
        #[property(get, construct_only)]
        title: RefCell<String>,
        #[property(get, construct_only)]
        subtitle: RefCell<Option<String>>,
        #[property(get, construct_only)]
        icon: RefCell<Option<String>>,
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
        glib::Object::builder::<Self>()
            .property("title", item.title.clone())
            .property("subtitle", item.subtitle.clone())
            .property("icon", item.icon.clone())
            .build()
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

#[cfg(test)]
mod tests {
    use super::*;
    use elephant::Action;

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
