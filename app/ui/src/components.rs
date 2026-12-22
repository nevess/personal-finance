//! Pieces shared by several pages.

use std::sync::Arc;

use chrono::{Datelike, NaiveDate};
use leptos::html::Input;
use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{SetCategory, Transaction, TxSort};
use uuid::Uuid;
use wasm_bindgen::JsCast;

use crate::i18n::{Strings, fill};
use crate::picker::CategoryPicker;
use crate::{AppCtx, Undo, tauri};

/// Stands in for content on its way: a few grey lines of about its shape, so
/// the page doesn't jump when it arrives. Quick loads never show it.
#[component]
pub fn Loading() -> impl IntoView {
    let t = expect_context::<AppCtx>().t();
    view! {
        <div class="skeleton" role="status" aria-label=t.loading>
            {[92, 78, 85]
                .into_iter()
                .map(|width| view! { <span class="skeleton-line" style=format!("width:{width}%")></span> })
                .collect_view()}
        </div>
    }
}

/// Reads a date as people type it: the app's own format first, then a few
/// close relatives. Two-digit years are this century's.
pub fn parse_date(text: &str, format: &str) -> Option<NaiveDate> {
    let text = text.trim().replace(['.', '-', ' '], "/");
    let short = format.replace("%Y", "%y");
    [format, "%Y/%m/%d", short.as_str()]
        .into_iter()
        .filter_map(|f| NaiveDate::parse_from_str(&text, f).ok())
        // "%Y" also reads "26" as the year 26.
        .find(|date| (1900..=2200).contains(&date.year()))
}

/// A date typed the way the app prints it, with the calendar one button
/// away. `value` holds "YYYY-MM-DD", or nothing.
#[component]
pub fn DateInput(value: RwSignal<String>, #[prop(into)] label: String) -> impl IntoView {
    let t = expect_context::<AppCtx>().t();
    let calendar = NodeRef::<Input>::new();
    let invalid = RwSignal::new(false);
    let shown = move || {
        NaiveDate::parse_from_str(&value.get(), "%Y-%m-%d")
            .map(|date| date.format(t.format.date).to_string())
            .unwrap_or_default()
    };
    let typed = move |text: String| {
        if text.trim().is_empty() {
            invalid.set(false);
            value.set(String::new());
        } else if let Some(date) = parse_date(&text, t.format.date) {
            invalid.set(false);
            value.set(date.format("%Y-%m-%d").to_string());
        } else {
            invalid.set(true);
        }
    };
    let open_calendar = move |_| {
        let Some(input) = calendar.get_untracked() else { return };
        let show =
            js_sys::Reflect::get(&input, &"showPicker".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
        if let Some(show) = show {
            let _ = show.call0(&input);
        }
    };
    view! {
        <span class="date-input" class:invalid=move || invalid.get()>
            <input
                type="text"
                inputmode="numeric"
                autocomplete="off"
                aria-label=label
                aria-invalid=move || invalid.get().to_string()
                placeholder=t.date_placeholder
                prop:value=shown
                on:change=move |ev| typed(event_target_value(&ev))
            />
            <button type="button" class="ghost calendar" title=t.pick_date aria-label=t.pick_date on:click=open_calendar>
                <svg class="icon" viewBox="0 0 16 16" aria-hidden="true">
                    <rect x="2" y="3" width="12" height="11" rx="1.5" />
                    <path d="M2 6.5h12M5.5 1.5v3M10.5 1.5v3" />
                </svg>
            </button>
            // The browser's own calendar, opened by the button; never shown as a field.
            <input
                type="date"
                class="native-date"
                tabindex="-1"
                aria-hidden="true"
                node_ref=calendar
                prop:value=move || value.get()
                on:change=move |ev| {
                    invalid.set(false);
                    value.set(event_target_value(&ev));
                }
            />
        </span>
    }
}

/// The year and month of "YYYY-MM"; this month when it isn't one.
fn year_month(value: &str) -> (i32, u32) {
    let parsed = value.split_once('-').and_then(|(y, m)| Some((y.parse().ok()?, m.parse().ok()?)));
    parsed.filter(|(_, m)| (1..=12).contains(m)).unwrap_or_else(|| {
        let now = js_sys::Date::new_0();
        (now.get_full_year() as i32, now.get_month() + 1)
    })
}

/// A month ("YYYY-MM") chosen with the app's own month names, whatever
/// language the system is in.
#[component]
pub fn MonthInput(value: RwSignal<String>, #[prop(into)] label: String) -> impl IntoView {
    let t = expect_context::<AppCtx>().t();
    let this_year = js_sys::Date::new_0().get_full_year() as i32;
    let set = move |year: i32, month: u32| value.set(format!("{year:04}-{month:02}"));
    let months = t
        .format
        .months_short
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let month = i as u32 + 1;
            view! {
                <option value=month.to_string() selected=move || year_month(&value.get()).1 == month>
                    {name}
                </option>
            }
        })
        .collect_view();
    // Ten years back, one ahead, and the chosen one if it is further away.
    let years = move || {
        let chosen = year_month(&value.get()).0;
        let mut years: Vec<i32> = (this_year - 10..=this_year + 1).collect();
        if !years.contains(&chosen) {
            years.push(chosen);
            years.sort();
        }
        years
            .into_iter()
            .map(|year| view! { <option value=year.to_string() selected=year == chosen>{year}</option> })
            .collect_view()
    };
    view! {
        <span class="month-input">
            <select
                aria-label=label
                on:change=move |ev| {
                    if let Ok(month) = event_target_value(&ev).parse() {
                        set(year_month(&value.get_untracked()).0, month);
                    }
                }
            >
                {months}
            </select>
            <select
                aria-label=t.year
                on:change=move |ev| {
                    if let Ok(year) = event_target_value(&ev).parse() {
                        set(year, year_month(&value.get_untracked()).1);
                    }
                }
            >
                {years}
            </select>
        </span>
    }
}

