//! Indexed application entry parsed from a `.desktop` file (C3).

/// A named entry in a desktop file's `Actions=` list (e.g. Chromium's
/// "New Window" / "New Incognito Window"). `exec` is the field-code-free
/// `Exec[act]` command; `None` means the entry cannot be launched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AppAction {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) exec: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct AppEntry {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) generic: Option<String>,
    pub(super) comment: Option<String>,
    pub(super) keywords: Vec<String>,
    pub(super) categories: Vec<String>,
    pub(super) icon: Option<String>,
    pub(super) exec: Option<String>,
    pub(super) actions: Vec<AppAction>,
}
