//! API transactions → [`RawTransaction`].

use pf_domain::RawTransaction;
use pf_domain::money::{AmountFormat, parse_amount};

use crate::Transaction;

#[derive(Debug, Default)]
pub struct Mapped {
    pub transactions: Vec<RawTransaction>,
    /// Booked transactions left out because we can't store them faithfully.
    pub skipped: usize,
}

/// Keeps booked transactions in the account's currency. Pending ones are
/// ignored: their date and text still change, and they come back when booked.
pub fn map_transactions(transactions: Vec<Transaction>, currency: &str) -> Mapped {
    let mut out = Mapped::default();
    for t in transactions.into_iter().filter(|t| t.status == "BOOK") {
        match map_one(t, currency) {
            Some(raw) => out.transactions.push(raw),
            None => out.skipped += 1,
        }
    }
    out
}

fn clean(text: Option<String>) -> Option<String> {
    text.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn map_one(t: Transaction, currency: &str) -> Option<RawTransaction> {
    if !t.transaction_amount.currency.eq_ignore_ascii_case(currency) {
        return None;
    }
    let magnitude = parse_amount(&t.transaction_amount.amount, AmountFormat::PLAIN).ok()?.checked_abs()?;
    let debit = match t.credit_debit_indicator.as_str() {
        "DBIT" => true,
        "CRDT" => false,
        _ => return None,
    };
    let (party, party_account) = if debit { (t.creditor, t.creditor_account) } else { (t.debtor, t.debtor_account) };
    let operation_type = t.bank_transaction_code.and_then(|c| clean(c.description).or(clean(c.code)));
    let remittance = t.remittance_information.unwrap_or_default().join(" ");
    let description = clean(Some(remittance))
        .or_else(|| clean(party.and_then(|p| p.name)))
        .or_else(|| operation_type.clone())
        .unwrap_or_else(|| "(no description)".into());
    Some(RawTransaction {
        booking_date: t.booking_date.or(t.transaction_date).or(t.value_date)?,
        value_date: t.value_date,
        amount_minor: if debit { -magnitude } else { magnitude },
        description,
        operation_type,
        counterparty_iban: clean(party_account.and_then(|a| a.iban)),
        balance_after_minor: t
            .balance_after_transaction
            .filter(|b| b.currency.eq_ignore_ascii_case(currency))
            .and_then(|b| parse_amount(&b.amount, AmountFormat::PLAIN).ok()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: serde_json::Value) -> Vec<Transaction> {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn maps_booked_transactions() {
        let mapped = map_transactions(
            parse(serde_json::json!([
                { "transaction_amount": { "currency": "EUR", "amount": "12.5" }, "credit_debit_indicator": "DBIT",
                  "status": "BOOK", "booking_date": "2026-12-18", "value_date": "2026-12-17",
                  "remittance_information": ["COMPRA", "PINGO DOCE"], "creditor": { "name": "Pingo Doce" },
                  "creditor_account": { "iban": "PT50000000000000000000000" },
                  "bank_transaction_code": { "description": null, "code": "PMNT" },
                  "balance_after_transaction": { "currency": "EUR", "amount": "-3.10" }, "unknown": 1 },
                { "transaction_amount": { "currency": "EUR", "amount": "1000.00" }, "credit_debit_indicator": "CRDT",
                  "status": "BOOK", "transaction_date": "2026-12-16", "remittance_information": [" "],
                  "debtor": { "name": "Empresa" } },
                { "transaction_amount": { "currency": "EUR", "amount": "1.00" }, "credit_debit_indicator": "DBIT",
                  "status": "PDNG" }
            ])),
            "EUR",
        );
        assert_eq!(mapped.skipped, 0);
        let [a, b] = &mapped.transactions[..] else { panic!("pending must be ignored") };
        assert_eq!((a.amount_minor, a.description.as_str()), (-1_250, "COMPRA PINGO DOCE"));
        assert_eq!((a.operation_type.as_deref(), a.balance_after_minor), (Some("PMNT"), Some(-310)));
        assert!(a.counterparty_iban.is_some());
        assert_eq!((b.amount_minor, b.description.as_str()), (100_000, "Empresa"));
        assert_eq!(b.booking_date.to_string(), "2026-12-16");
    }

    #[test]
    fn counts_what_it_cannot_store() {
        let mapped = map_transactions(
            parse(serde_json::json!([
                { "transaction_amount": { "currency": "USD", "amount": "1.00" }, "credit_debit_indicator": "DBIT",
                  "status": "BOOK", "booking_date": "2026-12-18" },
                { "transaction_amount": { "currency": "EUR", "amount": "1.00" }, "credit_debit_indicator": "DBIT",
                  "status": "BOOK" }
            ])),
            "EUR",
        );
        assert_eq!((mapped.transactions.len(), mapped.skipped), (0, 2));
    }
}
