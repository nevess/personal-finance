use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::TxQuery;

use crate::components::TxTable;
use crate::i18n::fill;
use crate::{AppCtx, tauri};

/// The review queue: everything without a category.
#[component]
pub fn ReviewPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let rows = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::list_transactions(TxQuery { uncategorised: true, limit: 500, ..Default::default() })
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
            None => view! { <p class="muted">{t.loading}</p> }.into_any(),
            Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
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
                    <p class="count">{fill(t.review_count, &[("n", &list.len()), ("out", &t.money(out))])}</p>
                    <TxTable rows=list />
                }
                    .into_any()
            }
        }}
    }
}
