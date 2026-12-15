//! Modron — summony's asynchronous data engine.
//!
//! A query is broadcast to every enabled **provider** (apps, files,
//! calculator, clipboard, web search, command runner) concurrently; scored
//! items stream back to the UI incrementally so a slow provider never
//! blocks the launcher.
//!
//! This crate is deliberately **GTK-free** so the engine stays testable
//! headless (see `.aboot/DECISIONS.md`). The UI consumes it over an async
//! event channel.
//!
//! # Model
//! - [`Provider`] — a data source that turns a [`Query`] into ranked [`Item`]s.
//! - [`Engine`] — broadcasts each query to all enabled providers
//!   concurrently, applies per-provider timeouts (fast 250 ms / slow 1 s),
//!   ranks results (C2), and streams [`EngineEvent`]s on a channel. A new
//!   query cancels the previous one.
//! - [`Query`] — the typed query; a leading prefix (`=`, `/`, `:`, `!`, `@`)
//!   routes it to a single provider (C9).
//! - [`UsageStats`] — activation counts that boost ranking (C8).

pub mod error;
pub mod fuzzy;
pub mod item;
pub mod provider;
pub mod query;
pub mod score;
pub mod usage;

pub mod engine;
pub mod providers;

pub use engine::{Engine, EngineEvent};
pub use error::EngineError;
pub use item::{Action, Item, ItemAction};
pub use provider::{BoxFuture, Provider, Speed};
pub use providers::{
    AppsProvider, CalculatorProvider, ClipboardProvider, ClipboardSource, CommandProvider,
    FilesProvider, WebProvider,
};
pub use query::{PrefixMap, Query};
pub use usage::{UsageStats, default_path};

#[cfg(test)]
pub mod testutil {
    //! Shared unit-test helpers.

    /// Block on a future in a single-threaded tokio runtime.
    pub trait BlockOnExt: std::future::Future + Sized {
        fn block_on(self) -> Self::Output {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("test runtime")
                .block_on(self)
        }
    }

    impl<T: std::future::Future + ?Sized> BlockOnExt for std::pin::Pin<Box<T>> {}
}
