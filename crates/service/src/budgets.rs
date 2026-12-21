//! Monthly budgets: which amount applies to a month, how much was spent
//! (including sub-categories, refunds counting against it), the pace for
//! the current month, and a status per budget.

use std::collections::HashMap;

use anyhow::{Context, Result};
use chrono::{Datelike, Days, Months, NaiveDate};
use pf_domain::CategoryKind;
use pf_storage::{BudgetRecord, CategoryRecord, Store, TxFilter};
use uuid::Uuid;

/// Months before the current one used for the "usual spending" average.
pub const AVERAGE_MONTHS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetStatus {
    Ok,
    /// At 90% or more, or (this month) spending faster than the month passes.
    Warning,
    Over,
}

impl BudgetStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            BudgetStatus::Ok => "ok",
            BudgetStatus::Warning => "warning",
            BudgetStatus::Over => "over",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BudgetLine {
    pub category_id: Uuid,
    pub path: String,
    pub depth: usize,
    pub budget_minor: i64,
    pub spent_minor: i64,
    /// How much "should" be spent by today at an even pace (current month only).
    pub expected_minor: Option<i64>,
    /// Average monthly spending over the previous months.
    pub average_minor: i64,
    /// Month this amount has applied since.
    pub since: NaiveDate,
    pub status: BudgetStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UnbudgetedLine {
    pub category_id: Uuid,
    pub path: String,
    pub spent_minor: i64,
    pub average_minor: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BudgetReport {
    pub month: NaiveDate,
    /// Share of the month gone by (only when it is the current month).
    pub elapsed: Option<f64>,
    /// In category-tree order.
    pub lines: Vec<BudgetLine>,
    /// Totals count a budget nested under another budget only once.
    pub total_budget_minor: i64,
    pub total_spent_minor: i64,
    /// Top-level expense categories with no budget on them or below them.
    pub unbudgeted: Vec<UnbudgetedLine>,
    pub uncategorised_spent_minor: i64,
}

/// The amount (and since when) that applies to `month`, from one category's
/// rows. `None` when there is no budget that month.
pub fn effective_budget(rows: &[&BudgetRecord], month: NaiveDate) -> Option<(i64, NaiveDate)> {
    rows.iter()
        .filter(|r| r.valid_from <= month)
        .max_by_key(|r| r.valid_from)
        .filter(|r| r.amount_minor > 0)
        .map(|r| (r.amount_minor, r.valid_from))
}

pub fn status(budget: i64, spent: i64, expected: Option<i64>) -> BudgetStatus {
    if spent > budget {
        BudgetStatus::Over
    } else if spent * 10 >= budget * 9 || expected.is_some_and(|e| spent > 0 && spent * 10 > e * 11) {
        BudgetStatus::Warning
    } else {
        BudgetStatus::Ok
    }
}

fn first_of_month(date: NaiveDate) -> NaiveDate {
    date.with_day(1).unwrap_or(date)
}

/// Pure computation, given the categories, budget rows and the
/// transactions of the month and the `AVERAGE_MONTHS` before it.
pub fn compute_report(
    month: NaiveDate,
    today: NaiveDate,
    categories: &[CategoryRecord],
    budgets: &[BudgetRecord],
    transactions: &[(NaiveDate, i64, Option<Uuid>)],
) -> BudgetReport {
    let month = first_of_month(month);
    let window_start = month - Months::new(AVERAGE_MONTHS);
    let next_month = month + Months::new(1);
    let by_id: HashMap<Uuid, &CategoryRecord> = categories.iter().map(|c| (c.id, c)).collect();
    let chain = |id: Uuid| {
        let mut ids = vec![id];
        let mut current = by_id.get(&id).and_then(|c| c.parent_id);
        while let Some(p) = current.filter(|p| !ids.contains(p)) {
            ids.push(p);
            current = by_id.get(&p).and_then(|c| c.parent_id);
        }
        ids
    };

    // Month index: 0..AVERAGE_MONTHS for the previous months, AVERAGE_MONTHS for this one.
    let slots = AVERAGE_MONTHS as usize + 1;
    let mut spent: HashMap<Uuid, Vec<i64>> = HashMap::new();
    let mut uncategorised = 0;
    for &(date, amount, category) in transactions {
        if date < window_start || date >= next_month {
            continue;
        }
        let slot = (0..slots).rev().find(|&i| date >= window_start + Months::new(i as u32)).unwrap_or(0);
        match category.and_then(|c| by_id.get(&c)) {
            Some(c) if c.kind == CategoryKind::Expense => {
                for id in chain(c.id) {
                    spent.entry(id).or_insert_with(|| vec![0; slots])[slot] -= amount;
                }
            }
            Some(_) => {}
            None if slot == slots - 1 && amount < 0 => uncategorised -= amount,
            None => {}
        }
    }
    let spent_now = |id: Uuid| spent.get(&id).map_or(0, |v| v[slots - 1]);
    let average = |id: Uuid| spent.get(&id).map_or(0, |v| v[..slots - 1].iter().sum::<i64>() / AVERAGE_MONTHS as i64);

    let elapsed = (first_of_month(today) == month).then(|| {
        let days = (next_month - month).num_days() as f64;
        f64::from(today.day()) / days
    });

    let mut rows_by_category: HashMap<Uuid, Vec<&BudgetRecord>> = HashMap::new();
    for b in budgets {
        rows_by_category.entry(b.category_id).or_default().push(b);
    }
    let effective: HashMap<Uuid, (i64, NaiveDate)> = rows_by_category
        .iter()
        .filter_map(|(id, rows)| effective_budget(rows, month).map(|e| (*id, e)))
        .filter(|(id, _)| by_id.get(id).is_some_and(|c| !c.archived && c.kind == CategoryKind::Expense))
        .collect();

    let lines: Vec<BudgetLine> = categories
        .iter()
        .filter_map(|c| {
            let (budget, since) = *effective.get(&c.id)?;
            let spent_minor = spent_now(c.id);
            let expected_minor = elapsed.map(|f| (budget as f64 * f).round() as i64);
            Some(BudgetLine {
                category_id: c.id,
                path: c.path.clone(),
                depth: c.depth,
                budget_minor: budget,
                spent_minor,
                expected_minor,
                average_minor: average(c.id),
                since,
                status: status(budget, spent_minor, expected_minor),
            })
        })
        .collect();

    let topmost = |line: &&BudgetLine| chain(line.category_id).iter().skip(1).all(|a| !effective.contains_key(a));
    let total_budget_minor = lines.iter().filter(topmost).map(|l| l.budget_minor).sum();
    let total_spent_minor = lines.iter().filter(topmost).map(|l| l.spent_minor).sum();

    let budgeted_below = |top: Uuid| effective.keys().any(|id| chain(*id).contains(&top));
    let unbudgeted = categories
        .iter()
        .filter(|c| c.parent_id.is_none() && c.kind == CategoryKind::Expense && !c.archived)
        .filter(|c| !budgeted_below(c.id))
        .map(|c| UnbudgetedLine {
            category_id: c.id,
            path: c.path.clone(),
            spent_minor: spent_now(c.id),
            average_minor: average(c.id),
        })
        .filter(|u| u.spent_minor != 0 || u.average_minor != 0)
        .collect();

    BudgetReport {
        month,
        elapsed,
        lines,
        total_budget_minor,
        total_spent_minor,
        unbudgeted,
        uncategorised_spent_minor: uncategorised,
    }
}

pub async fn budget_report(store: &Store, month: NaiveDate, today: NaiveDate) -> Result<BudgetReport> {
    let month = first_of_month(month);
    let from = month - Months::new(AVERAGE_MONTHS);
    let to = (month + Months::new(1)).checked_sub_days(Days::new(1)).context("date out of range")?;
    let txns = store.list_transactions(&TxFilter { from: Some(from), to: Some(to), ..Default::default() }).await?;
    let transactions: Vec<_> = txns.iter().map(|t| (t.booking_date, t.amount_minor, t.category_id)).collect();
    Ok(compute_report(month, today, &store.list_categories().await?, &store.list_budgets().await?, &transactions))
}

/// Sets a category's monthly budget from `month` on (`0` removes it from
/// then on). Does nothing when that amount already applies.
pub async fn set_budget(store: &Store, category_id: Uuid, month: NaiveDate, amount_minor: i64) -> Result<()> {
    let month = first_of_month(month);
    let rows = store.list_budgets().await?;
    let mine: Vec<&BudgetRecord> = rows.iter().filter(|r| r.category_id == category_id).collect();
    let current = effective_budget(&mine, month).map_or(0, |(amount, _)| amount);
    if current == amount_minor && !mine.iter().any(|r| r.valid_from == month) {
        return Ok(());
    }
    Ok(store.set_budget(category_id, month, amount_minor).await?)
}

// Amounts are written as euros_cents (300_00 = 300,00 €).
#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn cat(id: u128, parent: Option<u128>, path: &str, kind: CategoryKind) -> CategoryRecord {
        CategoryRecord {
            id: Uuid::from_u128(id),
            parent_id: parent.map(Uuid::from_u128),
            name: path.rsplit(" > ").next().unwrap().into(),
            kind,
            path: path.into(),
            depth: path.matches(" > ").count(),
            irs_category: None,
            archived: false,
            builtin: false,
            version: 1,
        }
    }

    fn budget(category: u128, from: NaiveDate, amount: i64) -> BudgetRecord {
        BudgetRecord {
            id: Uuid::now_v7(),
            category_id: Uuid::from_u128(category),
            amount_minor: amount,
            valid_from: from,
        }
    }

    #[test]
    fn effective_amount_follows_the_dated_rows() {
        let rows = [budget(1, d(2026, 1, 1), 300_00), budget(1, d(2026, 6, 1), 400_00), budget(1, d(2026, 9, 1), 0)];
        let refs: Vec<&BudgetRecord> = rows.iter().collect();
        assert_eq!(effective_budget(&refs, d(2025, 12, 1)), None);
        assert_eq!(effective_budget(&refs, d(2026, 3, 1)), Some((300_00, d(2026, 1, 1))));
        assert_eq!(effective_budget(&refs, d(2026, 6, 1)), Some((400_00, d(2026, 6, 1))));
        assert_eq!(effective_budget(&refs, d(2026, 10, 1)), None, "0 ends the budget");
    }

    #[test]
    fn statuses() {
        assert_eq!(status(100_00, 101_00, None), BudgetStatus::Over);
        assert_eq!(status(100_00, 90_00, None), BudgetStatus::Warning);
        assert_eq!(status(100_00, 50_00, Some(30_00)), BudgetStatus::Warning, "ahead of pace");
        assert_eq!(status(100_00, 50_00, Some(60_00)), BudgetStatus::Ok);
        assert_eq!(status(100_00, 0, Some(0)), BudgetStatus::Ok);
    }

    #[test]
    fn report_rolls_up_sub_categories_and_averages() {
        let food = 1;
        let market = 2;
        let restaurants = 3;
        let house = 4;
        let income = 5;
        let categories = vec![
            cat(food, None, "Alimentação", CategoryKind::Expense),
            cat(market, Some(food), "Alimentação > Supermercado", CategoryKind::Expense),
            cat(restaurants, Some(food), "Alimentação > Restauração", CategoryKind::Expense),
            cat(house, None, "Casa", CategoryKind::Expense),
            cat(income, None, "Rendimentos", CategoryKind::Income),
        ];
        let budgets = vec![
            budget(food, d(2026, 1, 1), 500_00),
            budget(market, d(2026, 1, 1), 300_00),
            budget(income, d(2026, 1, 1), 1_00), // ignored: not an expense category
        ];
        let id = |n| Some(Uuid::from_u128(n));
        let transactions = vec![
            (d(2026, 12, 2), -250_00, id(market)),
            (d(2026, 12, 5), -100_00, id(restaurants)),
            (d(2026, 12, 6), 20_00, id(restaurants)), // refund
            (d(2026, 12, 7), -700_00, id(house)),
            (d(2026, 12, 8), -30_00, None),
            (d(2026, 12, 9), 1_500_00, id(income)),
            (d(2026, 11, 3), -300_00, id(market)),
            (d(2026, 10, 3), -150_00, id(market)),
            (d(2026, 9, 3), -150_00, id(house)),
            (d(2026, 8, 3), -999_00, id(market)), // outside the window
        ];
        let r = compute_report(d(2026, 12, 1), d(2026, 12, 15), &categories, &budgets, &transactions);

        assert_eq!(r.elapsed, Some(15.0 / 31.0));
        assert_eq!(r.lines.len(), 2);
        let (food_line, market_line) = (&r.lines[0], &r.lines[1]);
        assert_eq!((food_line.path.as_str(), food_line.spent_minor), ("Alimentação", 330_00));
        assert_eq!(food_line.average_minor, 150_00, "(300 + 150 + 0) / 3");
        assert_eq!(market_line.spent_minor, 250_00);
        assert_eq!(market_line.expected_minor, Some(14_516)); // 145,16 €
        assert_eq!(market_line.status, BudgetStatus::Warning, "250 by mid-month of 300");
        assert_eq!(food_line.status, BudgetStatus::Warning, "330 vs 242 expected by now");

        assert_eq!(r.total_budget_minor, 500_00, "the nested budget isn't counted twice");
        assert_eq!(r.total_spent_minor, 330_00);
        assert_eq!(r.unbudgeted.len(), 1);
        assert_eq!((r.unbudgeted[0].path.as_str(), r.unbudgeted[0].spent_minor), ("Casa", 700_00));
        assert_eq!(r.unbudgeted[0].average_minor, 50_00);
        assert_eq!(r.uncategorised_spent_minor, 30_00);

        let past = compute_report(d(2026, 11, 1), d(2026, 12, 15), &categories, &budgets, &transactions);
        assert_eq!(past.elapsed, None);
        assert_eq!(past.lines[1].expected_minor, None);
        assert_eq!(past.lines[1].status, BudgetStatus::Warning, "exactly at the limit is not over");
        let lower = vec![budget(market, d(2026, 11, 1), 250_00)];
        let over = compute_report(d(2026, 11, 1), d(2026, 12, 15), &categories, &lower, &transactions);
        assert_eq!(over.lines[0].status, BudgetStatus::Over);
        assert_eq!(over.lines[0].since, d(2026, 11, 1));
    }
}
