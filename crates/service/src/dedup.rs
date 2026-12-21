//! Deduplication between the two sources of transactions. Within a source,
//! fingerprints are enough. Across them they aren't: the bank words the same
//! transaction differently in its export and in its API. What does agree is
//! the date and the amount, so those are matched by count: if a day has one
//! −5,00 € from a file and the API reports two, one is new.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use chrono::NaiveDate;
use pf_domain::{ImportSource, RawTransaction};
use pf_storage::Store;
use uuid::Uuid;

pub(crate) struct Deduplicated {
    /// Without the ones already stored from the other source.
    pub rows: Vec<(RawTransaction, String)>,
    /// How many of `rows` are not stored yet.
    pub new: usize,
}

/// `rows` must cover whole days, as bank exports and API requests do.
pub(crate) async fn drop_other_source_duplicates(
    store: &Store,
    account_id: Uuid,
    source: ImportSource,
    mut rows: Vec<(RawTransaction, String)>,
) -> Result<Deduplicated> {
    let dates = || rows.iter().map(|(t, _)| t.booking_date);
    let (Some(from), Some(to)) = (dates().min(), dates().max()) else { return Ok(Deduplicated { rows, new: 0 }) };
    let stored = store.stored_transactions(account_id, from, to).await?;

    let incoming: HashSet<String> = rows.iter().map(|(_, fp)| fp.clone()).collect();
    let known: HashSet<&str> = stored.iter().map(|t| t.fingerprint.as_str()).collect();
    // Stored by the other source and not matched by fingerprint.
    let mut unmatched: HashMap<(NaiveDate, i64), usize> = HashMap::new();
    for t in stored.iter().filter(|t| t.source != source && !incoming.contains(&t.fingerprint)) {
        *unmatched.entry((t.booking_date, t.amount_minor)).or_default() += 1;
    }

    let mut new = 0;
    rows.retain(|(t, fp)| {
        if known.contains(fp.as_str()) {
            return true;
        }
        match unmatched.get_mut(&(t.booking_date, t.amount_minor)) {
            Some(left) if *left > 0 => {
                *left -= 1;
                false
            }
            _ => {
                new += 1;
                true
            }
        }
    });
    Ok(Deduplicated { rows, new })
}
