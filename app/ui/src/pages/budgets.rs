use std::sync::Arc;

use leptos::html::Input;
use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{BudgetLine, BudgetQuery, BudgetReport, SetBudget, parse_amount_input};
use uuid::Uuid;

use crate::components::Loading;
use crate::i18n::{Strings, fill};
use crate::picker::CategoryPicker;
use crate::{AppCtx, TxPreset, tauri};

pub(super) fn current_month() -> String {
    let now = js_sys::Date::new_0();
    format!("{:04}-{:02}", now.get_full_year(), now.get_month() + 1)
}

fn shift_month(ym: &str, delta: i32) -> String {
    let (y, m) = ym.split_once('-').unwrap_or(("2026", "1"));
    let index = y.parse::<i32>().unwrap_or(2026) * 12 + m.parse::<i32>().unwrap_or(1) - 1 + delta;
    format!("{:04}-{:02}", index.div_euclid(12), index.rem_euclid(12) + 1)
}

/// A friendly starting amount: the usual spending rounded up to 10 €.
fn suggestion(average_minor: i64) -> String {
    if average_minor <= 0 { String::new() } else { ((average_minor + 999) / 1000 * 10).to_string() }
}

/// (css class, icon, label) for a budget line's status.
pub(super) fn status_parts(t: &Strings, line: &BudgetLine) -> (&'static str, &'static str, &'static str) {
    match line.status.as_str() {
        "over" => ("over", "▲", t.status_over),
        "warning" if line.spent_minor * 10 >= line.budget_minor * 9 => ("warning", "!", t.status_warning),
        "warning" => ("warning", "!", t.status_ahead),
        _ => ("ok", "✓", t.status_ok),
    }
}

/// Spent-vs-budget meter with the even-pace marker.
fn meter(line: &BudgetLine, class: &'static str, label: String) -> impl IntoView + use<> {
    let used = (line.spent_minor.max(0) as f64 / line.budget_minor as f64 * 100.0).min(100.0);
    let pace = line.expected_minor.map(|e| (e as f64 / line.budget_minor as f64 * 100.0).min(100.0));
    view! {
        <div
            class="meter"
            role="progressbar"
            aria-label=label
            aria-valuemin="0"
            aria-valuemax="100"
            aria-valuenow=format!("{used:.0}")
        >
            <div class=format!("meter-fill {class}") style=format!("width:{used}%")></div>
            {pace.map(|p| view! { <div class="meter-pace" style=format!("left:{p}%")></div> })}
        </div>
    }
}

#[component]
pub fn BudgetsPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let month = RwSignal::new(current_month());
    let report = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::budget_report(BudgetQuery { month: month.get() })
    });

    // "Add a budget" form; the "without a budget" list can prefill it.
    let new_category = RwSignal::new(None::<Uuid>);
    let new_amount = RwSignal::new(String::new());

    // `previous` is the amount a removal can be undone to.
    let save = move |category_id: Uuid, amount_minor: i64, from_month: String, previous: Option<i64>| {
        let removing = amount_minor == 0;
        spawn_local(async move {
            let label = t.month_label(&from_month);
            match tauri::set_budget(SetBudget { category_id, from_month: from_month.clone(), amount_minor }).await {
                Ok(()) => {
                    let template = if removing { t.budget_removed } else { t.budget_saved };
                    let message = fill(template, &[("month", &label)]);
                    match previous.filter(|_| removing) {
                        Some(amount_minor) => ctx.notify_undo(
                            message,
                            Arc::new(move || {
                                let request = SetBudget { category_id, from_month: from_month.clone(), amount_minor };
                                spawn_local(async move {
                                    match tauri::set_budget(request).await {
                                        Ok(()) => {
                                            ctx.notify(ctx.t().undone);
                                            ctx.changed();
                                        }
                                        Err(e) => ctx.error(e),
                                    }
                                });
                            }),
                        ),
                        None => ctx.notify(message),
                    }
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
        });
    };

    let amount_input = NodeRef::<Input>::new();
    let add = move || {
        let Some(category_id) = new_category.get_untracked() else { return ctx.error(t.choose_category) };
        let text = new_amount.get_untracked();
        match parse_amount_input(&text).filter(|v| *v > 0) {
            Some(amount) => {
                save(category_id, amount, month.get_untracked(), None);
                new_category.set(None);
                new_amount.set(String::new());
            }
            None => ctx.error(fill(t.not_amount, &[("value", &text)])),
        }
    };

    // Expense categories that don't have a budget yet this month.
    let budgetable = Signal::derive(move || {
        let budgeted: Vec<Uuid> = report
            .get()
            .and_then(Result::ok)
            .map(|r| r.lines.iter().map(|l| l.category_id).collect())
            .unwrap_or_default();
        ctx.categories()
            .into_iter()
            .filter(|c| c.kind == "expense" && !budgeted.contains(&c.id))
            .map(|c| c.id)
            .collect::<Vec<Uuid>>()
    });

    view! {
        <header class="page-head">
            <div>
                <h1>{t.budgets_title}</h1>
                <p class="sub">{t.budgets_sub}</p>
            </div>
            <div class="filters tight">
                <button class="ghost" title=t.prev_month aria-label=t.prev_month on:click=move |_| month.update(|m| *m = shift_month(m, -1))>
                    "‹"
                </button>
                <input type="month" prop:value=move || month.get() on:change=move |ev| month.set(event_target_value(&ev)) />
                <button class="ghost" title=t.next_month aria-label=t.next_month on:click=move |_| month.update(|m| *m = shift_month(m, 1))>
                    "›"
                </button>
                <button on:click=move |_| month.set(current_month())>{t.this_month}</button>
            </div>
        </header>
        {move || match report.get() {
            None => view! { <Loading /> }.into_any(),
            Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
            Some(Ok(r)) => report_view(t, r, month, new_category, new_amount, amount_input, save).into_any(),
        }}
        <section class="card">
            <h2>{t.add_budget}</h2>
            <div class="form-grid">
                <label>
                    {t.field_category}
                    <CategoryPicker
                        label=t.field_category
                        value=new_category
                        on_change=Callback::new(move |v| new_category.set(v))
                        placeholder=t.choose_option
                        allowed=budgetable
                    />
                </label>
                <label>
                    {t.monthly_amount}
                    <input
                        type="text"
                        inputmode="decimal"
                        placeholder=t.number(0)
                        node_ref=amount_input
                        prop:value=move || new_amount.get()
                        on:input=move |ev| new_amount.set(event_target_value(&ev))
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" {
                                add();
                            }
                        }
                    />
                </label>
                <div class="wide buttons">
                    <button
                        class="primary"
                        prop:disabled=move || new_category.get().is_none() || new_amount.get().trim().is_empty()
                        on:click=move |_| add()
                    >
                        {t.save}
                    </button>
                    <span class="hint">{move || fill(t.applies_from, &[("month", &t.month_label(&month.get()))])}</span>
                </div>
            </div>
        </section>
    }
}

