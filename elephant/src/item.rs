//! Search results (C1): the [`Item`] a provider produces and the
//! [`Action`] the UI performs when the user activates it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// What happens when the user activates an item (Enter).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Launch an application by desktop-file id (resolved via `gio::AppInfo`).
    LaunchApp(String),
    /// Open a file with the default handler.
    OpenFile(PathBuf),
    /// Copy text to the clipboard (calculator results, clipboard history).
    CopyText(String),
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
        }
    }
}
