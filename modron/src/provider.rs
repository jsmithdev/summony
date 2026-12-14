//! The provider trait (C1).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::item::Item;
use crate::query::Query;

/// A boxed, `Send` future returned by [`Provider::search`].
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How long the engine waits for a provider's results before moving on (C1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    /// Fast providers (in-memory index, no subprocess): 250 ms.
    Fast,
    /// Slow providers (large index, subprocess): 1 s.
    Slow,
}

impl Speed {
    /// The engine timeout for this speed class.
    pub const fn duration(self) -> Duration {
        match self {
            Speed::Fast => Duration::from_millis(250),
            Speed::Slow => Duration::from_secs(1),
        }
    }
}

/// A data source that turns a [`Query`] into ranked [`Item`]s (C1).
///
/// Implementations run concurrently on the engine's runtime. `search` must
/// check `cancel` at await points (and periodically in long loops) so a new
/// keystroke can abort work in flight.
pub trait Provider: Send + Sync {
    /// Stable provider id — used for prefix routing (C9) and config.
    fn id(&self) -> &str;

    /// Timeout class for this provider (C1: fast 250 ms / slow 1 s).
    fn speed(&self) -> Speed {
        Speed::Fast
    }

    /// Search for `query`. Results should be sorted by score, best first.
    fn search<'a>(
        &'a self,
        query: &'a Query,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<Item>>;
}
