use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{ImportedData, NewAccount};

use crate::i18n::fill;
use crate::{AppCtx, tauri};

#[component]
pub fn AccountsPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let info = LocalResource::new(tauri::app_info);
    let name = RwSignal::new(String::new());
    let institution = RwSignal::new(String::new());
    let account_type = RwSignal::new("current".to_string());
    let currency = RwSignal::new("EUR".to_string());

    let add = move |_| {
        let account = NewAccount {
            name: name.get_untracked(),
            institution: institution.get_untracked(),
            account_type: account_type.get_untracked(),
            currency: currency.get_untracked(),
        };
        spawn_local(async move {
            match tauri::create_account(account).await {
                Ok(a) => {
                    ctx.notify(fill(t.account_created, &[("name", &a.name)]));
                    name.set(String::new());
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
        });
    };

    view! {
        <header class="page-head">
            <div>
                <h1>{t.accounts_title}</h1>
                <p class="sub">{t.accounts_sub}</p>
            </div>
        </header>
        <section class="card">
            {move || match ctx.accounts.get() {
                None => view! { <p class="muted">{t.loading}</p> }.into_any(),
                Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
                Some(Ok(list)) if list.is_empty() => view! { <p class="muted">{t.no_accounts}</p> }.into_any(),
                Some(Ok(list)) => {
                    view! {
                        <table class="data">
                            <thead>
                                <tr>
                                    <th>{t.col_name}</th>
                                    <th>{t.col_institution}</th>
                                    <th>{t.col_type}</th>
                                    <th>{t.col_currency}</th>
                                </tr>
                            </thead>
                            <tbody>
                                {list
                                    .into_iter()
                                    .map(|a| {
                                        view! {
                                            <tr>
                                                <td>{a.name}</td>
                                                <td>{a.institution}</td>
                                                <td>{t.account_type_label(&a.account_type)}</td>
                                                <td>{a.currency}</td>
                                            </tr>
                                        }
                                    })
                                    .collect_view()}
                            </tbody>
                        </table>
                    }
                        .into_any()
                }
            }}
        </section>
        <section class="card">
            <h2>{t.new_account}</h2>
            <div class="form-grid">
                <label>
                    {t.col_name}
                    <input
                        type="text"
                        placeholder="Novo Banco - Ordem"
                        prop:value=move || name.get()
                        on:input=move |ev| name.set(event_target_value(&ev))
                    />
                </label>
                <label>
                    {t.col_institution}
                    <input
                        type="text"
                        placeholder="Novo Banco"
                        prop:value=move || institution.get()
                        on:input=move |ev| institution.set(event_target_value(&ev))
                    />
                </label>
                <label>
                    {t.col_type}
                    <select on:change=move |ev| account_type.set(event_target_value(&ev))>
                        {["current", "savings", "card"]
                            .into_iter()
                            .map(|code| view! { <option value=code>{t.account_type_label(code)}</option> })
                            .collect_view()}
                    </select>
                </label>
                <label>
                    {t.col_currency}
                    <input
                        type="text"
                        maxlength="3"
                        prop:value=move || currency.get()
                        on:input=move |ev| currency.set(event_target_value(&ev))
                    />
                </label>
            </div>
            <div class="buttons">
                <button
                    class="primary"
                    prop:disabled=move || name.get().trim().is_empty() || institution.get().trim().is_empty()
                    on:click=add
                >
                    {t.add_account}
                </button>
            </div>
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
