use std::collections::HashMap;

use leptos::prelude::*;
use pf_api::{Report, ReportQuery};
use uuid::Uuid;

use crate::chart::{Series, StackedBars};
use crate::components::Loading;
use crate::i18n::{Strings, fill};
use crate::{AppCtx, TxPreset, tauri};

/// Categorical slots used in order; the rest fold into "Other categories".
const SLOTS: usize = 6;

pub(super) fn default_from(months: u32) -> String {
    let now = js_sys::Date::new_0();
    let (mut y, mut m) = (now.get_full_year() as i32, now.get_month() as i32 + 1);
    m -= months as i32 - 1;
    while m < 1 {
        m += 12;
        y -= 1;
    }
    format!("{y:04}-{m:02}")
}

/// What the transactions behind a figure have in common.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Category(Uuid),
    Uncategorised,
}

/// The chart's series and, for each, where a click on it leads ("Other
/// categories" leads nowhere).
fn series_of(t: &Strings, report: &Report, ids: &HashMap<String, Uuid>) -> (Vec<Series>, Vec<Option<Target>>) {
    let n = report.months.len();
    let fold = report.rows.len() > SLOTS + 1;
    let named = if fold { SLOTS } else { report.rows.len() };
    let mut series: Vec<Series> = report.rows[..named]
        .iter()
        .enumerate()
        .map(|(i, r)| Series {
            name: r.category.clone(),
            values: r.per_month.clone(),
            color: format!("var(--series-{})", i + 1),
        })
        .collect();
    let mut targets: Vec<Option<Target>> =
        report.rows[..named].iter().map(|r| ids.get(&r.category).copied().map(Target::Category)).collect();
    if fold {
        targets.push(None);
        let values = (0..n).map(|m| report.rows[SLOTS..].iter().map(|r| r.per_month[m]).sum()).collect();
        series.push(Series { name: t.other_categories.into(), values, color: "var(--series-7)".into() });
    }
    if report.uncategorised.iter().any(|v| *v != 0) {
        targets.push(Some(Target::Uncategorised));
        series.push(Series {
            name: fill(t.uncategorised_n, &[("n", &report.uncategorised_count)]),
            values: report.uncategorised.clone(),
            color: "var(--series-none)".into(),
        });
    }
    (series, targets)
}

