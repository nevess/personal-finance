//! Categorisation logic, independent of storage:
//!
//! 1. [`normalise`]: clean a bank description and extract the merchant.
//! 2. [`transfers`]: pair the two legs of a transfer between my accounts.
//! 3. [`engine`]: rules (by priority), then merchant memory.
//!
//! The service crate runs these over the stored transactions; manual
//! categories are never passed in for re-categorisation.

pub mod engine;
pub mod normalise;
pub mod transfers;

pub use engine::{Decision, Engine, Facts, RuleError, RuleSpec};
pub use normalise::{extract_merchant, fold, normalise_description};
pub use transfers::{TransferCandidate, pair_transfers};