fn report_view(
    t: &'static Strings,
    r: BudgetReport,
    month: RwSignal<String>,
    new_category: RwSignal<Option<Uuid>>,
    new_amount: RwSignal<String>,
    amount_input: NodeRef<Input>,
    save: impl Fn(Uuid, i64, String, Option<i64>) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    // Opens the month's transactions of a category, or the uncategorised ones.
    let show = move |category_id: Option<Uuid>| {
        let month = month.get_untracked();
        ctx.show_transactions(TxPreset {
            category_id,
            uncategorised: category_id.is_none(),
            ..TxPreset::months(&month, &month)
        });
    };
    let left = r.total_budget_minor - r.total_spent_minor;
    let elapsed = r.elapsed.map(|e| fill(t.month_elapsed, &[("pct", &format!("{:.0}", e * 100.0))]));
    let average_months = r.average_months;

    let lines = if r.lines.is_empty() {
        view! { <p class="muted">{t.no_budgets}</p> }.into_any()
    } else {
        view! {
            <ul class="budget-list">
                {r.lines.into_iter().map(|line| view! { <BudgetRow t=t line=line month=month save=save /> }).collect_view()}
            </ul>
        }
            .into_any()
    };

    view! {
        <div class="tiles">
            <div class="tile">
                <div class="tile-label">{t.tile_budgeted}</div>
                <div class="tile-value">{t.money(r.total_budget_minor)}</div>
                <div class="tile-note">{elapsed}</div>
            </div>
            <div class="tile">
                <div class="tile-label">{t.tile_budget_spent}</div>
                <div class="tile-value">{t.money(r.total_spent_minor)}</div>
            </div>
            <div class="tile">
                <div class="tile-label">{t.tile_left}</div>
                <div class="tile-value" class:negative=left < 0>{t.money(left)}</div>
            </div>
        </div>
        <section class="card">{lines}</section>
        {(!r.unbudgeted.is_empty() || r.uncategorised_spent_minor > 0)
            .then(|| {
                view! {
                    <section class="card">
                        <h2>{t.without_budget}</h2>
                        <p class="muted">{fill(t.without_budget_sub, &[("n", &average_months)])}</p>
                        <table class="data">
                            <thead>
                                <tr>
                                    <th scope="col">{t.col_category}</th>
                                    <th scope="col" class="num">{t.col_spent}</th>
                                    <th scope="col" class="num">{t.col_usual}</th>
                                    <th scope="col"></th>
                                </tr>
                            </thead>
                            <tbody>
                                {r.unbudgeted
                                    .into_iter()
                                    .map(|u| {
                                        let (id, avg) = (u.category_id, u.average_minor);
                                        view! {
                                            <tr>
                                                <td>
                                                    <button
                                                        class="link"
                                                        title=t.see_transactions
                                                        on:click=move |_| show(Some(id))
                                                    >
                                                        {u.path}
                                                    </button>
                                                </td>
                                                <td class="num">{t.money(u.spent_minor)}</td>
                                                <td class="num muted">{t.money(u.average_minor)}</td>
                                                <td class="actions">
                                                    <button
                                                        class="ghost small"
                                                        on:click=move |_| {
                                                            new_category.set(Some(id));
                                                            new_amount.set(suggestion(avg));
                                                            // The form is further down the page.
                                                            if let Some(input) = amount_input.get_untracked() {
                                                                let _ = input.focus();
                                                                input.select();
                                                            }
                                                        }
                                                    >
                                                        {t.budget_this}
                                                    </button>
                                                </td>
                                            </tr>
                                        }
                                    })
                                    .collect_view()}
                            </tbody>
                        </table>
                        {(r.uncategorised_spent_minor > 0)
                            .then(|| {
                                view! {
                                    <p class="muted">
                                        <button class="link" title=t.see_transactions on:click=move |_| show(None)>
                                            {fill(
                                                t.uncategorised_spent,
                                                &[("amount", &t.money(r.uncategorised_spent_minor))],
                                            )}
                                        </button>
                                    </p>
                                }
                            })}
                    </section>
                }
            })}
    }
}