#[component]
pub fn ReportPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let months = RwSignal::new(6u32);
    let from = RwSignal::new(default_from(6));
    let report = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::spending_report(ReportQuery { from: from.get(), months: months.get() })
    });

    view! {
        <header class="page-head">
            <div>
                <h1>{t.report_title}</h1>
                <p class="sub">{t.report_sub}</p>
            </div>
            <div class="filters tight">
                <label class="inline">
                    {t.from}
                    <input type="month" prop:value=move || from.get() on:change=move |ev| from.set(event_target_value(&ev)) />
                </label>
                <select on:change=move |ev| {
                    let m = event_target_value(&ev).parse().unwrap_or(6);
                    months.set(m);
                    from.set(default_from(m));
                }>
                    {[3u32, 6, 12]
                        .into_iter()
                        .map(|m| {
                            view! {
                                <option value=m.to_string() selected=move || months.get() == m>
                                    {fill(t.months_n, &[("n", &m)])}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
            </div>
        </header>
        {move || match report.get() {
            None => view! { <Loading /> }.into_any(),
            Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
            Some(Ok(r)) => report_view(ctx, t, r).into_any(),
        }}
    }
}

fn report_view(ctx: AppCtx, t: &'static Strings, r: Report) -> impl IntoView {
    let spent: i64 = r.total_spending.iter().sum();
    let income: i64 = r.income.iter().sum();
    // Rows are top-level categories, by name.
    let ids: HashMap<String, Uuid> =
        ctx.categories().into_iter().filter(|c| c.depth == 0).map(|c| (c.name, c.id)).collect();
    let (series, targets) = series_of(t, &r, &ids);
    let months = StoredValue::new(r.months.clone());
    let last = r.months.len().saturating_sub(1);
    // Opens the transactions of `target` in the months `first..=last`.
    let go = move |target: Target, first: usize, last: usize| {
        let mut preset = months.with_value(|m| TxPreset::months(&m[first], &m[last]));
        match target {
            Target::Category(id) => preset.category_id = Some(id),
            Target::Uncategorised => preset.uncategorised = true,
        }
        ctx.show_transactions(preset);
    };
    let on_pick = Callback::new(move |(month, series): (usize, usize)| {
        if let Some(Some(target)) = targets.get(series) {
            go(*target, month, month);
        }
    });
    let cell = move |v: i64| if v == 0 { "·".to_owned() } else { t.number(v) };
    // A figure that opens its transactions, when it has any to show.
    let figure = move |v: i64, target: Option<Target>, first: usize, last: usize| match target {
        Some(target) if v != 0 => view! {
            <button class="link" title=t.see_transactions on:click=move |_| go(target, first, last)>
                {cell(v)}
            </button>
        }
        .into_any(),
        _ => cell(v).into_any(),
    };
    let line = move |label: String, values: &[i64], class: &'static str, target: Option<Target>| {
        let name = match target {
            Some(target) => view! {
                <button class="link" title=t.see_transactions on:click=move |_| go(target, 0, last)>
                    {label}
                </button>
            }
            .into_any(),
            None => label.into_any(),
        };
        view! {
            <tr class=class>
                <td>{name}</td>
                {values
                    .iter()
                    .enumerate()
                    .map(|(m, v)| view! { <td class="num">{figure(*v, target, m, m)}</td> })
                    .collect_view()}
                <td class="num strong">{figure(values.iter().sum(), target, 0, last)}</td>
            </tr>
        }
    };

    view! {
        <div class="tiles">
            <div class="tile">
                <div class="tile-label">{t.tile_spent}</div>
                <div class="tile-value">{t.money(spent)}</div>
            </div>
            <div class="tile">
                <div class="tile-label">{t.tile_income}</div>
                <div class="tile-value">{t.money(income)}</div>
            </div>
            <div class="tile">
                <div class="tile-label">{t.tile_uncategorised}</div>
                <div class="tile-value">{t.money(r.uncategorised.iter().sum())}</div>
                <div class="tile-note">{fill(t.n_transactions, &[("n", &r.uncategorised_count)])}</div>
            </div>
        </div>
        <section class="card">
            {if spent > 0 {
                view! { <StackedBars months=r.months.clone() series=series on_pick=on_pick /> }.into_any()
            } else {
                view! { <p class="muted">{t.no_spending}</p> }.into_any()
            }}
        </section>
        <section class="card">
            <table class="data report">
                <thead>
                    <tr>
                        <th scope="col">{t.col_category}</th>
                        {r.months.iter().map(|m| view! { <th scope="col" class="num">{t.month_label(m)}</th> }).collect_view()}
                        <th scope="col" class="num">{t.col_total}</th>
                    </tr>
                </thead>
                <tbody>
                    {r
                        .rows
                        .iter()
                        .map(|row| {
                            let target = ids.get(&row.category).copied().map(Target::Category);
                            line(row.category.clone(), &row.per_month, "", target)
                        })
                        .collect_view()}
                    {(r.uncategorised.iter().any(|v| *v != 0))
                        .then(|| {
                            line(
                                fill(t.uncategorised_n, &[("n", &r.uncategorised_count)]),
                                &r.uncategorised,
                                "muted",
                                Some(Target::Uncategorised),
                            )
                        })}
                    {line(t.total_spending.into(), &r.total_spending, "total-row", None)}
                    {line(t.income.into(), &r.income, "income-row", None)}
                </tbody>
            </table>
        </section>
    }
}
