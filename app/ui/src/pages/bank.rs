//! Automatic bank sync: connections, account links and setup.

use chrono::NaiveDate;
use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{BankAccount, BankConnection, BankSettings, ConnectBank, LinkBankAccount};
use uuid::Uuid;

use crate::components::{AccountSelect, DateInput, Loading};
use crate::i18n::fill;
use crate::{AppCtx, sync_banks, tauri};

/// Only Portuguese banks here; the CLI can connect others.
const COUNTRY: &str = "PT";

#[component]
pub fn BankPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    // The consent page's address, while waiting for the user to come back.
    let consent = RwSignal::new(None::<String>);
    let configured = Memo::new(move |_| ctx.bank.get().and_then(Result::ok).is_some_and(|s| s.configured));
    let has_links = move || {
        let status = ctx.bank.get().and_then(Result::ok);
        status.is_some_and(|s| s.connections.iter().any(|c| c.accounts.iter().any(|a| a.account_id.is_some())))
    };

    view! {
        <header class="page-head">
            <div>
                <h1>{t.nav_bank}</h1>
                <p class="sub">{t.bank_sub}</p>
            </div>
            <button
                class="primary"
                prop:disabled=move || !configured.get() || !has_links() || ctx.syncing.get()
                on:click=move |_| sync_banks(ctx, true)
            >
                {move || if ctx.syncing.get() { t.bank_syncing } else { t.bank_sync_now }}
            </button>
        </header>
        {move || match ctx.bank.get() {
            None => view! { <Loading /> }.into_any(),
            Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
            Some(Ok(status)) => {
                status
                    .connections
                    .into_iter()
                    .map(|c| view! { <ConnectionCard connection=c configured consent /> })
                    .collect_view()
                    .into_any()
            }
        }}
        {move || consent.get().map(|url| view! { <FinishCard url consent /> })}
        {move || configured.get().then(|| view! { <ConnectCard consent /> })}
        <SettingsCard />
    }
}

fn connect(ctx: AppCtx, request: ConnectBank, consent: RwSignal<Option<String>>, busy: RwSignal<bool>) {
    busy.set(true);
    spawn_local(async move {
        match tauri::connect_bank(request).await {
            Ok(url) => consent.set(Some(url)),
            Err(e) => ctx.error(e),
        }
        busy.set(false);
    });
}

#[component]
fn ConnectionCard(
    connection: BankConnection,
    configured: Memo<bool>,
    consent: RwSignal<Option<String>>,
) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let id = connection.id;
    let busy = RwSignal::new(false);
    let confirming = RwSignal::new(false);
    let until = connection.valid_until.map(|d| d.format(t.format.date).to_string()).unwrap_or_default();
    let status = if connection.active {
        view! { <p class="muted">{fill(t.bank_valid_until, &[("date", &until)])}</p> }.into_any()
    } else {
        view! { <p class="error-text">{t.bank_access_ended}</p> }.into_any()
    };
    let disconnect = move |_| {
        busy.set(true);
        spawn_local(async move {
            match tauri::disconnect_bank(id).await {
                Ok(true) => ctx.notify(t.bank_disconnected),
                Ok(false) => ctx.error(t.bank_not_revoked),
                Err(e) => ctx.error(e),
            }
            busy.set(false);
            ctx.changed();
        });
    };
    let accounts = connection.accounts;
    view! {
        <section class="card">
            <div class="card-head">
                <h2>{connection.bank}</h2>
                <div class="buttons">
                    <button
                        class:primary=!connection.active
                        prop:disabled=move || busy.get() || !configured.get()
                        on:click=move |_| connect(ctx, ConnectBank::Renew { id }, consent, busy)
                    >
                        {t.bank_renew}
                    </button>
                    <button on:click=move |_| confirming.update(|c| *c = !*c)>{t.bank_disconnect}</button>
                </div>
            </div>
            {status}
            {move || {
                confirming
                    .get()
                    .then(|| {
                        view! {
                            <div class="card notice">
                                <p>{t.bank_disconnect_text}</p>
                                <div class="buttons">
                                    <button class="danger armed" prop:disabled=move || busy.get() on:click=disconnect>
                                        {t.bank_disconnect}
                                    </button>
                                    <button on:click=move |_| confirming.set(false)>{t.cancel}</button>
                                </div>
                            </div>
                        }
                    })
            }}
            {if accounts.is_empty() {
                view! { <p class="muted">{t.bank_no_accounts}</p> }.into_any()
            } else {
                view! {
                    <table class="data">
                        <thead>
                            <tr>
                                <th scope="col">{t.bank_col_account}</th>
                                <th scope="col">{t.bank_col_link}</th>
                                <th scope="col">{t.bank_col_last}</th>
                            </tr>
                        </thead>
                        <tbody>
                            {accounts.into_iter().map(|a| view! { <AccountRow account=a /> }).collect_view()}
                        </tbody>
                    </table>
                }
                    .into_any()
            }}
        </section>
    }
}

