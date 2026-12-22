//! Settings: language, where the data lives, and starting over.

use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::ImportedData;

use crate::i18n::{Lang, fill};
use crate::{AppCtx, tauri};

#[component]
pub fn SettingsPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let lang = ctx.lang;
    let info = LocalResource::new(tauri::app_info);

    view! {
        <header class="page-head">
            <div>
                <h1>{t.settings_title}</h1>
                <p class="sub">{t.settings_sub}</p>
            </div>
        </header>
        <section class="card">
            <h2>{t.language}</h2>
            <select
                aria-label=t.language
                on:change=move |ev| {
                    if let Some(l) = Lang::from_code(&event_target_value(&ev)) {
                        lang.set(l);
                    }
                }
            >
                {Lang::ALL
                    .into_iter()
                    .map(|l| view! { <option value=l.code() selected=move || lang.get() == l>{l.native_name()}</option> })
                    .collect_view()}
            </select>
        </section>
        <section class="card muted-card">
            <h2>{t.database}</h2>
            {move || {
                info.get()
                    .and_then(Result::ok)
                    .map(|i| {
                        view! {
                            <dl class="facts">
                                <dt>{t.db_backend}</dt>
                                <dd>{i.backend}</dd>
                                <dt>{t.db_location}</dt>
                                <dd><code>{i.database}</code></dd>
                                <dt>{t.db_installation}</dt>
                                <dd><code>{i.instance_id}</code></dd>
                                <dt>{t.db_version}</dt>
                                <dd>{i.version}</dd>
                            </dl>
                        }
                    })
            }}
            <p class="muted">{t.db_postgres_hint}</p>
            <p class="muted">{t.log_hint}</p>
            <div class="buttons">
                <button on:click=move |_| {
                    spawn_local(async move {
                        if let Err(e) = tauri::open_log_folder().await {
                            ctx.error(e);
                        }
                    });
                }>{t.log_open}</button>
            </div>
        </section>
        <ClearCard database=Signal::derive(move || info.get().and_then(Result::ok).map(|i| i.database).unwrap_or_default()) />
    }
}

/// Deletes the imported transactions, after a warning and a typed word.
#[component]
fn ClearCard(database: Signal<String>) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    // What would be deleted, while the warning is open.
    let warning = RwSignal::new(None::<ImportedData>);
    let typed = RwSignal::new(String::new());
    let busy = RwSignal::new(false);

    let open = move |_| {
        spawn_local(async move {
            match tauri::imported_data().await {
                Ok(d) if d.transactions == 0 && d.imports == 0 => ctx.notify(t.clear_empty),
                Ok(d) => {
                    typed.set(String::new());
                    warning.set(Some(d));
                }
                Err(e) => ctx.error(e),
            }
        });
    };
    let clear = move |_| {
        busy.set(true);
        spawn_local(async move {
            match tauri::clear_imported_data().await {
                Ok(n) => {
                    ctx.notify(fill(t.clear_done, &[("n", &n)]));
                    warning.set(None);
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
            busy.set(false);
        });
    };
    // A sync finishing halfway would put transactions back.
    let blocked = move || busy.get() || ctx.syncing.get() || typed.get().trim() != t.clear_word;

    view! {
        <section class="card">
            <h2>{t.clear_title}</h2>
            <p class="muted">{t.clear_intro}</p>
            {move || match warning.get() {
                None => {
                    view! {
                        <div class="buttons">
                            <button class="danger" on:click=open>
                                {t.clear_open}
                            </button>
                        </div>
                    }
                        .into_any()
                }
                Some(d) => {
                    view! {
                        <div class="banner error" role="alert">
                            <strong>{t.clear_warning}</strong>
                            <ul>
                                <li>{fill(t.clear_transactions, &[("n", &d.transactions)])}</li>
                                <li>{fill(t.clear_manual, &[("n", &d.manual)])}</li>
                                <li>{fill(t.clear_imports, &[("n", &d.imports)])}</li>
                            </ul>
                        </div>
                        <p>{t.clear_kept}</p>
                        {(d.linked_accounts > 0)
                            .then(|| view! { <p>{fill(t.clear_linked, &[("n", &d.linked_accounts)])}</p> })}
                        <p>{t.clear_backup} " " <code class="wrap">{move || database.get()}</code></p>
                        <div class="form-grid">
                            <label class="wide">
                                {fill(t.clear_type, &[("word", &t.clear_word)])}
                                <input
                                    type="text"
                                    prop:value=move || typed.get()
                                    on:input=move |ev| typed.set(event_target_value(&ev))
                                />
                            </label>
                        </div>
                        <div class="buttons">
                            <button class="danger armed" prop:disabled=blocked on:click=clear>
                                {move || if busy.get() { t.working } else { t.clear_confirm }}
                            </button>
                            <button prop:disabled=move || busy.get() on:click=move |_| warning.set(None)>
                                {t.cancel}
                            </button>
                        </div>
                    }
                        .into_any()
                }
            }}
        </section>
    }
}