#[component]
fn BudgetRow(
    t: &'static Strings,
    line: BudgetLine,
    month: RwSignal<String>,
    save: impl Fn(Uuid, i64, String, Option<i64>) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let editing = RwSignal::new(false);
    let input = NodeRef::<Input>::new();
    Effect::new(move || {
        if editing.get()
            && let Some(input) = input.get()
        {
            let _ = input.focus();
            input.select();
        }
    });
    let amount = RwSignal::new(t.number(line.budget_minor));
    let id = line.category_id;
    let (class, icon, label) = status_parts(t, &line);
    let remaining = line.budget_minor - line.spent_minor;
    let name = line.path.rsplit(" > ").next().unwrap_or(&line.path).to_owned();

    let previous = line.budget_minor;
    let commit = move || {
        let text = amount.get_untracked();
        match parse_amount_input(&text).filter(|v| *v > 0) {
            Some(v) => {
                save(id, v, month.get_untracked(), None);
                editing.set(false);
            }
            None => ctx.error(fill(t.not_amount, &[("value", &text)])),
        }
    };

    view! {
        <li class="budget-row" style=format!("padding-left:{}px", line.depth * 20)>
            <div class="budget-head">
                <button
                    class="link budget-name"
                    title=format!("{} · {}", line.path, t.see_transactions)
                    on:click=move |_| {
                        let month = month.get_untracked();
                        ctx.show_transactions(TxPreset { category_id: Some(id), ..TxPreset::months(&month, &month) });
                    }
                >
                    {name.clone()}
                </button>
                <span class=format!("status-chip {class}")>
                    <span class="status-icon" aria-hidden="true">{icon}</span>
                    {label}
                </span>
                <span class="budget-figures">
                    {fill(t.spent_of, &[("spent", &t.money(line.spent_minor)), ("budget", &t.money(line.budget_minor))])}
                </span>
            </div>
            {meter(&line, class, name)}
            <div class="budget-foot">
                <span class:negative=remaining < 0>
                    {if remaining >= 0 {
                        fill(t.left_amount, &[("amount", &t.money(remaining))])
                    } else {
                        fill(t.over_amount, &[("amount", &t.money(-remaining))])
                    }}
                </span>
                {line.expected_minor.map(|e| view! { <span>{fill(t.expected_by_today, &[("amount", &t.money(e))])}</span> })}
                <span>{fill(t.usual_amount, &[("amount", &t.money(line.average_minor))])}</span>
                <span>{fill(t.since_month, &[("month", &t.month_label(&line.since))])}</span>
                <span class="budget-actions">
                    <Show
                        when=move || editing.get()
                        fallback=move || {
                            view! {
                                <button class="ghost small" on:click=move |_| editing.set(true)>{t.edit}</button>
                                <button class="ghost small" on:click=move |_| save(id, 0, month.get_untracked(), Some(previous))>
                                    {t.remove}
                                </button>
                            }
                        }
                    >
                        <input
                            class="amount-input"
                            type="text"
                            inputmode="decimal"
                            node_ref=input
                            prop:value=move || amount.get()
                            on:input=move |ev| amount.set(event_target_value(&ev))
                            on:keydown=move |ev| match ev.key().as_str() {
                                "Enter" => commit(),
                                "Escape" => editing.set(false),
                                _ => {}
                            }
                        />
                        <button class="primary small" on:click=move |_| commit()>{t.save}</button>
                        <button class="ghost small" on:click=move |_| editing.set(false)>{t.cancel}</button>
                    </Show>
                </span>
            </div>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_and_suggestions() {
        assert_eq!(shift_month("2026-12", 1), "2027-01");
        assert_eq!(shift_month("2026-01", -1), "2025-12");
        assert_eq!(suggestion(12_345), "130");
        assert_eq!(suggestion(0), "");
    }
}
