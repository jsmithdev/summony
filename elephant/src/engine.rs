//! The engine (C1): concurrent fan-out, per-provider timeouts, incremental
//! results on a channel, and cancellation of in-flight queries.
//!
//! `Engine::query` must be called from within a tokio runtime context (the
//! daemon's background runtime, or a test runtime).

use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::item::Item;
use crate::provider::Provider;
use crate::query::{PrefixMap, Query};
use crate::score::rank;
use crate::usage::UsageStats;

/// Events streamed to the UI as providers finish (C1: incremental results).
#[derive(Debug)]
pub enum EngineEvent {
    /// A provider finished; its ranked items (capped, deduped, boosted).
    Batch { provider: String, items: Vec<Item> },
    /// All providers for this query have finished (or were cancelled or
    /// timed out).
    Done,
}

struct InFlight {
    cancel: CancellationToken,
}

/// The Elephant engine (C1).
///
/// Cloning is cheap; all state is shared.
#[derive(Clone)]
pub struct Engine {
    providers: Vec<Arc<dyn Provider>>,
    usage: Arc<UsageStats>,
    prefixes: PrefixMap,
    in_flight: Arc<Mutex<Option<InFlight>>>,
}

impl Engine {
    /// Build an engine over `providers` (C1).
    pub fn new(providers: Vec<Arc<dyn Provider>>, usage: Arc<UsageStats>) -> Self {
        Self {
            providers,
            usage,
            prefixes: PrefixMap::default_walker(),
            in_flight: Arc::new(Mutex::new(None)),
        }
    }

    /// Override the prefix → provider routing (C9).
    pub fn set_prefixes(&mut self, prefixes: PrefixMap) {
        self.prefixes = prefixes;
    }

    pub fn prefixes(&self) -> &PrefixMap {
        &self.prefixes
    }

    pub fn usage(&self) -> &Arc<UsageStats> {
        &self.usage
    }

    /// The ids of the enabled providers.
    pub fn provider_ids(&self) -> Vec<&str> {
        self.providers.iter().map(|p| p.id()).collect()
    }

    /// Record an item activation (feeds the C2 usage boost, C8).
    pub fn record_activation(&self, item: &Item) {
        self.usage.record(&item.id);
    }

    /// Run a query (C1).
    ///
    /// Results stream on the returned receiver as each provider finishes, so
    /// the UI can fill the list incrementally. Starting a new query cancels
    /// the previous one.
    pub fn query(&self, raw: &str) -> (Query, mpsc::UnboundedReceiver<EngineEvent>) {
        let query = Query::parse(raw, &self.prefixes);

        // A new keystroke cancels the in-flight query (C1).
        let cancel = CancellationToken::new();
        {
            let mut guard = self.in_flight.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(prev) = guard.take() {
                prev.cancel.cancel();
            }
            *guard = Some(InFlight {
                cancel: cancel.clone(),
            });
        }

        let (tx, rx) = mpsc::unbounded_channel();
        // Prefix routing (C9): a prefixed query goes to one provider only.
        let providers: Vec<Arc<dyn Provider>> = self
            .providers
            .iter()
            .filter(|p| query.target.as_deref().is_none_or(|t| t == p.id()))
            .cloned()
            .collect();

        let usage = self.usage.clone();
        let task_query = query.clone();
        tokio::spawn(async move {
            let mut handles = Vec::with_capacity(providers.len());
            for provider in providers {
                let tx = tx.clone();
                let cancel = cancel.clone();
                handles.push(tokio::spawn(run_provider(
                    provider,
                    task_query.clone(),
                    cancel,
                    tx,
                    usage.clone(),
                )));
            }
            for handle in handles {
                let _ = handle.await;
            }
            let _ = tx.send(EngineEvent::Done);
        });

        (query, rx)
    }
}

