//! The landing page: this month at a glance, from the same data as the
//! Spending, Budgets and Transactions pages, with links into them.

use std::collections::HashMap;

use leptos::prelude::*;
use pf_api::{BudgetQuery, BudgetReport, Report, ReportQuery, Transaction, TxQuery};
use uuid::Uuid;

use super::budgets::{current_month, status_parts};
use super::report::default_from;
use crate::components::amount_view;
use crate::i18n::{Strings, fill};
use crate::{AppCtx, Page, TxPreset, tauri};

/// Months fetched: this one, and those "usual" is averaged over.
const MONTHS: u32 = 6;
/// Rows per list.
const TOP: usize = 5;

/// (class, used %) of the meter for all budgets together.
fn total_meter(b: &BudgetReport) -> (&'static str, f64) {
    let (spent, budget) = (b.total_spent_minor.max(0) as f64, b.total_budget_minor.max(1) as f64);
    let ahead = b.elapsed.is_some_and(|e| spent > budget * e * 1.1);
    let class = if spent > budget {
        "over"
    } else if spent >= budget * 0.9 || ahead {
        "warning"
    } else {
        "ok"
    };
    (class, (spent / budget * 100.0).min(100.0))
}

/// "+12%" / "-8%" from `previous` to `now`; nothing to compare with zero.
fn change(now: i64, previous: i64) -> Option<String> {
    (previous > 0).then(|| format!("{:+.0}%", (now - previous) as f64 / previous as f64 * 100.0))
}

/// This month's biggest categories: (name, spent, average of the months before).
fn top_categories(report: &Report) -> Vec<(String, i64, i64)> {
    let before = report.months.len().saturating_sub(1);
    let mut rows: Vec<(String, i64, i64)> = report
        .rows
        .iter()
        .filter_map(|r| {
            let spent = *r.per_month.last()?;
            let usual = if before == 0 { 0 } else { r.per_month[..before].iter().sum::<i64>() / before as i64 };
            (spent > 0).then(|| (r.category.clone(), spent, usual))
        })
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1));
    rows.truncate(TOP);
    rows
}

#[component]
pub fn OverviewPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let report = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::spending_report(ReportQuery { from: default_from(MONTHS), months: MONTHS })
    });
    let budgets = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::budget_report(BudgetQuery { month: current_month() })
    });
    let recent = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::list_transactions(TxQuery { limit: TOP as u64 + 1, ..Default::default() })
    });
    let pending = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::list_transactions(TxQuery { uncategorised: true, limit: 2_000, ..Default::default() })
    });
    let nothing_yet = move || recent.get().and_then(Result::ok).is_some_and(|list| list.is_empty());

    view! {
        <header class="page-head">
            <div>
                <h1>{t.nav_overview}</h1>
                <p class="sub">{fill(t.overview_sub, &[("month", &t.month_label(&current_month()))])}</p>
            </div>
        </header>
        {move || {
            if nothing_yet() {
                return view! {
                    <div class="empty">
                        <h2>{t.first_run_title}</h2>
                        <p>{t.overview_first_run}</p>
                        <div class="buttons">
                            <button class="primary" on:click=move |_| ctx.page.set(Page::Import)>
                                {t.first_run_import}
                            </button>
                            <button on:click=move |_| ctx.page.set(Page::Bank)>{t.bank_connect_title}</button>
                        </div>
                    </div>
                }
                    .into_any();
            }
            view! {
                {move || tiles(ctx, t, report.get().and_then(Result::ok), pending.get().and_then(Result::ok))}
                <div class="overview-grid">
                    <section class="card">
                        {move || match budgets.get() {
                            None => view! { <p class="muted">{t.loading}</p> }.into_any(),
                            Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
                            Some(Ok(b)) => budgets_view(ctx, t, b).into_any(),
                        }}
                    </section>
                    <section class="card">
                        {move || match report.get() {
                            None => view! { <p class="muted">{t.loading}</p> }.into_any(),
                            Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
                            Some(Ok(r)) => top_view(ctx, t, r).into_any(),
                        }}
                    </section>
                </div>
                <section class="card">
                    {move || match recent.get() {
                        None => view! { <p class="muted">{t.loading}</p> }.into_any(),
                        Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
                        Some(Ok(list)) => recent_view(ctx, t, list).into_any(),
                    }}
                </section>
            }
                .into_any()
        }}
    }
}

