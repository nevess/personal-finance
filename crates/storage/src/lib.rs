//! Database access. Works on SQLite (local file) and PostgreSQL (shared by
//! several app instances) with the same code and migrations.

mod categorisation;
mod category_edit;
mod entities;
pub mod migration;
mod store;

pub use categorisation::*;
pub use category_edit::*;
pub use store::*;
