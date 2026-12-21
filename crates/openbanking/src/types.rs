//! The parts of the API's JSON we use. Everything the docs mark optional is
//! an `Option`: banks fill in very different subsets.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

/// How the API identifies a bank.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankId {
    pub name: String,
    pub country: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Bank {
    #[serde(flatten)]
    pub id: BankId,
    /// Longest consent the bank gives, in seconds.
    pub maximum_consent_validity: i64,
}

#[derive(Deserialize)]
pub(crate) struct BanksBody {
    pub aspsps: Vec<Bank>,
}

#[derive(Deserialize)]
pub(crate) struct AuthBody {
    pub url: String,
}

#[derive(Default, Deserialize)]
pub(crate) struct ErrorBody {
    pub message: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Session {
    pub session_id: String,
    pub accounts: Vec<SessionAccount>,
    pub access: Access,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Access {
    pub valid_until: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SessionAccount {
    /// Changes with every session; `None` if transactions can't be read.
    pub uid: Option<String>,
    /// The same account keeps this across sessions.
    pub identification_hash: String,
    pub account_id: Option<AccountId>,
    pub name: Option<String>,
    pub details: Option<String>,
    pub product: Option<String>,
    pub currency: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AccountId {
    pub iban: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct TransactionsBody {
    pub transactions: Vec<Transaction>,
    pub continuation_key: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Transaction {
    pub transaction_amount: Amount,
    /// `CRDT` or `DBIT`.
    pub credit_debit_indicator: String,
    /// `BOOK` for booked; `PDNG` and others are not final.
    pub status: String,
    pub booking_date: Option<NaiveDate>,
    pub value_date: Option<NaiveDate>,
    pub transaction_date: Option<NaiveDate>,
    pub remittance_information: Option<Vec<String>>,
    pub creditor: Option<Party>,
    pub debtor: Option<Party>,
    pub creditor_account: Option<AccountId>,
    pub debtor_account: Option<AccountId>,
    pub bank_transaction_code: Option<BankTransactionCode>,
    pub balance_after_transaction: Option<Amount>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Amount {
    pub currency: String,
    /// Decimal text, e.g. `1.23`.
    pub amount: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Party {
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BankTransactionCode {
    pub description: Option<String>,
    pub code: Option<String>,
}
