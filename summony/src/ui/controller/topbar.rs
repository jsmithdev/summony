use crate::hyprland::Workspace;

use super::UiController;

impl UiController {
    /// Update the workspace row from the Hyprland poller; no-op when the
    /// list is unchanged (the poller fires every ~750 ms).
    pub(crate) fn set_workspaces(&mut self, workspaces: Vec<Workspace>) {
        if self.workspaces == workspaces {
            return;
        }
        self.workspaces = workspaces;
        if let Some(layout) = self.layout.as_ref() {
            layout.render_workspaces(&self.workspaces);
        }
    }
}
