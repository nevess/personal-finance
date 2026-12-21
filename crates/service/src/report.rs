//! Spending by top-level category per month.

use std::collections::HashMap;

use anyhow::{Context, Result};
use chrono::{Datelike, Months, NaiveDate};
use pf_domain::CategoryKind;
use pf_storage::{Store, TxFilter};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportRow {
    pub category: String,
    /// Money out per month, positive; refunds in the category reduce it.
    pub per_month: Vec<i64>,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpendingReport {
    /// First day of each month in the report.
    pub months: Vec<NaiveDate>,
    /// Expense categories, biggest total first.
    pub rows: Vec<ReportRow>,
    /// Money out without a category yet.
    pub uncategorised: Vec<i64>,
    pub uncategorised_count: usize,
    /// All expense rows plus uncategorised.
    pub total_spending: Vec<i64>,
    pub income: Vec<i64>,
}

/// `from` is any day in the first month.
pub async fn spending_report(store: &Store, from: NaiveDate, month_count: u32) -> Result<SpendingReport> {
    let first = from.with_day(1).context("invalid date")?;
    let months: Vec<NaiveDate> = (0..month_count.max(1))
        .map(|i| first.checked_add_months(Months::new(i)).context("date out of range"))
        .collect::<Result<_>>()?;
    let end =
        months.last().copied().unwrap_or(first).checked_add_months(Months::new(1)).context("date out of range")?
            - chrono::Days::new(1);

    let categories = store.list_categories().await?;
    // Every category → (its top-level ancestor's name, its kind).
    let by_id: HashMap<Uuid, &pf_storage::CategoryRecord> = categories.iter().map(|c| (c.id, c)).collect();
    let top_of = |id: Uuid| -> Option<(String, CategoryKind)> {
        let mut c = *by_id.get(&id)?;
        while let Some(parent) = c.parent_id.and_then(|p| by_id.get(&p)) {
            c = parent;
        }
        Some((c.name.clone(), by_id.get(&id)?.kind))
    };

    let txns = store.list_transactions(&TxFilter { from: Some(first), to: Some(end), ..Default::default() }).await?;

    let n = months.len();
    let mut rows: HashMap<String, Vec<i64>> = HashMap::new();
    let mut uncategorised = vec![0; n];
    let mut uncategorised_count = 0;
    let mut income = vec![0; n];
    for t in &txns {
        let Some(m) = months.iter().rposition(|start| *start <= t.booking_date) else { continue };
        match t.category_id.and_then(top_of) {
            None if t.amount_minor < 0 => {
                uncategorised[m] -= t.amount_minor;
                uncategorised_count += 1;
            }
            None => {}
            Some((top, CategoryKind::Expense)) => rows.entry(top).or_insert_with(|| vec![0; n])[m] -= t.amount_minor,
            Some((_, CategoryKind::Income)) => income[m] += t.amount_minor,
            Some((_, CategoryKind::Transfer | CategoryKind::Ignore)) => {}
        }
    }

    let mut rows: Vec<ReportRow> = rows
        .into_iter()
        .map(|(category, per_month)| ReportRow { total: per_month.iter().sum(), category, per_month })
        .collect();
    rows.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.category.cmp(&b.category)));

    let total_spending = (0..n).map(|m| rows.iter().map(|r| r.per_month[m]).sum::<i64>() + uncategorised[m]).collect();
    Ok(SpendingReport { months, rows, uncategorised, uncategorised_count, total_spending, income })
}
