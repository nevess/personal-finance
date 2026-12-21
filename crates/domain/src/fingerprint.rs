//! Deduplication keys. Importing the same (or an overlapping) statement twice
//! must not create duplicate transactions, on any app instance.

use std::collections::HashMap;

use chrono::NaiveDate;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::RawTransaction;

/// Stable form of a raw description used for deduplication: whitespace
/// collapsed and uppercased. Deliberately *not* the categorisation
/// normalisation, which will keep evolving; changing this would break dedup.
pub fn description_key(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ").to_uppercase()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// One fingerprint per transaction, in the same order.
///
/// Genuinely identical transactions (same day, amount and description, e.g.
/// two coffees) are told apart by their occurrence index within the batch.
/// Bank exports cover whole days, so the same day yields the same indexes in
/// any export that contains it.
pub fn fingerprints(account_id: Uuid, transactions: &[RawTransaction]) -> Vec<String> {
    let mut seen: HashMap<(NaiveDate, i64, String), u32> = HashMap::new();
    transactions
        .iter()
        .map(|t| {
            let key = description_key(&t.description);
            let counter = seen.entry((t.booking_date, t.amount_minor, key.clone())).or_insert(0);
            let occurrence = *counter;
            *counter += 1;
            let material = format!("v1|{account_id}|{}|{}|{key}|{occurrence}", t.booking_date, t.amount_minor);
            sha256_hex(material.as_bytes())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tx(day: u32, amount: i64, desc: &str) -> RawTransaction {
        RawTransaction {
            booking_date: NaiveDate::from_ymd_opt(2026, 12, day).unwrap(),
            value_date: None,
            amount_minor: amount,
            description: desc.to_owned(),
            operation_type: None,
            counterparty_iban: None,
            balance_after_minor: None,
        }
    }

    #[test]
    fn identical_rows_get_distinct_fingerprints() {
        let acc = Uuid::now_v7();
        let fps = fingerprints(acc, &[tx(1, -120, "CAFE"), tx(1, -120, "CAFE")]);
        assert_ne!(fps[0], fps[1]);
    }

    #[test]
    fn overlapping_imports_produce_same_fingerprints() {
        let acc = Uuid::now_v7();
        let first = fingerprints(acc, &[tx(1, -120, "CAFE"), tx(2, -500, "Continente")]);
        let second = fingerprints(acc, &[tx(2, -500, "  CONTINENTE "), tx(3, 100, "X")]);
        assert_eq!(first[1], second[0]);
    }

    #[test]
    fn fingerprint_depends_on_account() {
        let t = [tx(1, -120, "CAFE")];
        assert_ne!(fingerprints(Uuid::now_v7(), &t), fingerprints(Uuid::now_v7(), &t));
    }
}
