//! Turn app entries into result items (C2).

use crate::item::{Action, Item, ItemAction};

use super::ID;
use super::entry::AppEntry;

pub(super) fn to_item(entry: &AppEntry) -> Item {
    let subtitle = entry.generic.clone().or_else(|| entry.comment.clone());
    let extra_actions = entry
        .actions
        .iter()
        .filter_map(|a| {
            a.exec.as_ref().map(|command| ItemAction {
                label: a.name.clone(),
                action: Action::LaunchAppAction {
                    app: entry.id.clone(),
                    action_id: a.id.clone(),
                    command: command.clone(),
                },
            })
        })
        .collect();
    Item {
        id: entry.id.clone(),
        title: entry.name.clone(),
        subtitle,
        icon: entry.icon.clone(),
        action: Action::LaunchApp(entry.id.clone()),
        score: 0.0,
        provider: ID.to_string(),
        extra_actions,
    }
}
