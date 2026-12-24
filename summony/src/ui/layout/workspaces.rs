use gtk4::accessible::Property;
use gtk4::prelude::*;

use super::Layout;

impl Layout {
    /// Render the workspace row: a flat number per in-use workspace
    /// (the focused one highlighted) plus one empty slot for the next
    /// workspace. Rebuilds the row on every call.
    pub fn render_workspaces(&self, workspaces: &[crate::hyprland::Workspace]) {
        while let Some(child) = self.workspaces_row.first_child() {
            self.workspaces_row.remove(&child);
        }
        let in_use: Vec<&crate::hyprland::Workspace> =
            workspaces.iter().filter(|w| w.windows > 0).collect();
        for ws in &in_use {
            let button = gtk4::Button::with_label(&ws.id.to_string());
            button.add_css_class("workspace");
            if ws.focused {
                button.add_css_class("active");
            }
            let id = ws.id;
            button.connect_clicked(move |_| crate::hyprland::dispatch_workspace(id));
            button.update_property(&[Property::Label(&format!("Workspace {}", ws.id))]);
            button.set_tooltip_text(Some(&format!("Switch to workspace {}", ws.id)));
            self.workspaces_row.append(&button);
        }
        // The trailing empty slot: the next workspace to open (the
        // focused one when it is already empty).
        let next = in_use.iter().map(|w| w.id).max().unwrap_or(1) + 1;
        let focused_empty = workspaces
            .iter()
            .find(|w| w.focused)
            .is_some_and(|w| w.windows == 0);
        let target = workspaces
            .iter()
            .find(|w| w.focused && w.windows == 0)
            .map(|w| w.id)
            .unwrap_or(next);
        let empty = gtk4::Button::with_label("•");
        empty.add_css_class("workspace");
        empty.add_css_class("empty");
        if focused_empty {
            empty.add_css_class("active");
        }
        empty.connect_clicked(move |_| crate::hyprland::dispatch_workspace(target));
        empty.update_property(&[Property::Label(&format!("Empty workspace slot {}", target))]);
        empty.set_tooltip_text(Some(&format!("Switch to workspace {}", target)));
        self.workspaces_row.append(&empty);
    }
}
