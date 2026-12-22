//! Categorisation logic, independent of storage:
//!
//! 1. [`normalise`]: clean a bank description and extract the merchant.
//! 2. [`transfers`]: pair the two legs of a transfer between my accounts.
//! 3. [`engine`]: rules (by priority), then merchant memory.
//! 4. [`suggest`]: for what is left, a suggestion to confirm, from similar descriptions.
//!
//! The service crate runs these over the stored transactions; manual
//! categories are never passed in for re-categorisation.

pub mod engine;
pub mod normalise;
pub mod suggest;
pub mod transfers;

pub use engine::{Decision, Engine, Facts, RuleError, RuleSpec};
pub use normalise::{extract_merchant, fold, merchant_of, normalise_description};
pub use suggest::{Example, Suggester, Suggestion};
pub use transfers::{TransferCandidate, pair_transfers};
