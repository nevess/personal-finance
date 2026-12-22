use std::collections::HashSet;
use std::time::Duration;

use chrono::NaiveDate;
use leptos::prelude::*;
use pf_api::TxQuery;
use uuid::Uuid;

use crate::AppCtx;
use crate::components::Loading;
use crate::components::{AccountSelect, DateInput, Sort, TxTable, tx_sort};
use crate::i18n::fill;
use crate::picker::CategoryPicker;
use crate::tauri;

/// How many transactions are fetched at first, and with each "show more".
const PAGE: u64 = 200;

/// All transactions, with filters; categories are editable in place.
#[component]
pub fn TransactionsPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let search = RwSignal::new(String::new());
    // What is in the search box; `search` follows once typing pauses.
    let typed = RwSignal::new(String::new());
    let type_search = move |text: String| {
        typed.set(text.clone());
        set_timeout(
            move || {
                if typed.try_get_untracked().as_ref() == Some(&text) {
                    search.set(text);
                }
            },
            Duration::from_millis(250),
        );
    };
    // A link from another page chooses the filters to start with, once.
    let preset = ctx.tx_preset.get_untracked().unwrap_or_default();
    ctx.tx_preset.set(None);
    let account = RwSignal::new(None::<Uuid>);
    // Set only by a link from the Rules page; shown as a chip to remove.
    let rule = RwSignal::new(preset.rule);
    let category = RwSignal::new(preset.category_id);
    let uncategorised = RwSignal::new(preset.uncategorised);
    let from = RwSignal::new(preset.from);
    let to = RwSignal::new(preset.to);
    let limit = RwSignal::new(PAGE);
    let sort = RwSignal::<Sort>::new(None);
    let selection = RwSignal::new(HashSet::new());

    let date = |s: String| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok();
    let rows = LocalResource::new(move || {
        ctx.data_version.track();
        let query = TxQuery {
            account_id: account.get(),
            from: date(from.get()),
            to: date(to.get()),
            category_id: category.get(),
            rule_id: rule.get().map(|(id, _)| id),
            uncategorised: uncategorised.get(),
            search: Some(search.get()).filter(|s| !s.trim().is_empty()),
            limit: limit.get(),
            sort: tx_sort(sort.get()),
        };
        tauri::list_transactions(query)
    });

    let clear = move |_| {
        typed.set(String::new());
        search.set(String::new());
        account.set(None);
        category.set(None);
        uncategorised.set(false);
        from.set(String::new());
        to.set(String::new());
        limit.set(PAGE);
        rule.set(None);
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
                aria-label=t.search_placeholder
                prop:value=move || typed.get()
                on:input=move |ev| type_search(event_target_value(&ev))
            />
            <AccountSelect value=account on_change=Callback::new(move |v| account.set(v)) placeholder=t.all_accounts />
            <div class="filter-category">
                <CategoryPicker
                    label=t.col_category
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
            <div class="filter-dates">
                <label class="inline">
                    {t.from}
                    <DateInput value=from label=t.from />
                </label>
                <label class="inline">
                    {t.to}
                    <DateInput value=to label=t.to />
                </label>
            </div>
            {move || {
                rule.get()
                    .map(|(_, name)| {
                        view! {
                            <span class="filter-chip">
                                {fill(t.filter_rule, &[("rule", &name)])}
                                <button
                                    class="ghost small"
                                    title=t.remove_filter
                                    aria-label=t.remove_filter
                                    on:click=move |_| rule.set(None)
                                >
                                    "✕"
                                </button>
                            </span>
                        }
                    })
            }}
            <button class="ghost" on:click=clear>
                {t.clear}
            </button>
        </div>
        {move || match rows.get() {
            None => view! { <Loading /> }.into_any(),
            Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
            Some(Ok(list)) if list.is_empty() => view! { <div class="empty"><p>{t.no_match}</p></div> }.into_any(),
            Some(Ok(list)) => {
                let out: i64 = list.iter().filter(|x| x.amount_minor < 0).map(|x| -x.amount_minor).sum();
                let inc: i64 = list.iter().filter(|x| x.amount_minor > 0).map(|x| x.amount_minor).sum();
                // A full page: there may be more.
                let more = list.len() as u64 >= limit.get_untracked();
                view! {
                    <section class="card">
                        <p class="count">
                            {fill(t.tx_count, &[("n", &list.len()), ("in", &t.money(inc)), ("out", &t.money(out))])}
                        </p>
                        <TxTable rows=list sort=sort selection=selection />
                        {more
                            .then(|| {
                                view! {
                                    <div class="buttons more">
                                        <button on:click=move |_| limit.update(|l| *l += PAGE)>
                                            {fill(t.show_more, &[("n", &PAGE)])}
                                        </button>
                                    </div>
                                }
                            })}
                    </section>
                }
                    .into_any()
            }
        }}
    }
}