/// Run one provider with its timeout and cancellation (C1).
async fn run_provider(
    provider: Arc<dyn Provider>,
    query: Query,
    cancel: CancellationToken,
    tx: mpsc::UnboundedSender<EngineEvent>,
    usage: Arc<UsageStats>,
) {
    let id = provider.id().to_string();
    let timeout = provider.speed().duration();

    let fut = provider.search(&query, cancel.clone());
    let items = tokio::select! {
        _ = cancel.cancelled() => {
            debug!(provider = %id, "query cancelled");
            return;
        }
        result = tokio::time::timeout(timeout, fut) => match result {
            Ok(items) => items,
            Err(_) => {
                warn!(
                    provider = %id,
                    timeout = ?timeout,
                    "provider timed out — skipping its results"
                );
                return;
            }
        },
    };

    let items = rank(items, &usage);
    debug!(provider = %id, items = items.len(), "provider finished");
    let _ = tx.send(EngineEvent::Batch {
        provider: id,
        items,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Action;
    use crate::provider::{BoxFuture, Speed};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    /// A mock provider that sleeps for `delay` before answering (C1 tests).
    struct MockProvider {
        id: &'static str,
        speed: Speed,
        delay: Duration,
        cancelled: Arc<AtomicBool>,
    }

    impl MockProvider {
        fn new(id: &'static str, speed: Speed, delay: Duration) -> Arc<Self> {
            Arc::new(Self {
                id,
                speed,
                delay,
                cancelled: Arc::new(AtomicBool::new(false)),
            })
        }
    }

    impl Provider for MockProvider {
        fn id(&self) -> &str {
            self.id
        }

        fn speed(&self) -> Speed {
            self.speed
        }

        fn search<'a>(
            &'a self,
            query: &'a Query,
            cancel: CancellationToken,
        ) -> BoxFuture<'a, Vec<Item>> {
            Box::pin(async move {
                // Flags when the future is dropped before completing
                // normally — i.e. the engine cancelled the query (C1).
                struct Dropped(Arc<AtomicBool>);
                impl Drop for Dropped {
                    fn drop(&mut self) {
                        self.0.store(true, Ordering::SeqCst);
                    }
                }
                let dropped = Dropped(self.cancelled.clone());
                tokio::select! {
                    _ = cancel.cancelled() => {
                        Vec::new()
                    }
                    _ = tokio::time::sleep(self.delay) => {
                        drop(dropped); // finished normally — not cancelled
                        vec![scored(Item::new(
                            format!("{}-1", self.id),
                            format!("{} item for {}", self.id, query.text),
                            Action::Custom(query.text.clone()),
                        ))]
                    }
                }
            })
        }
    }

    fn scored(mut item: Item) -> Item {
        item.score = 10.0;
        item
    }

    fn empty_usage() -> Arc<UsageStats> {
        Arc::new(UsageStats::load(std::path::PathBuf::from(
            "/nonexistent/usage.json",
        )))
    }

    /// Collect all events for a query.
    async fn collect(engine: &Engine, raw: &str) -> Vec<EngineEvent> {
        let (_query, mut rx) = engine.query(raw);
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            if matches!(event, EngineEvent::Done) {
                break;
            }
            events.push(event);
        }
        events
    }

    #[tokio::test]
    async fn providers_run_concurrently() {
        // Slow class (1 s timeout) so the 300 ms mocks finish in time;
        // serial execution would take 600 ms, concurrent ~300 ms.
        let engine = Engine::new(
            vec![
                MockProvider::new("p1", Speed::Slow, Duration::from_millis(300)),
                MockProvider::new("p2", Speed::Slow, Duration::from_millis(300)),
            ],
            empty_usage(),
        );
        let t0 = Instant::now();
        let events = collect(&engine, "q").await;
        let elapsed = t0.elapsed();
        assert_eq!(events.len(), 2, "both providers should report");
        // 300 ms each, but concurrent → well under the serial 600 ms.
        assert!(
            elapsed < Duration::from_millis(550),
            "providers should run concurrently, took {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn results_stream_incrementally() {
        let engine = Engine::new(
            vec![
                MockProvider::new("fast", Speed::Fast, Duration::from_millis(50)),
                MockProvider::new("slow", Speed::Slow, Duration::from_millis(400)),
            ],
            empty_usage(),
        );
        let (_query, mut rx) = engine.query("q");
        let first = rx.recv().await.expect("first event");
        match first {
            EngineEvent::Batch { provider, items } => {
                assert_eq!(provider, "fast", "fast provider must stream first");
                assert_eq!(items.len(), 1);
            }
            EngineEvent::Done => panic!("Done before any results"),
        }
        // The slow provider still arrives later.
        let second = rx.recv().await.expect("second event");
        assert!(matches!(second, EngineEvent::Batch { .. }));
        assert!(matches!(rx.recv().await, Some(EngineEvent::Done)));
    }

    #[tokio::test]
    async fn new_query_cancels_in_flight() {
        let slow = MockProvider::new("slow", Speed::Slow, Duration::from_secs(2));
        let slow_flag = Arc::clone(&slow.cancelled);
        let engine = Engine::new(
            vec![
                slow,
                MockProvider::new("fast", Speed::Fast, Duration::from_millis(10)),
            ],
            empty_usage(),
        );
        let (_q1, _rx1) = engine.query("first");
        tokio::time::sleep(Duration::from_millis(50)).await;
        // A new keystroke cancels the first query's in-flight work (C1);
        // the in-flight provider's future is dropped promptly.
        let (_q2, _rx2) = engine.query("second");
        let deadline = Instant::now() + Duration::from_millis(500);
        while !slow_flag.load(Ordering::SeqCst) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(
            slow_flag.load(Ordering::SeqCst),
            "the in-flight slow provider must observe cancellation"
        );
    }

    #[tokio::test]
    async fn slow_provider_times_out_without_blocking_others() {
        let engine = Engine::new(
            vec![
                MockProvider::new("stall", Speed::Slow, Duration::from_secs(3)),
                MockProvider::new("fast", Speed::Fast, Duration::from_millis(50)),
            ],
            empty_usage(),
        );
        let t0 = Instant::now();
        let events = collect(&engine, "q").await;
        let elapsed = t0.elapsed();
        // The stalled provider (3 s) is cut off at its 1 s timeout.
        assert!(
            elapsed < Duration::from_millis(1_800),
            "timeout should fire at ~1 s, took {elapsed:?}"
        );
        let providers: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                EngineEvent::Batch { provider, .. } => Some(provider.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            providers,
            vec!["fast"],
            "timed-out provider must not report"
        );
    }

    #[tokio::test]
    async fn prefix_routes_to_single_provider() {
        let engine = Engine::new(
            vec![
                MockProvider::new("calculator", Speed::Fast, Duration::from_millis(10)),
                MockProvider::new("files", Speed::Slow, Duration::from_millis(10)),
            ],
            empty_usage(),
        );
        let events = collect(&engine, "=2+2").await;
        let providers: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                EngineEvent::Batch { provider, .. } => Some(provider.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            providers,
            vec!["calculator"],
            "only the routed provider runs"
        );
    }

    #[tokio::test]
    async fn unknown_prefix_yields_nothing() {
        let engine = Engine::new(
            vec![MockProvider::new(
                "calculator",
                Speed::Fast,
                Duration::from_millis(10),
            )],
            empty_usage(),
        );
        let events = collect(&engine, "@web").await; // "web" is not enabled
        assert!(events.is_empty());
    }
}