fn tiles(ctx: AppCtx, t: &'static Strings, report: Option<Report>, pending: Option<Vec<Transaction>>) -> impl IntoView {
    let money = |v: Option<i64>| v.map(|v| t.money(v)).unwrap_or_else(|| "—".to_owned());
    let last = |values: &[i64]| values.last().copied();
    let spent = report.as_ref().and_then(|r| last(&r.total_spending));
    let income = report.as_ref().and_then(|r| last(&r.income));
    let left = spent.zip(income).map(|(s, i)| i - s);
    // Against the month before, when there is one with spending.
    let versus = report.as_ref().and_then(|r| {
        let n = r.months.len();
        let previous = *r.total_spending.get(n.checked_sub(2)?)?;
        let change = change(spent?, previous)?;
        Some(fill(t.overview_versus, &[("change", &change), ("month", &t.month_label(&r.months[n - 2]))]))
    });
    let to_review = pending.as_ref().map(Vec::len);

    view! {
        <div class="tiles four">
            <button class="tile" on:click=move |_| ctx.page.set(Page::Report)>
                <div class="tile-label">{t.overview_spent}</div>
                <div class="tile-value">{money(spent)}</div>
                <div class="tile-note">{versus}</div>
            </button>
            <div class="tile">
                <div class="tile-label">{t.overview_income}</div>
                <div class="tile-value">{money(income)}</div>
            </div>
            <div class="tile">
                <div class="tile-label">{t.overview_left}</div>
                <div class="tile-value" class:negative=left.is_some_and(|v| v < 0)>
                    {money(left)}
                </div>
            </div>
            <button class="tile" on:click=move |_| ctx.page.set(Page::Review)>
                <div class="tile-label">{t.overview_review}</div>
                <div class="tile-value">{to_review.map(|n| n.to_string()).unwrap_or_else(|| "—".to_owned())}</div>
                <div class="tile-note">
                    {if to_review == Some(0) { t.caught_up_title } else { t.overview_review_note }}
                </div>
            </button>
        </div>
    }
}

fn budgets_view(ctx: AppCtx, t: &'static Strings, b: BudgetReport) -> impl IntoView {
    let open = view! {
        <button class="ghost small" on:click=move |_| ctx.page.set(Page::Budgets)>
            {t.nav_budgets}
            " ›"
        </button>
    };
    if b.lines.is_empty() {
        return view! {
            <div class="card-head">
                <h2>{t.overview_budgets}</h2>
                {open}
            </div>
            <p class="muted">{t.overview_no_budgets}</p>
        }
        .into_any();
    }
    let (class, used) = total_meter(&b);
    let pace = b.elapsed.map(|e| (e * 100.0).min(100.0));
    let count = |status: &str| b.lines.iter().filter(|l| l.status == status).count();
    let (over, near) = (count("over"), count("warning"));
    let counts =
        fill(t.overview_budget_counts, &[("over", &over), ("near", &near), ("ok", &(b.lines.len() - over - near))]);
    let figures =
        fill(t.spent_of, &[("spent", &t.money(b.total_spent_minor)), ("budget", &t.money(b.total_budget_minor))]);
    // The ones that need a look, worst first.
    let mut attention: Vec<_> = b.lines.iter().filter(|l| l.status != "ok").collect();
    attention.sort_by_key(|l| (l.status != "over", l.budget_minor - l.spent_minor));
    let attention = attention
        .into_iter()
        .take(TOP)
        .map(|line| {
            let (class, icon, label) = status_parts(t, line);
            let name = line.path.rsplit(" > ").next().unwrap_or(&line.path).to_owned();
            let figures =
                fill(t.spent_of, &[("spent", &t.money(line.spent_minor)), ("budget", &t.money(line.budget_minor))]);
            view! {
                <li class="budget-head">
                    <span class="budget-name" title=line.path.clone()>{name}</span>
                    <span class=format!("status-chip {class}")>
                        <span class="status-icon" aria-hidden="true">{icon}</span>
                        {label}
                    </span>
                    <span class="budget-figures">{figures}</span>
                </li>
            }
        })
        .collect_view();

    view! {
        <div class="card-head">
            <h2>{t.overview_budgets}</h2>
            {open}
        </div>
        <div class="overview-figure">{figures.clone()}</div>
        <div
            class="meter"
            role="progressbar"
            aria-label=t.overview_budgets
            aria-valuemin="0"
            aria-valuemax="100"
            aria-valuenow=format!("{used:.0}")
            aria-valuetext=figures
        >
            <div class=format!("meter-fill {class}") style=format!("width:{used}%")></div>
            {pace.map(|p| view! { <div class="meter-pace" style=format!("left:{p}%")></div> })}
        </div>
        <p class="count">{counts}</p>
        <ul class="budget-list overview-list">{attention}</ul>
    }
    .into_any()
}

