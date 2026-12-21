//! Pieces shared by several pages.

use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{SetCategory, Transaction};
use uuid::Uuid;

use crate::i18n::{Strings, fill};
use crate::{AppCtx, tauri};

/// Category picker over the category tree. Empty option = no category.
#[component]
pub fn CategorySelect(
    #[prop(into)] value: Signal<Option<Uuid>>,
    on_change: Callback<Option<Uuid>>,
    #[prop(optional, into)] placeholder: Option<String>,
) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let placeholder = placeholder.unwrap_or_else(|| ctx.t().none_option.into());
    view! {
        <select
            class="category-select"
            on:change=move |ev| on_change.run(Uuid::parse_str(&event_target_value(&ev)).ok())
        >
            <option value="" selected=move || value.get().is_none()>
                {placeholder}
            </option>
            {move || {
                let current = value.get();
                ctx.categories()
                    .into_iter()
                    .filter(|c| !c.archived || Some(c.id) == current)
                    .map(|c| {
                        let id = c.id;
                        let label = format!("{}{}", "\u{a0}\u{a0}\u{a0}\u{a0}".repeat(c.depth), c.name);
                        view! {
                            <option value=id.to_string() selected=move || value.get() == Some(id)>
                                {label}
                            </option>
                        }
                    })
                    .collect_view()
            }}
        </select>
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

/// One transaction with an editable category.
#[component]
pub fn TxRow(tx: Transaction) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let original = tx.category_id;
    let selected = RwSignal::new(original);
    let make_rule = RwSignal::new(false);
    let saving = RwSignal::new(false);
    let txn_id = tx.id;
    let can_rule = move || selected.get().is_some();

    let save = move |_| {
        let request = SetCategory {
            txn_id,
            category_id: selected.get_untracked(),
            create_rule: make_rule.get_untracked() && selected.get_untracked().is_some(),
        };
        saving.set(true);
        spawn_local(async move {
            match tauri::set_category(request).await {
                Ok(r) => {
                    let mut message = t.saved.to_owned();
                    if let Some(m) = &r.merchant {
                        message.push(' ');
                        message.push_str(&fill(t.merchant_remembered, &[("merchant", m)]));
                    }
                    if let Some(rule) = &r.rule {
                        message.push(' ');
                        message.push_str(&fill(t.rule_created, &[("rule", rule)]));
                    }
                    message.push(' ');
                    message.push_str(&t.summary_text(&r.summary));
                    ctx.notify(message);
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
            saving.set(false);
        });
    };

    let amount = amount_view(t, tx.amount_minor, Some(&tx.currency));
    view! {
        <tr>
            <td class="date">{tx.booking_date.format(t.format.date).to_string()}</td>
            <td class="account">{tx.account_name.clone()}</td>
            <td class="num">{amount}</td>
            <td class="desc">
                <div class="desc-main" title=tx.description.clone()>
                    {tx.description.clone()}
                </div>
                {tx.merchant.clone().map(|m| view! { <div class="merchant">{m}</div> })}
            </td>
            <td class="cat">
                <CategorySelect value=selected on_change=Callback::new(move |v| selected.set(v)) />
                <span class=format!("source source-{}", tx.source)>{t.source_label(&tx.source)}</span>
            </td>
            <td class="actions">
                <label class="rule-toggle" class:disabled=move || !can_rule() title=t.rule_toggle_title>
                    <input
                        type="checkbox"
                        prop:checked=move || make_rule.get()
                        prop:disabled=move || !can_rule()
                        on:change=move |ev| make_rule.set(event_target_checked(&ev))
                    />
                    {t.rule_toggle}
                </label>
                <button
                    class="primary small"
                    prop:disabled=move || selected.get() == original || saving.get()
                    on:click=save
                >
                    {move || if saving.get() { t.saving } else { t.save }}
                </button>
            </td>
        </tr>
    }
}

#[component]
pub fn TxTable(rows: Vec<Transaction>) -> impl IntoView {
    let t = expect_context::<AppCtx>().t();
    view! {
        <table class="data tx">
            <thead>
                <tr>
                    <th>{t.col_date}</th>
                    <th>{t.col_account}</th>
                    <th class="num">{t.col_amount}</th>
                    <th>{t.col_description}</th>
                    <th>{t.col_category}</th>
                    <th></th>
                </tr>
            </thead>
            <tbody>{rows.into_iter().map(|tx| view! { <TxRow tx=tx /> }).collect_view()}</tbody>
        </table>
    }
}