/// Account picker. Empty option only when `placeholder` is given.
#[component]
pub fn AccountSelect(
    #[prop(into)] value: Signal<Option<Uuid>>,
    on_change: Callback<Option<Uuid>>,
    #[prop(optional, into)] placeholder: Option<String>,
) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    view! {
        <select on:change=move |ev| on_change.run(Uuid::parse_str(&event_target_value(&ev)).ok())>
            {placeholder.map(|p| view! { <option value="" selected=move || value.get().is_none()>{p}</option> })}
            {move || {
                ctx.accounts()
                    .into_iter()
                    .map(|a| {
                        let id = a.id;
                        view! { <option value=id.to_string() selected=move || value.get() == Some(id)>{a.name}</option> }
                    })
                    .collect_view()
            }}
        </select>
    }
}

/// A signed amount in the language's format (non-EUR currencies get their code).
pub fn amount_view(t: &Strings, minor: i64, currency: Option<&str>) -> impl IntoView + use<> {
    let class = if minor < 0 { "amount neg" } else { "amount pos" };
    let text = match currency {
        Some(c) if c != "EUR" => format!("{} {c}", t.number(minor)),
        _ => t.money(minor),
    };
    view! { <span class=class>{text}</span> }
}

/// Puts a transaction's category back. The row that offered it is gone by
/// the time this runs, so it only uses app-wide state.
fn undo_category(ctx: AppCtx, txn_id: Uuid, category_id: Option<Uuid>) -> Undo {
    Arc::new(move || {
        spawn_local(async move {
            let request = SetCategory { txn_id, category_id, create_rule: false };
            match tauri::set_category(request).await {
                Ok(_) => {
                    ctx.notify(ctx.t().undone);
                    ctx.focus_txn.set(Some(txn_id));
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
        });
    })
}

/// One transaction. Picking a category saves it at once; the notice offers
/// "Undo", and the next row's picker takes the focus.
#[component]
pub fn TxRow(tx: Transaction, #[prop(optional_no_strip)] next: Option<Uuid>) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let original = tx.category_id;
    // Undoing gives an automatic choice back to the rules.
    let undo_to = if tx.source == "manual" { original } else { None };
    let selected = RwSignal::new(original);
    let make_rule = RwSignal::new(false);
    let saving = RwSignal::new(false);
    let txn_id = tx.id;
    let picker = NodeRef::<Input>::new();

    Effect::new(move || {
        if let Some(element) = picker.get()
            && ctx.focus_txn.get_untracked() == Some(txn_id)
        {
            let _ = element.focus();
            ctx.focus_txn.set(None);
        }
    });

    let commit = move || {
        let (Some(category_id), Some(false)) = (selected.try_get_untracked(), saving.try_get_untracked()) else {
            return;
        };
        if category_id == original {
            return;
        }
        let request =
            SetCategory { txn_id, category_id, create_rule: make_rule.get_untracked() && category_id.is_some() };
        let name = ctx
            .categories
            .get_untracked()
            .and_then(Result::ok)
            .and_then(|all| all.into_iter().find(|c| Some(c.id) == category_id))
            .map(|c| c.path);
        saving.set(true);
        spawn_local(async move {
            match tauri::set_category(request).await {
                Ok(r) => {
                    let mut message = match &name {
                        Some(name) => fill(t.categorised_as, &[("category", name)]),
                        None => t.category_cleared.to_owned(),
                    };
                    if r.summary.changed > 0 {
                        message.push(' ');
                        message.push_str(&fill(t.similar_followed, &[("n", &r.summary.changed)]));
                    }
                    match &r.rule {
                        // The rule stays, so there is nothing simple to undo.
                        Some(rule) => {
                            message.push(' ');
                            message.push_str(&fill(t.rule_created, &[("rule", rule)]));
                            ctx.notify(message);
                        }
                        None => ctx.notify_undo(message, undo_category(ctx, txn_id, undo_to)),
                    }
                    ctx.focus_txn.set(next.or(Some(txn_id)));
                    ctx.changed();
                }
                Err(e) => {
                    selected.try_set(original);
                    ctx.error(e);
                }
            }
            saving.try_set(false);
        });
    };

    let source = t.source_label(&tx.source);
    let status = move || {
        if saving.get() { t.saving } else { source }
    };

    let amount = amount_view(t, tx.amount_minor, Some(&tx.currency));
    // The merchant's name leads when there is one; the bank's own text follows.
    let (main, detail) = match tx.merchant.clone() {
        Some(merchant) => (merchant, Some(tx.description.clone())),
        None => (tx.description.clone(), None),
    };
    view! {
        <tr>
            <td class="date">{tx.booking_date.format(t.format.date).to_string()}</td>
            <td class="account">{tx.account_name.clone()}</td>
            <td class="num">{amount}</td>
            <td class="desc" title=tx.description.clone()>
                <div class="desc-main">{main}</div>
                {detail.map(|d| view! { <div class="desc-detail">{d}</div> })}
            </td>
            <td class="cat">
                <CategoryPicker
                    value=selected
                    on_change=Callback::new(move |v| {
                        selected.set(v);
                        commit();
                    })
                    label=t.col_category
                    node_ref=picker
                />
                <div class="cat-meta">
                    <span class="source">{status}</span>
                    <label class="rule-toggle" title=t.rule_toggle_title>
                        <input
                            type="checkbox"
                            prop:checked=move || make_rule.get()
                            on:change=move |ev| make_rule.set(event_target_checked(&ev))
                        />
                        {t.rule_toggle}
                    </label>
                </div>
            </td>
        </tr>
    }
}

/// A column the transaction tables can be ordered by.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortKey {
    Date,
    Account,
    Amount,
    Description,
    Category,
}

/// The column and whether it is descending; `None` keeps the order the rows
/// came in (newest first).
pub type Sort = Option<(SortKey, bool)>;

/// What a click on a column's heading does: order by it, then flip.
fn next_sort(current: Sort, key: SortKey) -> Sort {
    match current {
        Some((k, descending)) if k == key => Some((key, !descending)),
        // Dates start with the newest; the rest ascend (biggest expense first).
        _ => Some((key, key == SortKey::Date)),
    }
}

/// The order as the backend takes it: it sorts everything, not just the
/// rows on screen.
pub fn tx_sort(sort: Sort) -> Option<TxSort> {
    sort.map(|(key, descending)| {
        let key = match key {
            SortKey::Date => "date",
            SortKey::Account => "account",
            SortKey::Amount => "amount",
            SortKey::Description => "description",
            SortKey::Category => "category",
        };
        TxSort { key: key.to_owned(), descending }
    })
}

/// The transactions, in the order they came, with headings that set `sort`.
/// The page puts it in its query, so the backend orders all of them.
#[component]
pub fn TxTable(rows: Vec<Transaction>, sort: RwSignal<Sort>) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    // The row that was to take the focus may have been categorised too.
    if ctx.focus_txn.get_untracked().is_some_and(|id| !ids.contains(&id)) {
        ctx.focus_txn.set(ids.first().copied());
    }
    let body = rows
        .into_iter()
        .enumerate()
        .map(|(i, tx)| view! { <TxRow tx=tx next=ids.get(i + 1).copied() /> })
        .collect_view();
    let heading = move |key: SortKey, label: &'static str, class: &'static str| {
        let direction = move || sort.get().filter(|(k, _)| *k == key).map(|(_, descending)| descending);
        view! {
            <th
                scope="col"
                class=class
                aria-sort=move || match direction() {
                    Some(true) => "descending",
                    Some(false) => "ascending",
                    None => "none",
                }
            >
                <button class="link sort" on:click=move |_| sort.update(|s| *s = next_sort(*s, key))>
                    {label}
                    <span class="sort-mark" aria-hidden="true">
                        {move || match direction() {
                            Some(true) => "▼",
                            Some(false) => "▲",
                            None => "",
                        }}
                    </span>
                </button>
            </th>
        }
    };
    view! {
        <table class="data tx">
            <thead>
                <tr>
                    {heading(SortKey::Date, t.col_date, "")}
                    {heading(SortKey::Account, t.col_account, "")}
                    {heading(SortKey::Amount, t.col_amount, "num")}
                    {heading(SortKey::Description, t.col_description, "")}
                    {heading(SortKey::Category, t.col_category, "")}
                </tr>
            </thead>
            <tbody>{body}</tbody>
        </table>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_as_typed() {
        let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d);
        let read = |text| parse_date(text, "%d/%m/%Y");
        assert_eq!(read("21/12/2026"), day(2026, 12, 21));
        assert_eq!(read(" 1/2/2026 "), day(2026, 2, 1));
        assert_eq!(read("21-12-2026"), day(2026, 12, 21));
        assert_eq!(read("21.12.26"), day(2026, 12, 21), "two-digit year");
        assert_eq!(read("2026-12-21"), day(2026, 12, 21), "as the bank files write it");
        assert_eq!(read("31/02/2026"), None);
        assert_eq!(read("tomorrow"), None);
    }

    #[test]
    fn sorting_transactions() {
        // A heading orders by its column, then flips; dates start newest first.
        let first = next_sort(None, SortKey::Amount);
        assert_eq!(first, Some((SortKey::Amount, false)));
        assert_eq!(next_sort(first, SortKey::Amount), Some((SortKey::Amount, true)));
        assert_eq!(next_sort(first, SortKey::Date), Some((SortKey::Date, true)));

        // What the backend is asked for.
        assert_eq!(tx_sort(None), None);
        assert_eq!(tx_sort(first), Some(TxSort { key: "amount".into(), descending: false }));
    }
}
