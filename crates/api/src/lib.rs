//! Request and response types of the desktop app's commands. The backend
//! (Tauri, native) and the UI (Leptos, wasm32) both use these, so the two
//! sides can't drift apart. Enum-like values travel as their lowercase
//! names ("expense", "merchant", "debit"...), as stored in the database.

use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Wrapper for commands that take no arguments (Tauri expects an object).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoArgs {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppInfo {
    pub version: String,
    /// Connection string with the password hidden.
    pub database: String,
    pub backend: String,
    pub instance_id: String,
    /// Set when the database couldn't be opened; every other command fails.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: Uuid,
    pub name: String,
    pub institution: String,
    pub account_type: String,
    pub currency: String,
    /// How many transactions it holds.
    pub transactions: u64,
}

/// The new name, institution and type of an account (its currency stays).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountUpdate {
    pub id: Uuid,
    pub name: String,
    pub institution: String,
    pub account_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteAccount {
    pub id: Uuid,
    /// Also delete its transactions, imports and own rules. Without this,
    /// an account that has any is refused.
    pub with_transactions: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAccount {
    pub name: String,
    pub institution: String,
    pub account_type: String,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportFormat {
    pub id: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportRequest {
    pub path: String,
    pub account_id: Uuid,
    /// Bundled format id or a path to a format file.
    pub format: String,
    /// Leave out transactions booked before this day; `None` = take all.
    #[serde(default)]
    pub start_date: Option<NaiveDate>,
    pub dry_run: bool,
    pub force: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedRow {
    pub booking_date: NaiveDate,
    pub value_date: Option<NaiveDate>,
    pub operation_type: Option<String>,
    pub amount_minor: i64,
    pub balance_after_minor: Option<i64>,
    pub description: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoriseSummary {
    pub total: usize,
    pub manual: usize,
    pub transfers: usize,
    pub by_rule: usize,
    pub by_merchant: usize,
    pub uncategorised: usize,
    pub changed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ImportResult {
    DryRun {
        rows: Vec<ParsedRow>,
        /// How many were left out for being before the start date.
        before_start: usize,
        warnings: Vec<String>,
    },
    AlreadyImported {
        imported_at: String,
        inserted: i32,
    },
    Imported {
        inserted: usize,
        duplicates: usize,
        before_start: usize,
        warnings: Vec<String>,
        summary: Option<CategoriseSummary>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxQuery {
    pub account_id: Option<Uuid>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// This category and its sub-categories.
    pub category_id: Option<Uuid>,
    pub uncategorised: bool,
    /// Case- and accent-insensitive text in the description or the merchant.
    pub search: Option<String>,
    pub limit: u64,
    /// Only those whose category this rule chose.
    #[serde(default)]
    pub rule_id: Option<Uuid>,
    /// The order, when not newest first. It is applied before `limit`.
    #[serde(default)]
    pub sort: Option<TxSort>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxSort {
    /// date, account, amount, description (the merchant, where known), category.
    pub key: String,
    pub descending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    pub id: Uuid,
    pub account_id: Uuid,
    pub account_name: String,
    pub booking_date: NaiveDate,
    pub amount_minor: i64,
    pub currency: String,
    pub description: String,
    pub operation_type: Option<String>,
    pub merchant: Option<String>,
    pub category_id: Option<Uuid>,
    /// Full path, e.g. "Alimentação > Supermercado".
    pub category: Option<String>,
    /// none, rule, merchant, transfer, manual.
    pub source: String,
    /// For a transaction without a category: one to consider.
    #[serde(default)]
    pub suggestion: Option<Suggestion>,
    /// The rule that chose the category, when one did.
    #[serde(default)]
    pub rule: Option<RuleRef>,
}

/// Which rule categorised a transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleRef {
    pub id: Uuid,
    /// One that comes with the app, rather than one of the user's.
    pub builtin: bool,
}

/// A category offered, never applied, for a transaction that has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub category_id: Uuid,
    /// Full path.
    pub category: String,
    /// The merchant or description of the transaction it resembles.
    pub like: String,
}

/// Categories for several transactions at once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetCategories {
    pub changes: Vec<CategoryChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryChange {
    pub txn_id: Uuid,
    /// `None` hands the transaction back to automatic categorisation.
    pub category_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub path: String,
    pub depth: usize,
    /// expense, income, transfer, ignore.
    pub kind: String,
    /// Hidden from pickers and not assigned automatically.
    pub archived: bool,
    /// A default category: can be edited and archived, not deleted.
    pub builtin: bool,
    /// For optimistic locking: send it back with an update.
    pub version: i32,
    /// Transactions directly in this category.
    pub transactions: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewCategory {
    pub name: String,
    pub parent_id: Option<Uuid>,
    /// For top-level categories; sub-categories take their parent's kind.
    pub kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryUpdate {
    pub id: Uuid,
    pub version: i32,
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryUpdated {
    pub category: Category,
    /// Set when the change re-ran automatic categorisation.
    pub summary: Option<CategoriseSummary>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryUsage {
    pub transactions: u64,
    pub manual: u64,
    pub rules: u64,
    pub merchants: u64,
    pub children: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveCategory {
    pub id: Uuid,
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteCategory {
    pub id: Uuid,
    /// Where its transactions, rules and remembered merchants go; `None`
    /// leaves the transactions uncategorised.
    pub reassign_to: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetCategory {
    pub txn_id: Uuid,
    /// `None` hands the transaction back to automatic categorisation.
    pub category_id: Option<Uuid>,
    pub create_rule: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualResult {
    pub merchant: Option<String>,
    /// Description of the rule created, if any.
    pub rule: Option<String>,
    pub summary: CategoriseSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub id: Uuid,
    pub short_id: String,
    pub priority: i32,
    /// description, merchant, type.
    pub field: String,
    /// contains, word, equals, starts_with, regex.
    pub op: String,
    pub pattern: String,
    /// any, debit, credit.
    pub direction: String,
    pub amount_min: Option<i64>,
    pub amount_max: Option<i64>,
    pub account_id: Option<Uuid>,
    pub category_id: Uuid,
    pub category: String,
    pub builtin: bool,
    pub enabled: bool,
    /// How many transactions get their category from it right now. Zero
    /// when nothing matches, or when another rule or a choice made by hand
    /// comes first every time.
    #[serde(default)]
    pub transactions: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleDraft {
    pub field: String,
    pub op: String,
    pub pattern: String,
    pub direction: String,
    pub amount_min: Option<i64>,
    pub amount_max: Option<i64>,
    pub account_id: Option<Uuid>,
    pub category_id: Uuid,
    pub priority: i32,
}

/// The new version of one of the user's rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleUpdate {
    pub id: Uuid,
    pub draft: RuleDraft,
}

/// Switches a rule on or off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnableRule {
    pub id: Uuid,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulePreview {
    pub count: usize,
    /// Matches categorised by hand, which the rule won't change.
    pub manual: usize,
    /// Newest first, at most 20.
    pub examples: Vec<PreviewRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewRow {
    pub booking_date: NaiveDate,
    pub amount_minor: i64,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportQuery {
    /// "YYYY-MM"
    pub from: String,
    pub months: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// "YYYY-MM" per column.
    pub months: Vec<String>,
    pub rows: Vec<ReportRow>,
    pub uncategorised: Vec<i64>,
    pub uncategorised_count: usize,
    pub total_spending: Vec<i64>,
    pub income: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportRow {
    pub category: String,
    pub per_month: Vec<i64>,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetQuery {
    /// "YYYY-MM"
    pub month: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetLine {
    pub category_id: Uuid,
    pub path: String,
    pub depth: usize,
    pub budget_minor: i64,
    pub spent_minor: i64,
    /// What an even pace would have spent by today (current month only).
    pub expected_minor: Option<i64>,
    /// Average of the previous months.
    pub average_minor: i64,
    /// "YYYY-MM" this amount has applied since.
    pub since: String,
    /// ok, warning, over.
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnbudgetedLine {
    pub category_id: Uuid,
    pub path: String,
    pub spent_minor: i64,
    pub average_minor: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BudgetReport {
    /// "YYYY-MM"
    pub month: String,
    /// Share of the month gone by, when it is the current month.
    pub elapsed: Option<f64>,
    pub lines: Vec<BudgetLine>,
    pub total_budget_minor: i64,
    pub total_spent_minor: i64,
    pub unbudgeted: Vec<UnbudgetedLine>,
    pub uncategorised_spent_minor: i64,
    /// How many previous months "average" covers.
    pub average_months: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetBudget {
    pub category_id: Uuid,
    /// "YYYY-MM": the amount applies from this month on.
    pub from_month: String,
    /// Monthly amount in minor units; 0 removes the budget from that month.
    pub amount_minor: i64,
}

/// Formats minor units the Portuguese way: `-1.234,56`. Same output as
/// `pf_domain::money::format_minor`, kept here so the UI doesn't depend on
/// the domain crate.
pub fn format_amount(minor: i64) -> String {
    let abs = minor.unsigned_abs();
    let int = (abs / 100).to_string();
    let mut grouped = String::with_capacity(int.len() + int.len() / 3);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(c);
    }
    format!("{}{grouped},{:02}", if minor < 0 { "-" } else { "" }, abs % 100)
}

/// Parses "12", "12,5" or "1.234,56" (also with "." as decimal separator
/// when there's no comma) into minor units. For form inputs.
pub fn parse_amount_input(text: &str) -> Option<i64> {
    let t = text.trim().replace([' ', '€'], "");
    if t.is_empty() {
        return None;
    }
    let normalised = if t.contains(',') { t.replace('.', "").replace(',', ".") } else { t };
    let (int, frac) = normalised.split_once('.').unwrap_or((&normalised, ""));
    if int.is_empty() && frac.is_empty() || frac.len() > 2 {
        return None;
    }
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if !digits(int.trim_start_matches('-')) || !digits(frac) {
        return None;
    }
    let negative = int.starts_with('-');
    let int: i64 = int.trim_start_matches('-').parse().unwrap_or(0);
    let frac: i64 = format!("{frac:0<2}").parse().ok()?;
    let value = int.checked_mul(100)?.checked_add(frac)?;
    Some(if negative { -value } else { value })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_like_the_domain_crate() {
        assert_eq!(format_amount(-123_456), "-1.234,56");
        assert_eq!(format_amount(5), "0,05");
    }

    #[test]
    fn parses_form_amounts() {
        assert_eq!(parse_amount_input("12"), Some(1_200));
        assert_eq!(parse_amount_input("12,5"), Some(1_250));
        assert_eq!(parse_amount_input("1.234,56 €"), Some(123_456));
        assert_eq!(parse_amount_input("12.50"), Some(1_250));
        assert_eq!(parse_amount_input(""), None);
        assert_eq!(parse_amount_input("1,234"), None);
        assert_eq!(parse_amount_input("abc"), None);
    }

    #[test]
    fn import_result_is_tagged() {
        let r = ImportResult::AlreadyImported { imported_at: "x".into(), inserted: 1 };
        let json = format!("{:?}", r);
        assert!(json.contains("AlreadyImported"));
    }
}

/// The Enable Banking application used for bank sync.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankSettings {
    pub application_id: String,
    pub private_key_file: String,
    pub redirect_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankStatus {
    /// Bank sync is set up on this computer.
    pub configured: bool,
    /// The saved settings, or defaults to start from.
    pub settings: BankSettings,
    pub connections: Vec<BankConnection>,
}

impl BankStatus {
    /// How many things only the user can fix or should know about.
    pub fn problems(&self) -> usize {
        let failing = |c: &BankConnection| c.accounts.iter().filter(|a| a.last_error.is_some()).count();
        self.connections.iter().map(|c| if c.active { failing(c) } else { 1 }).sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankConnection {
    pub id: Uuid,
    pub bank: String,
    /// `false`: the consent ended and has to be renewed.
    pub active: bool,
    pub valid_until: Option<NaiveDate>,
    pub accounts: Vec<BankAccount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankAccount {
    pub id: Uuid,
    pub name: String,
    /// `…1234`: end of the IBAN, or of the number for a card.
    pub iban_masked: Option<String>,
    pub is_card: bool,
    pub currency: String,
    /// Our account that receives its transactions.
    pub account_id: Option<Uuid>,
    /// `false`: not part of the current consent.
    pub shared: bool,
    /// Local time.
    pub last_synced_at: Option<NaiveDateTime>,
    pub last_error: Option<String>,
    /// Only transactions from this day on are wanted; `None` = all.
    pub start_date: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectBank {
    New { bank: String, country: String },
    Renew { id: Uuid },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkBankAccount {
    pub bank_account_id: Uuid,
    /// `None` stops syncing it.
    pub account_id: Option<Uuid>,
    /// Fetch transactions from this day on; `None` = all the bank has.
    #[serde(default)]
    pub start_date: Option<NaiveDate>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankSyncResult {
    /// Accounts tried; 0 when none was due.
    pub accounts: usize,
    pub failed: usize,
    pub inserted: usize,
    /// Transactions that can't be stored (other currency or incomplete).
    pub skipped: usize,
}

/// One line of the import history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastImport {
    /// Local time.
    pub imported_at: NaiveDateTime,
    pub account: String,
    /// file, api (a bank sync).
    pub source: String,
    pub file_name: Option<String>,
    /// Transactions it contained, and how many of them were new.
    pub rows: i32,
    pub inserted: i32,
}

/// What clearing the imported data would delete.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedData {
    pub transactions: u64,
    /// Of those, how many were categorised by hand.
    pub manual: u64,
    pub imports: u64,
    /// Accounts linked to a bank: the next sync downloads their history again.
    pub linked_accounts: u64,
}
