//! Background task (D7/D10): polls MPRIS on an interval, applies user
//! actions, and posts panel refreshes.

use std::sync::Arc;

use crate::ui::widgets::post_refresh;

use super::POLL;
use super::actions;
use super::state::{self, MediaInner};

/// Spawn the background task for one widget instance.
pub(super) fn spawn(inner: Arc<MediaInner>, id: &'static str, runtime: tokio::runtime::Handle) {
    runtime.spawn(async move {
        let Some(mut rx) = inner.actions_rx.lock().ok().and_then(|mut g| g.take()) else {
            return;
        };
        let mut interval = tokio::time::interval(POLL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = inner.cancel.cancelled() => break,
                _ = interval.tick() => {
                    state::poll(&inner).await;
                    post_refresh(id);
                }
                maybe_action = rx.recv() => {
                    let Some(action) = maybe_action else {
                        break;
                    };
                    actions::handle_action(&inner, action).await;
                    post_refresh(id);
                }
            }
        }
    });
}
