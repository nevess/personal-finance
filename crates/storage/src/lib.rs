//! Database access. Works on SQLite (local file) and PostgreSQL (shared by
//! several app instances) with the same code and migrations.

mod categorisation;
mod entities;
pub mod migration;
mod store;

pub use categorisation::*;
pub use store::*;
