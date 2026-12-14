//! Built-in providers (C3–C7, C10).

pub mod apps;
pub mod calculator;
pub mod clipboard;
pub mod command;
pub mod files;
pub mod web;

pub use apps::AppsProvider;
pub use calculator::CalculatorProvider;
pub use clipboard::{ClipboardProvider, ClipboardSource};
pub use command::CommandProvider;
pub use files::FilesProvider;
pub use web::WebProvider;
