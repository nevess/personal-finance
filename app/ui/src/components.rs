//! Pieces shared by several pages.

use std::sync::Arc;

use leptos::html::Input;
use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{SetCategory, Transaction};
use uuid::Uuid;

use crate::i18n::{Strings, fill};
use crate::picker::CategoryPicker;
use crate::{AppCtx, Undo, tauri};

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

fn sorted(mut rows: Vec<Transaction>, sort: Sort) -> Vec<Transaction> {
    let Some((key, descending)) = sort else { return rows };
    let text = |s: &str| s.to_lowercase();
    // Stable, so rows that tie keep their newest-first order.
    rows.sort_by(|a, b| {
        let order = match key {
            SortKey::Date => a.booking_date.cmp(&b.booking_date),
            SortKey::Account => text(&a.account_name).cmp(&text(&b.account_name)),
            SortKey::Amount => a.amount_minor.cmp(&b.amount_minor),
            SortKey::Description => text(a.merchant.as_deref().unwrap_or(&a.description))
                .cmp(&text(b.merchant.as_deref().unwrap_or(&b.description))),
            // Uncategorised last when ascending.
            SortKey::Category => (a.category.is_none(), a.category.as_deref().map(text))
                .cmp(&(b.category.is_none(), b.category.as_deref().map(text))),
        };
        if descending { order.reverse() } else { order }
    });
    rows
}

/// The transactions, with headings that sort. `sort` belongs to the page, so
/// the order survives the reload after each change.
#[component]
pub fn TxTable(rows: Vec<Transaction>, sort: RwSignal<Sort>) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let body = move || {
        let rows = sorted(rows.clone(), sort.get());
        let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
        // The row that was to take the focus may have been categorised too.
        if ctx.focus_txn.get_untracked().is_some_and(|id| !ids.contains(&id)) {
            ctx.focus_txn.set(ids.first().copied());
        }
        rows.into_iter()
            .enumerate()
            .map(|(i, tx)| view! { <TxRow tx=tx next=ids.get(i + 1).copied() /> })
            .collect_view()
    };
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
    use chrono::NaiveDate;

    use super::*;

    fn tx(day: u32, amount: i64, merchant: Option<&str>, category: Option<&str>) -> Transaction {
        Transaction {
            id: Uuid::from_u128(day as u128),
            account_id: Uuid::nil(),
            account_name: "Conta".into(),
            booking_date: NaiveDate::from_ymd_opt(2026, 12, day).unwrap(),
            amount_minor: amount,
            currency: "EUR".into(),
            description: format!("COMPRA {day}"),
            operation_type: None,
            merchant: merchant.map(Into::into),
            category_id: None,
            category: category.map(Into::into),
            source: "none".into(),
        }
    }

    #[test]
    fn sorting_transactions() {
        let rows = vec![
            tx(20, -500, Some("pingo doce"), Some("Alimentação")),
            tx(19, -9000, Some("EDP"), None),
            tx(18, 100_000, None, Some("Rendimentos")),
        ];
        let days = |sort: Sort| sorted(rows.clone(), sort).iter().map(|t| t.id.as_u128()).collect::<Vec<_>>();
        assert_eq!(days(None), [20, 19, 18], "as they came");
        assert_eq!(days(Some((SortKey::Date, false))), [18, 19, 20]);
        assert_eq!(days(Some((SortKey::Amount, false))), [19, 20, 18], "biggest expense first");
        assert_eq!(days(Some((SortKey::Description, false))), [18, 19, 20], "COMPRA 18, EDP, pingo doce");
        assert_eq!(days(Some((SortKey::Category, false))), [20, 18, 19], "uncategorised last");

        // A heading orders by its column, then flips; dates start newest first.
        let first = next_sort(None, SortKey::Amount);
        assert_eq!(first, Some((SortKey::Amount, false)));
        assert_eq!(next_sort(first, SortKey::Amount), Some((SortKey::Amount, true)));
        assert_eq!(next_sort(first, SortKey::Date), Some((SortKey::Date, true)));
    }
}