#[component]
fn AccountRow(account: BankAccount) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let id = account.id;
    let linked_to = account.account_id;
    let current_start = account.start_date;
    // What the picker shows: the choice, while its start date is being asked.
    let chosen = RwSignal::new(linked_to);
    let asking = RwSignal::new(false);
    let start = RwSignal::new(String::new());
    let start_invalid = RwSignal::new(false);
    let ask = move || {
        start.set(current_start.map(|d| d.to_string()).unwrap_or_default());
        start_invalid.set(false);
        asking.set(true);
    };
    let link = move |account_id: Option<Uuid>, start_date: Option<NaiveDate>| {
        asking.set(false);
        spawn_local(async move {
            let request = LinkBankAccount { bank_account_id: id, account_id, start_date };
            let linked = tauri::link_bank_account(request).await;
            // Also after an error, so the picker goes back to what is stored.
            ctx.changed();
            match linked {
                Ok(()) if account_id.is_some() => sync_banks(ctx, false),
                Ok(()) => {}
                Err(e) => ctx.error(e),
            }
        });
    };
    // Nothing is linked, and so nothing fetched, until the date is confirmed.
    let choose = move |account_id: Option<Uuid>| {
        chosen.set(account_id);
        if account_id.is_none() {
            link(None, None);
        } else if account_id == linked_to {
            asking.set(false);
        } else {
            ask();
        }
    };
    let cancel = move |_| {
        chosen.set(linked_to);
        asking.set(false);
    };
    let last = match account.last_synced_at {
        Some(at) => at.format(&format!("{} %H:%M", t.format.date)).to_string(),
        None => t.bank_never.to_owned(),
    };
    // A card's name is usually just the holder's, so its number goes first.
    let (title, detail) = match (account.is_card, account.iban_masked) {
        (true, Some(number)) => (number, account.name),
        (_, number) => (account.name, number.unwrap_or_default()),
    };
    view! {
        <tr>
            <td>
                {account.is_card.then(|| view! { <span class="tag">{t.type_card}</span> })}
                {title} " " <span class="muted">{detail} " " {account.currency}</span>
                {account.is_card.then(|| view! { <div class="muted small-text">{t.bank_card_hint}</div> })}
                {(!account.shared).then(|| view! { <div class="error-text">{t.bank_not_shared}</div> })}
            </td>
            <td>
                <AccountSelect
                    value=chosen
                    on_change=Callback::new(choose)
                    placeholder=t.bank_not_linked
                />
                {move || {
                    if asking.get() {
                        view! {
                            <div class="start-date">
                                <span class="small-text">{t.start_date}</span>
                                <DateInput value=start label=t.start_date invalid=start_invalid />
                                <span class="hint">{t.bank_start_hint}</span>
                                <div class="buttons">
                                    <button
                                        class="primary small"
                                        prop:disabled=move || start_invalid.get()
                                        on:click=move |_| link(chosen.get_untracked(), start.get_untracked().parse().ok())
                                    >
                                        {move || if chosen.get() == linked_to { t.save } else { t.bank_start_confirm }}
                                    </button>
                                    <button class="small" on:click=cancel>{t.cancel}</button>
                                </div>
                            </div>
                        }
                            .into_any()
                    } else if linked_to.is_some() {
                        let since = match current_start {
                            Some(date) => fill(t.bank_since, &[("date", &date.format(t.format.date))]),
                            None => t.bank_since_all.to_owned(),
                        };
                        view! {
                            <div class="muted small-text">
                                {since} " "
                                <button class="link small-text" on:click=move |_| ask()>{t.bank_start_change}</button>
                            </div>
                        }
                            .into_any()
                    } else {
                        ().into_any()
                    }
                }}
            </td>
            <td>
                {last}
                {account
                    .last_error
                    .map(|e| {
                        // What to do about it; the bank's own words stay in the tooltip.
                        let ended = ["EXPIRED_SESSION", "REVOKED_SESSION", "CLOSED_SESSION", "SESSION_DOES_NOT_EXIST"]
                            .iter()
                            .any(|code| e.contains(code));
                        let text = if ended { t.bank_error_ended.to_owned() } else { e.clone() };
                        view! { <div class="error-text" title=e>{text}</div> }
                    })}
            </td>
        </tr>
    }
}

