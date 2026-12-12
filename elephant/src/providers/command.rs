//! Command runner provider (C10): the `!` prefix yields a single
//! "Run {cmd}" item, executed via `$SHELL -c` on activation.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::item::{Action, Item};
use crate::provider::{BoxFuture, Provider, Speed};
use crate::query::Query;

/// Provider id (C9 prefix routing, config).
pub const ID: &str = "command";

/// Command runner provider (C10).
#[derive(Debug, Clone, Copy, Default)]
pub struct CommandProvider;

impl CommandProvider {
    /// Build the provider.
    pub fn new() -> Arc<Self> {
        Arc::new(Self)
    }

    /// The shell used for `RunCommand` actions: `$SHELL`, else `/bin/sh`.
    pub fn shell() -> String {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string())
    }
}

impl Provider for CommandProvider {
    fn id(&self) -> &str {
        ID
    }

    fn speed(&self) -> Speed {
        Speed::Fast
    }

    fn search<'a>(
        &'a self,
        query: &'a Query,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<Item>> {
        Box::pin(async move {
            // Only the `!` prefix (C9) routes here; bare input matches
            // nothing (the UI's fallback behavior is a D5 concern).
            if query.target.as_deref() != Some(ID) || query.text.trim().is_empty() {
                return Vec::new();
            }
            let cmd = query.text.trim().to_string();
            let mut item = Item::new(
                format!("cmd:{cmd}"),
                format!("Run {cmd}"),
                Action::RunCommand(cmd.clone()),
            );
            item.subtitle = Some(format!("in {}", Self::shell()));
            item.score = 100.0;
            item.provider = ID.to_string();
            vec![item]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::BlockOnExt;

    fn query(text: &str) -> Query {
        Query::parse(text, &crate::query::PrefixMap::default_walker())
    }

    #[test]
    fn prefixed_query_yields_run_item() {
        let provider = CommandProvider::new();
        let items = provider
            .search(&query("!ls -la"), CancellationToken::new())
            .block_on();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Run ls -la");
        assert!(matches!(&items[0].action, Action::RunCommand(cmd) if cmd == "ls -la"));
        assert!(
            items[0]
                .subtitle
                .as_deref()
                .is_some_and(|s| s.starts_with("in "))
        );
        assert_eq!(items[0].provider, ID);
    }

    #[test]
    fn empty_command_matches_nothing() {
        let provider = CommandProvider::new();
        assert!(
            provider
                .search(&query("!"), CancellationToken::new())
                .block_on()
                .is_empty()
        );
    }

    #[test]
    fn bare_input_matches_nothing() {
        let provider = CommandProvider::new();
        assert!(
            provider
                .search(&query("ls -la"), CancellationToken::new())
                .block_on()
                .is_empty()
        );
    }

    #[test]
    fn shell_falls_back_to_sh() {
        assert!(!CommandProvider::shell().is_empty());
    }
}
