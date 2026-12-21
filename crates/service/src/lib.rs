//! Application use cases. The CLI and the future Tauri app both call these,
//! so behaviour stays identical between them.

pub mod budgets;
pub mod categories;
pub mod categorise;
pub mod config;
pub mod import;
pub mod report;

pub use config::AppContext;