fn top_view(ctx: AppCtx, t: &'static Strings, r: Report) -> impl IntoView {
    let month = r.months.last().cloned().unwrap_or_default();
    let ids: HashMap<String, Uuid> =
        ctx.categories().into_iter().filter(|c| c.depth == 0).map(|c| (c.name, c.id)).collect();
    let rows = top_categories(&r);
    let head = view! {
        <div class="card-head">
            <h2>{t.overview_top}</h2>
            <button class="ghost small" on:click=move |_| ctx.page.set(Page::Report)>
                {t.nav_report}
                " ›"
            </button>
        </div>
    };
    if rows.is_empty() {
        return view! {
            {head}
            <p class="muted">{t.no_spending}</p>
        }
        .into_any();
    }
    let body = rows
        .into_iter()
        .map(|(name, spent, usual)| {
            let label = match ids.get(&name).copied() {
                Some(id) => {
                    let month = month.clone();
                    view! {
                        <button
                            class="link"
                            title=t.see_transactions
                            on:click=move |_| {
                                ctx.show_transactions(TxPreset {
                                    category_id: Some(id),
                                    ..TxPreset::months(&month, &month)
                                })
                            }
                        >
                            {name}
                        </button>
                    }
                    .into_any()
                }
                None => name.into_any(),
            };
            view! {
                <tr>
                    <td>{label}</td>
                    <td class="num">{t.money(spent)}</td>
                    <td class="num muted">{t.money(usual)}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        {head}
        <table class="data">
            <thead>
                <tr>
                    <th scope="col">{t.col_category}</th>
                    <th scope="col" class="num">{t.col_spent}</th>
                    <th scope="col" class="num">{t.col_usual}</th>
                </tr>
            </thead>
            <tbody>{body}</tbody>
        </table>
    }
    .into_any()
}

fn recent_view(ctx: AppCtx, t: &'static Strings, list: Vec<Transaction>) -> impl IntoView {
    let body = list
        .into_iter()
        .take(TOP)
        .map(|tx| {
            let amount = amount_view(t, tx.amount_minor, Some(&tx.currency));
            let name = tx.merchant.unwrap_or(tx.description);
            view! {
                <tr>
                    <td class="date">{tx.booking_date.format(t.format.date).to_string()}</td>
                    <td class="desc">
                        <div class="desc-main">{name}</div>
                    </td>
                    <td class="cat muted">{tx.category.unwrap_or_default()}</td>
                    <td class="num">{amount}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="card-head">
            <h2>{t.overview_recent}</h2>
            <button class="ghost small" on:click=move |_| ctx.page.set(Page::Transactions)>
                {t.nav_transactions}
                " ›"
            </button>
        </div>
        <table class="data">
            <tbody>{body}</tbody>
        </table>
    }
}

#[cfg(test)]
mod tests {
    use pf_api::ReportRow;

    use super::*;

    #[test]
    fn changes_and_top_categories() {
        assert_eq!(change(112_00, 100_00).as_deref(), Some("+12%"));
        assert_eq!(change(92_00, 100_00).as_deref(), Some("-8%"));
        assert_eq!(change(50_00, 0), None);

        let row = |name: &str, per_month: &[i64]| ReportRow {
            category: name.into(),
            per_month: per_month.to_vec(),
            total: per_month.iter().sum(),
        };
        let report = Report {
            months: vec!["2026-10".into(), "2026-11".into(), "2026-12".into()],
            rows: vec![row("Casa", &[100, 300, 50]), row("Lazer", &[10, 30, 80]), row("Saúde", &[40, 0, 0])],
            uncategorised: vec![0; 3],
            uncategorised_count: 0,
            total_spending: vec![150, 330, 130],
            income: vec![0; 3],
        };
        // Biggest this month first, "usual" from the months before; nothing spent, not listed.
        assert_eq!(top_categories(&report), vec![("Lazer".into(), 80, 20), ("Casa".into(), 50, 200)]);
    }
}
