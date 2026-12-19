use gtk4::prelude::*;

/// The first focusable descendant of `w` (or `w` itself), in tree order.
/// Collapsed expanders are skipped so focus never lands on hidden content.
pub fn first_focusable(w: &gtk4::Widget) -> Option<gtk4::Widget> {
    if w.can_focus() && w.is_visible() {
        return Some(w.clone());
    }
    if let Some(expander) = w.downcast_ref::<gtk4::Expander>()
        && !expander.is_expanded()
    {
        return None;
    }
    let mut child = w.first_child();
    while let Some(c) = child {
        if let Some(f) = first_focusable(&c) {
            return Some(f);
        }
        child = c.next_sibling();
    }
    None
}
