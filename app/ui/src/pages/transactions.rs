use chrono::NaiveDate;
use leptos::prelude::*;
use pf_api::TxQuery;
use uuid::Uuid;

use crate::AppCtx;
use crate::components::{AccountSelect, CategorySelect, TxTable};
use crate::i18n::fill;
use crate::tauri;

/// All transactions, with filters; categories are editable in place.
#[component]
pub fn TransactionsPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let search = RwSignal::new(String::new());
    let account = RwSignal::new(None::<Uuid>);
    let category = RwSignal::new(None::<Uuid>);
    let uncategorised = RwSignal::new(false);
    let from = RwSignal::new(String::new());
    let to = RwSignal::new(String::new());
    let limit = RwSignal::new(200u64);

    let date = |s: String| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok();
    let rows = LocalResource::new(move || {
        ctx.data_version.track();
        let query = TxQuery {
            account_id: account.get(),
            from: date(from.get()),
            to: date(to.get()),
            category_id: category.get(),
            uncategorised: uncategorised.get(),
            search: Some(search.get()).filter(|s| !s.trim().is_empty()),
            limit: limit.get(),
        };
        tauri::list_transactions(query)
    });

    let clear = move |_| {
        search.set(String::new());
        account.set(None);
        category.set(None);
        uncategorised.set(false);
        from.set(String::new());
        to.set(String::new());
    };

    view! {
        <header class="page-head">
            <div>
                <h1>{t.tx_title}</h1>
                <p class="sub">{t.tx_sub}</p>
            </div>
        </header>
        <div class="filters">
            <input
                type="search"
                placeholder=t.search_placeholder
                prop:value=move || search.get()
                on:change=move |ev| search.set(event_target_value(&ev))
            />
            <AccountSelect value=account on_change=Callback::new(move |v| account.set(v)) placeholder=t.all_accounts />
            <div class="filter-category">
                <CategorySelect
                    value=category
                    on_change=Callback::new(move |v| {
                        category.set(v);
                        if v.is_some() {
                            uncategorised.set(false);
                        }
                    })
                    placeholder=t.all_categories
                />
                <label class="check">
                    <input
                        type="checkbox"
                        prop:checked=move || uncategorised.get()
                        on:change=move |ev| {
                            let on = event_target_checked(&ev);
                            uncategorised.set(on);
                            if on {
                                category.set(None);
                            }
                        }
                    />
                    {t.uncategorised_only}
                </label>
            </div>
            <label class="inline">
                {t.from}
                <input type="date" prop:value=move || from.get() on:change=move |ev| from.set(event_target_value(&ev)) />
            </label>
            <label class="inline">
                {t.to}
                <input type="date" prop:value=move || to.get() on:change=move |ev| to.set(event_target_value(&ev)) />
            </label>
            <select on:change=move |ev| limit.set(event_target_value(&ev).parse().unwrap_or(200))>
                {[100u64, 200, 500, 2000]
                    .into_iter()
                    .map(|n| {
                        view! {
                            <option value=n.to_string() selected=move || limit.get() == n>
                                {fill(t.show_n, &[("n", &n)])}
                            </option>
                        }
                    })
                    .collect_view()}
            </select>
            <button class="ghost" on:click=clear>
                {t.clear}
            </button>
        </div>
        {move || match rows.get() {
            None => view! { <p class="muted">{t.loading}</p> }.into_any(),
            Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
            Some(Ok(list)) if list.is_empty() => view! { <div class="empty"><p>{t.no_match}</p></div> }.into_any(),
            Some(Ok(list)) => {
                let out: i64 = list.iter().filter(|x| x.amount_minor < 0).map(|x| -x.amount_minor).sum();
                let inc: i64 = list.iter().filter(|x| x.amount_minor > 0).map(|x| x.amount_minor).sum();
                view! {
                    <p class="count">
                        {fill(t.tx_count, &[("n", &list.len()), ("in", &t.money(inc)), ("out", &t.money(out))])}
                    </p>
                    <TxTable rows=list />
                }
                    .into_any()
            }
        }}
    }
}