/// Second half of connecting: the address the bank sent the browser to.
#[component]
fn FinishCard(url: String, consent: RwSignal<Option<String>>) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let address = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let finish = move |_| {
        busy.set(true);
        spawn_local(async move {
            match tauri::finish_bank_connection(address.get_untracked()).await {
                Ok(()) => {
                    ctx.notify(t.bank_connected);
                    consent.set(None);
                    ctx.changed();
                    // A renewed connection already has links.
                    sync_banks(ctx, false);
                }
                Err(e) => {
                    ctx.error(e);
                    busy.set(false);
                }
            }
        });
    };
    view! {
        <section class="card notice">
            <h2>{t.bank_finish_title}</h2>
            <p>{t.bank_finish_text}</p>
            <p class="muted">{t.bank_finish_url} <br /> <code class="wrap">{url.clone()}</code></p>
            <div class="buttons link-buttons">
                <button
                    class="small"
                    on:click={
                        let url = url.clone();
                        move |_| {
                            let url = url.clone();
                            spawn_local(async move {
                                if let Err(e) = tauri::open_link(url).await {
                                    ctx.error(e);
                                }
                            });
                        }
                    }
                >
                    {t.bank_open_again}
                </button>
                <button
                    class="small"
                    on:click=move |_| {
                        if tauri::copy_text(&url) {
                            ctx.notify(t.link_copied);
                        }
                    }
                >
                    {t.copy_link}
                </button>
            </div>
            <div class="form-grid">
                <label class="wide">
                    {t.bank_finish_field}
                    <input
                        type="text"
                        placeholder="https://localhost/personal-finance?state=…&code=…"
                        prop:value=move || address.get()
                        on:input=move |ev| address.set(event_target_value(&ev))
                    />
                </label>
            </div>
            <div class="buttons">
                <button
                    class="primary"
                    prop:disabled=move || busy.get() || address.get().trim().is_empty()
                    on:click=finish
                >
                    {move || if busy.get() { t.working } else { t.bank_finish }}
                </button>
                <button on:click=move |_| consent.set(None)>{t.cancel}</button>
            </div>
        </section>
    }
}

