use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{Account, AccountUpdate, DeleteAccount, NewAccount};

use crate::components::Loading;
use crate::i18n::fill;
use crate::{AppCtx, tauri};

#[component]
pub fn AccountsPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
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
                None => view! { <Loading /> }.into_any(),
                Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
                Some(Ok(list)) if list.is_empty() => view! { <p class="muted">{t.no_accounts}</p> }.into_any(),
                Some(Ok(list)) => {
                    view! {
                        <table class="data">
                            <thead>
                                <tr>
                                    <th scope="col">{t.col_name}</th>
                                    <th scope="col">{t.col_institution}</th>
                                    <th scope="col">{t.col_type}</th>
                                    <th scope="col">{t.col_currency}</th>
                                    <th scope="col" class="num">{t.nav_transactions}</th>
                                    <th scope="col"></th>
                                </tr>
                            </thead>
                            <tbody>{list.into_iter().map(|a| view! { <AccountRow account=a /> }).collect_view()}</tbody>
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
    }
}

const TYPES: [&str; 3] = ["current", "savings", "card"];

/// One account: shown, or being changed in place. Deleting takes two clicks.
#[component]
fn AccountRow(account: Account) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let id = account.id;
    let editing = RwSignal::new(false);
    let name = RwSignal::new(account.name.clone());
    let institution = RwSignal::new(account.institution.clone());
    let account_type = RwSignal::new(account.account_type.clone());
    let confirm_delete = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let in_use = account.transactions > 0;
    let shown = StoredValue::new(account.clone());

    let cancel = move || {
        shown.with_value(|a| {
            name.set(a.name.clone());
            institution.set(a.institution.clone());
            account_type.set(a.account_type.clone());
        });
        editing.set(false);
    };
    let save = move || {
        let update = AccountUpdate {
            id,
            name: name.get_untracked(),
            institution: institution.get_untracked(),
            account_type: account_type.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            match tauri::update_account(update).await {
                Ok(_) => {
                    ctx.notify(t.account_saved);
                    editing.try_set(false);
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
            busy.try_set(false);
        });
    };
    // An account with transactions goes with them, after its name is typed.
    let typed = RwSignal::new(String::new());
    let transactions = account.transactions;
    let delete = move |_| {
        if !confirm_delete.get_untracked() {
            typed.set(String::new());
            confirm_delete.set(true);
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match tauri::delete_account(DeleteAccount { id, with_transactions: in_use }).await {
                Ok(()) => {
                    ctx.notify(fill(t.account_deleted, &[("name", &shown.with_value(|a| a.name.clone()))]));
                    ctx.changed();
                }
                Err(e) => {
                    confirm_delete.try_set(false);
                    ctx.error(e);
                }
            }
            busy.try_set(false);
        });
    };
    let keys = move |ev: leptos::ev::KeyboardEvent| match ev.key().as_str() {
        "Enter" => save(),
        "Escape" => cancel(),
        _ => {}
    };
    let incomplete = move || name.get().trim().is_empty() || institution.get().trim().is_empty();

    view! {
        <tr>
            <Show
                when=move || editing.get()
                fallback=move || {
                    let a = shown.get_value();
                    view! {
                        <td>{a.name}</td>
                        <td>{a.institution}</td>
                        <td>{t.account_type_label(&a.account_type)}</td>
                    }
                }
            >
                <td>
                    <input
                        type="text"
                        aria-label=t.col_name
                        prop:value=move || name.get()
                        on:input=move |ev| name.set(event_target_value(&ev))
                        on:keydown=keys
                    />
                </td>
                <td>
                    <input
                        type="text"
                        aria-label=t.col_institution
                        prop:value=move || institution.get()
                        on:input=move |ev| institution.set(event_target_value(&ev))
                        on:keydown=keys
                    />
                </td>
                <td>
                    <select aria-label=t.col_type on:change=move |ev| account_type.set(event_target_value(&ev))>
                        {TYPES
                            .into_iter()
                            .map(|code| {
                                view! {
                                    <option value=code selected=move || account_type.get() == code>
                                        {t.account_type_label(code)}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                </td>
            </Show>
            <td>{account.currency.clone()}</td>
            <td class="num">{account.transactions}</td>
            <td class="actions">
                <Show
                    when=move || editing.get()
                    fallback=move || {
                        view! {
                            <button class="ghost small" on:click=move |_| editing.set(true)>{t.edit}</button>
                            <button
                                class="ghost small"
                                class:danger=move || confirm_delete.get() && !in_use
                                prop:disabled=move || busy.get() || (in_use && confirm_delete.get())
                                on:click=delete
                            >
                                {move || if confirm_delete.get() && !in_use { t.confirm_delete } else { t.delete }}
                            </button>
                        }
                    }
                >
                    <button class="primary small" prop:disabled=move || busy.get() || incomplete() on:click=move |_| save()>
                        {t.save}
                    </button>
                    <button class="ghost small" on:click=move |_| cancel()>{t.cancel}</button>
                </Show>
            </td>
        </tr>
        {move || {
            (in_use && confirm_delete.get())
                .then(|| {
                    let name = shown.with_value(|a| a.name.clone());
                    let matches = {
                        let name = name.clone();
                        move || typed.get().trim() == name
                    };
                    view! {
                        <tr class="confirm-row">
                            <td colspan="6">
                                <div class="banner error" role="alert">
                                    {fill(t.account_delete_warning, &[("n", &transactions), ("name", &name)])}
                                </div>
                                <div class="delete-row">
                                    <input
                                        type="text"
                                        aria-label=t.col_name
                                        prop:value=move || typed.get()
                                        on:input=move |ev| typed.set(event_target_value(&ev))
                                    />
                                    <button
                                        class="danger armed"
                                        prop:disabled=move || busy.get() || !matches()
                                        on:click=delete
                                    >
                                        {t.account_delete_confirm}
                                    </button>
                                    <button prop:disabled=move || busy.get() on:click=move |_| confirm_delete.set(false)>
                                        {t.cancel}
                                    </button>
                                </div>
                            </td>
                        </tr>
                    }
                })
        }}
    }
}
