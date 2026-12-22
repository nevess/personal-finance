//! Money moved between my own accounts shows up twice: a debit in one and a
//! credit in the other. Both legs are categorised as a transfer so they
//! count neither as spending nor as income.

use std::collections::HashMap;

use chrono::NaiveDate;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct TransferCandidate {
    pub id: Uuid,
    pub account_id: Uuid,
    pub date: NaiveDate,
    pub amount_minor: i64,
    pub currency: String,
    /// The description mentions a transfer (TRF, SEPA, MB WAY...). At least
    /// one leg must, so a purchase and an unrelated refund of the same amount
    /// in two accounts aren't paired.
    pub looks_like_transfer: bool,
}

/// Words that mark a description as a transfer (on normalised text).
pub fn looks_like_transfer(description_norm: &str) -> bool {
    // The last two are a card topping up an account elsewhere, seen from each side.
    ["TRF", "TRANSF", "SEPA", "MBWAY", "MB WAY", "TOP-UP", "TRANSACAO VISA ORDEM CLIENTE"]
        .iter()
        .any(|k| description_norm.contains(k))
}

/// Pairs debits with credits of the same amount and currency in a different
/// account, at most `max_days` apart, closest date first. Returns
/// `(debit_id, credit_id)` pairs; each transaction is used at most once.
pub fn pair_transfers(candidates: &[TransferCandidate], max_days: i64) -> Vec<(Uuid, Uuid)> {
    let mut credits: HashMap<(&str, i64), Vec<&TransferCandidate>> = HashMap::new();
    for c in candidates.iter().filter(|c| c.amount_minor > 0) {
        credits.entry((c.currency.as_str(), c.amount_minor)).or_default().push(c);
    }

    let mut debits: Vec<&TransferCandidate> = candidates.iter().filter(|c| c.amount_minor < 0).collect();
    debits.sort_by_key(|d| (d.date, d.id));

    let mut used: std::collections::HashSet<Uuid> = std::collections::HashSet::new();
    let mut pairs = Vec::new();
    for debit in debits {
        let Some(options) = credits.get(&(debit.currency.as_str(), -debit.amount_minor)) else { continue };
        let best = options
            .iter()
            .filter(|c| {
                c.account_id != debit.account_id
                    && !used.contains(&c.id)
                    && (c.date - debit.date).num_days().abs() <= max_days
                    && (c.looks_like_transfer || debit.looks_like_transfer)
            })
            .min_by_key(|c| ((c.date - debit.date).num_days().abs(), c.date, c.id));
        if let Some(credit) = best {
            used.insert(credit.id);
            pairs.push((debit.id, credit.id));
        }
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(account: Uuid, day: u32, amount: i64, transfer: bool) -> TransferCandidate {
        TransferCandidate {
            id: Uuid::now_v7(),
            account_id: account,
            date: NaiveDate::from_ymd_opt(2026, 12, day).unwrap(),
            amount_minor: amount,
            currency: "EUR".into(),
            looks_like_transfer: transfer,
        }
    }

    #[test]
    fn pairs_opposite_legs_in_different_accounts() {
        let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
        let out = c(a, 10, -25_000, true);
        let far = c(b, 14, 25_000, false); // 4 days: too far
        let near = c(b, 11, 25_000, false);
        let same_account = c(a, 10, 25_000, true);
        let pairs = pair_transfers(&[out.clone(), far, near.clone(), same_account], 3);
        assert_eq!(pairs, vec![(out.id, near.id)]);
    }

    #[test]
    fn requires_a_transfer_hint_and_uses_each_leg_once() {
        let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
        assert!(pair_transfers(&[c(a, 1, -4_530, false), c(b, 1, 4_530, false)], 3).is_empty());

        let d1 = c(a, 1, -10_000, true);
        let d2 = c(a, 2, -10_000, true);
        let credit = c(b, 2, 10_000, true);
        let pairs = pair_transfers(&[d1.clone(), d2, credit.clone()], 3);
        assert_eq!(pairs, vec![(d1.id, credit.id)]);
    }

    #[test]
    fn transfer_hints() {
        assert!(looks_like_transfer("TRF IMEDIATA SEPA+ PARA X"));
        assert!(looks_like_transfer("TRANSFERENCIA CONTA SERVICO DE 0006"));
        assert!(!looks_like_transfer("COMPRA MB CARTAO CONTINENTE"));
    }
}
