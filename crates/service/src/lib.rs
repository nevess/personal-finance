//! Application use cases. The CLI and the future Tauri app both call these,
//! so behaviour stays identical between them.

pub mod bank;
pub mod budgets;
pub mod categories;
pub mod categorise;
pub mod config;
mod dedup;
pub mod import;
pub mod logging;
pub mod report;

pub use config::AppContext;
