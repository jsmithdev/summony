//! Search results (C1): the [`Item`] a provider produces and the
//! [`Action`] the UI performs when the user activates it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// What happens when the user activates an item (Enter).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Launch an application by desktop-file id (resolved via `gio::AppInfo`).
    LaunchApp(String),
    /// Launch a specific one of an application's `Actions=` entries (e.g.
    /// "New Window") by running its `Exec[act]` command. `app` and
    /// `action_id` identify the entry for logging.
    LaunchAppAction {
        app: String,
        action_id: String,
        command: String,
    },
    /// Open a file with the default handler.
    OpenFile(PathBuf),
    /// Copy text to the clipboard (calculator results, current clipboard).
    CopyText(String),
    /// Copy a cliphist history entry by id — the full text is fetched
    /// via `cliphist decode` at activation time (C7).
    CopyClip { id: String },
    /// Open a URL in the default browser.
    OpenUrl(String),
    /// Run a shell command via `$SHELL -c`, detached (C10).
    RunCommand(String),
    /// Provider-specific action (opaque payload).
    Custom(String),
}

/// A single result produced by a provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Stable, unique id — used for dedupe (C2) and usage stats (C8).
    pub id: String,
    /// Primary label.
    pub title: String,
    /// Secondary label (generic name, path, hint).
    pub subtitle: Option<String>,
    /// Icon name (themed icon or file path), resolved by the UI.
    pub icon: Option<String>,
    /// What Enter does.
    pub action: Action,
    /// Relevance score; higher ranks first.
    pub score: f64,
    /// Provider that produced the item.
    pub provider: String,
    /// Secondary actions offered in the item's context menu (right-click),
    /// e.g. an app's `Actions=` entries. Empty for most items.
    pub extra_actions: Vec<ItemAction>,
}

/// A secondary action offered in an item's context menu (right-click).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemAction {
    /// Menu label (e.g. "New Window").
    pub label: String,
    /// What activating the entry does.
    pub action: Action,
}

impl Item {
    /// Build an item; set `score`, `subtitle`, and `icon` as needed.
    pub fn new(id: impl Into<String>, title: impl Into<String>, action: Action) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            icon: None,
            action,
            score: 0.0,
            provider: String::new(),
            extra_actions: Vec::new(),
        }
    }
}
