//! Core domain types shared by every other crate. Pure: no database, no IO.

pub mod defaults;
pub mod fingerprint;
pub mod money;
mod types;

pub use types::*;