#[component]
fn ConnectCard(consent: RwSignal<Option<String>>) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let banks = LocalResource::new(|| tauri::list_banks(COUNTRY));
    let bank = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let start = move |_| {
        let request = ConnectBank::New { bank: bank.get_untracked(), country: COUNTRY.into() };
        connect(ctx, request, consent, busy);
    };
    view! {
        <section class="card">
            <h2>{t.bank_connect_title}</h2>
            <p class="muted">{t.bank_connect_text}</p>
            {move || match banks.get() {
                None => view! { <Loading /> }.into_any(),
                Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
                Some(Ok(list)) => {
                    view! {
                        <div class="form-grid">
                            <label class="wide">
                                {t.bank_field_bank}
                                <select on:change=move |ev| bank.set(event_target_value(&ev))>
                                    <option value="">{t.choose_option}</option>
                                    {list
                                        .into_iter()
                                        .map(|name| view! { <option value=name.clone()>{name.clone()}</option> })
                                        .collect_view()}
                                </select>
                            </label>
                        </div>
                    }
                        .into_any()
                }
            }}
            <div class="buttons">
                <button
                    class="primary"
                    prop:disabled=move || busy.get() || bank.get().is_empty()
                    on:click=start
                >
                    {move || if busy.get() { t.working } else { t.bank_connect }}
                </button>
            </div>
        </section>
    }
}

#[component]
fn SettingsCard() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let form = RwSignal::new(None::<BankSettings>);
    let busy = RwSignal::new(false);
    // Filled once: later reloads must not undo what is being typed.
    Effect::new(move || {
        if let Some(Ok(status)) = ctx.bank.get()
            && form.with_untracked(Option::is_none)
        {
            form.set(Some(status.settings));
        }
    });
    let field =
        move |get: fn(&BankSettings) -> &String| form.with(|f| f.as_ref().map(get).cloned().unwrap_or_default());
    let edit = move |change: &dyn Fn(&mut BankSettings)| {
        form.update(|f| {
            if let Some(f) = f {
                change(f);
            }
        })
    };
    let pick = move |_| {
        spawn_local(async move {
            match tauri::pick_key_file().await {
                Ok(Some(path)) => edit(&|f| f.private_key_file = path.clone()),
                Ok(None) => {}
                Err(e) => ctx.error(e),
            }
        });
    };
    let save = move |_| {
        let Some(settings) = form.get_untracked() else { return };
        busy.set(true);
        spawn_local(async move {
            match tauri::save_bank_settings(settings).await {
                Ok(()) => {
                    ctx.notify(t.saved);
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
            busy.set(false);
        });
    };
    let incomplete =
        move || field(|f| &f.application_id).trim().is_empty() || field(|f| &f.private_key_file).trim().is_empty();
    view! {
        // Needed once: out of the way after that.
        <details
            class="card muted-card setup"
            open=move || !ctx.bank.get().and_then(Result::ok).is_some_and(|s| s.configured)
        >
            <summary>
                <h2>{t.bank_setup_title}</h2>
            </summary>
            <p>{t.bank_setup_intro}</p>
            <ol class="steps">
                <li>{t.bank_setup_1} " " <code>"https://enablebanking.com/cp/applications"</code></li>
                <li>{t.bank_setup_2}</li>
                <li>{t.bank_setup_3}</li>
            </ol>
            <div class="form-grid">
                <label class="wide">
                    {t.bank_app_id}
                    <input
                        type="text"
                        prop:value=move || field(|f| &f.application_id)
                        on:input=move |ev| edit(&|f| f.application_id = event_target_value(&ev))
                    />
                </label>
                <label class="wide">
                    {t.bank_redirect}
                    <input
                        type="text"
                        prop:value=move || field(|f| &f.redirect_url)
                        on:input=move |ev| edit(&|f| f.redirect_url = event_target_value(&ev))
                    />
                </label>
                <label class="wide">
                    {t.bank_key}
                    <div class="file-row">
                        <input
                            type="text"
                            prop:value=move || field(|f| &f.private_key_file)
                            on:input=move |ev| edit(&|f| f.private_key_file = event_target_value(&ev))
                        />
                        <button on:click=pick>{t.choose_file}</button>
                    </div>
                </label>
            </div>
            <div class="buttons">
                <button prop:disabled=move || busy.get() || incomplete() on:click=save>
                    {t.save}
                </button>
            </div>
        </details>
    }
}
