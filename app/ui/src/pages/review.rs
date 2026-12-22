use std::collections::HashSet;

use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{CategoryChange, Transaction, TxQuery};

use crate::components::Loading;
use crate::components::{Sort, TxTable, apply_categories, tx_sort};
use crate::i18n::fill;
use crate::{AppCtx, Page, tauri};

/// The review queue: everything without a category.
#[component]
pub fn ReviewPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let sort = RwSignal::<Sort>::new(None);
    let selection = RwSignal::new(HashSet::new());
    let rows = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::list_transactions(TxQuery {
            uncategorised: true,
            limit: 500,
            sort: tx_sort(sort.get()),
            ..Default::default()
        })
    });
    // Whether there is anything at all, to tell "all done" from "not started".
    let any = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::list_transactions(TxQuery { limit: 1, ..Default::default() })
    });
    let busy = RwSignal::new(false);
    let recategorise = move |_| {
        busy.set(true);
        spawn_local(async move {
            match tauri::categorise_all().await {
                Ok(s) => {
                    ctx.notify(fill(t.rerun_done, &[("summary", &t.summary_text(&s))]));
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
            busy.set(false);
        });
    };

    view! {
        <header class="page-head">
            <div>
                <h1>{t.review_title}</h1>
                <p class="sub">{t.review_sub}</p>
            </div>
            <button on:click=recategorise prop:disabled=move || busy.get()>
                {t.rerun}
            </button>
        </header>
        {move || match rows.get() {
            None => view! { <Loading /> }.into_any(),
            Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
            Some(Ok(list)) if list.is_empty() && any.get().and_then(Result::ok).is_some_and(|l| l.is_empty()) => {
                view! {
                    <div class="empty">
                        <h2>{t.first_run_title}</h2>
                        <p>{t.first_run_text}</p>
                        <div class="buttons">
                            <button class="primary" on:click=move |_| ctx.page.set(Page::Import)>
                                {t.first_run_import}
                            </button>
                            <button on:click=move |_| ctx.page.set(Page::Bank)>{t.bank_connect_title}</button>
                        </div>
                    </div>
                }
                    .into_any()
            }
            Some(Ok(list)) if list.is_empty() => {
                view! {
                    <div class="empty">
                        <h2>{t.caught_up_title}</h2>
                        <p>{t.caught_up_text}</p>
                    </div>
                }
                    .into_any()
            }
            Some(Ok(list)) => {
                let out: i64 = list.iter().filter(|x| x.amount_minor < 0).map(|x| -x.amount_minor).sum();
                view! {
                    <section class="card">
                        <div class="list-head">
                            <p class="count">{fill(t.review_count, &[("n", &list.len()), ("out", &t.money(out))])}</p>
                            {accept_all(ctx, &list)}
                        </div>
                        <TxTable rows=list sort=sort selection=selection />
                    </section>
                }
                    .into_any()
            }
        }}
    }
}

/// A button that takes every suggestion on the page, when there are any.
fn accept_all(ctx: AppCtx, list: &[Transaction]) -> impl IntoView + use<> {
    let t = ctx.t();
    let suggested: Vec<CategoryChange> = list
        .iter()
        .filter_map(|tx| Some(CategoryChange { txn_id: tx.id, category_id: Some(tx.suggestion.as_ref()?.category_id) }))
        .collect();
    (!suggested.is_empty()).then(|| {
        let n = suggested.len();
        // They had no category, so that is what Undo goes back to.
        let undo: Vec<CategoryChange> =
            suggested.iter().map(|c| CategoryChange { txn_id: c.txn_id, category_id: None }).collect();
        view! {
            <button on:click=move |_| {
                apply_categories(ctx, suggested.clone(), undo.clone(), fill(t.suggestions_done, &[("n", &n)]))
            }>{fill(t.accept_suggestions, &[("n", &n)])}</button>
        }
    })
}
