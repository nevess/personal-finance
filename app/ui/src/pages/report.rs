use leptos::prelude::*;
use pf_api::{Report, ReportQuery};

use crate::chart::{Series, StackedBars};
use crate::i18n::{Strings, fill};
use crate::{AppCtx, tauri};

/// Categorical slots used in order; the rest fold into "Other categories".
const SLOTS: usize = 6;

fn default_from(months: u32) -> String {
    let now = js_sys::Date::new_0();
    let (mut y, mut m) = (now.get_full_year() as i32, now.get_month() as i32 + 1);
    m -= months as i32 - 1;
    while m < 1 {
        m += 12;
        y -= 1;
    }
    format!("{y:04}-{m:02}")
}

fn series_of(t: &Strings, report: &Report) -> Vec<Series> {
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
    if fold {
        let values = (0..n).map(|m| report.rows[SLOTS..].iter().map(|r| r.per_month[m]).sum()).collect();
        series.push(Series { name: t.other_categories.into(), values, color: "var(--series-7)".into() });
    }
    if report.uncategorised.iter().any(|v| *v != 0) {
        series.push(Series {
            name: fill(t.uncategorised_n, &[("n", &report.uncategorised_count)]),
            values: report.uncategorised.clone(),
            color: "var(--series-none)".into(),
        });
    }
    series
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
            None => view! { <p class="muted">{t.loading}</p> }.into_any(),
            Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
            Some(Ok(r)) => report_view(t, r).into_any(),
        }}
    }
}

fn report_view(t: &'static Strings, r: Report) -> impl IntoView {
    let spent: i64 = r.total_spending.iter().sum();
    let income: i64 = r.income.iter().sum();
    let series = series_of(t, &r);
    let cell = move |v: i64| if v == 0 { "·".to_owned() } else { t.number(v) };
    let line = move |label: String, values: &[i64], class: &'static str| {
        view! {
            <tr class=class>
                <td>{label}</td>
                {values.iter().map(|v| view! { <td class="num">{cell(*v)}</td> }).collect_view()}
                <td class="num strong">{cell(values.iter().sum())}</td>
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
                view! { <StackedBars months=r.months.clone() series=series /> }.into_any()
            } else {
                view! { <p class="muted">{t.no_spending}</p> }.into_any()
            }}
        </section>
        <section class="card">
            <table class="data report">
                <thead>
                    <tr>
                        <th>{t.col_category}</th>
                        {r.months.iter().map(|m| view! { <th class="num">{t.month_label(m)}</th> }).collect_view()}
                        <th class="num">{t.col_total}</th>
                    </tr>
                </thead>
                <tbody>
                    {r.rows.iter().map(|row| line(row.category.clone(), &row.per_month, "")).collect_view()}
                    {(r.uncategorised.iter().any(|v| *v != 0))
                        .then(|| {
                            line(fill(t.uncategorised_n, &[("n", &r.uncategorised_count)]), &r.uncategorised, "muted")
                        })}
                    {line(t.total_spending.into(), &r.total_spending, "total-row")}
                    {line(t.income.into(), &r.income, "income-row")}
                </tbody>
            </table>
        </section>
    }
}
