use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{ImportRequest, ImportResult};
use uuid::Uuid;

use crate::components::{AccountSelect, DateInput, Loading, amount_view};
use crate::i18n::{Strings, fill};
use crate::{AppCtx, tauri};

#[component]
pub fn ImportPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let formats = LocalResource::new(tauri::list_formats);
    let account = RwSignal::new(None::<Uuid>);
    let format = RwSignal::new("novobanco".to_string());
    let path = RwSignal::new(String::new());
    // "YYYY-MM-DD"; empty = everything in the file.
    let start = RwSignal::new(String::new());
    let start_invalid = RwSignal::new(false);
    let result = RwSignal::new(None::<ImportResult>);
    let busy = RwSignal::new(false);

    // Default to the first account once accounts are loaded.
    Effect::new(move || {
        if account.get().is_none()
            && let Some(first) = ctx.accounts().first()
        {
            account.set(Some(first.id));
        }
    });

    // A preview is only true for the date it was made with.
    Effect::watch(move || start.get(), move |_, _, _| result.set(None), false);

    // A file dropped anywhere on the window, while this page is open.
    let _drop = StoredValue::new_local(tauri::on_file_drop(move |dropped| {
        path.set(dropped);
        result.set(None);
    }));

    let history = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::list_imports()
    });

    let pick = move |_| {
        spawn_local(async move {
            match tauri::pick_import_file().await {
                Ok(Some(p)) => {
                    path.set(p);
                    result.set(None);
                }
                Ok(None) => {}
                Err(e) => ctx.error(e),
            }
        });
    };

    let run = move |dry_run: bool, force: bool| {
        let Some(account_id) = account.get_untracked() else {
            ctx.error(t.need_account);
            return;
        };
        if path.get_untracked().trim().is_empty() {
            ctx.error(t.need_file);
            return;
        }
        let request = ImportRequest {
            path: path.get_untracked(),
            account_id,
            format: format.get_untracked(),
            start_date: start.get_untracked().parse().ok(),
            dry_run,
            force,
        };
        busy.set(true);
        spawn_local(async move {
            match tauri::import_file(request).await {
                Ok(r) => {
                    if let ImportResult::Imported { inserted, duplicates, summary, .. } = &r {
                        let mut message = fill(t.imported_toast, &[("inserted", inserted), ("duplicates", duplicates)]);
                        if let Some(s) = summary {
                            message.push(' ');
                            message.push_str(&t.summary_text(s));
                        }
                        ctx.notify(message);
                        ctx.changed();
                    }
                    result.set(Some(r));
                }
                Err(e) => {
                    result.set(None);
                    ctx.error(e);
                }
            }
            busy.set(false);
        });
    };

    let ready = move || account.get().is_some() && !path.get().trim().is_empty() && !start_invalid.get() && !busy.get();

    view! {
        <header class="page-head">
            <div>
                <h1>{t.import_title}</h1>
                <p class="sub">{t.import_sub}</p>
            </div>
        </header>
        <section class="card form-grid">
            <label>
                {t.field_account}
                <AccountSelect value=account on_change=Callback::new(move |v| account.set(v)) />
            </label>
            <label>
                {t.field_format}
                <select on:change=move |ev| format.set(event_target_value(&ev))>
                    {move || {
                        formats
                            .get()
                            .and_then(Result::ok)
                            .unwrap_or_default()
                            .into_iter()
                            .map(|f| {
                                let id = f.id.clone();
                                view! { <option value=f.id selected=move || format.get() == id>{f.description}</option> }
                            })
                            .collect_view()
                    }}
                </select>
            </label>
            <label class="wide">
                {t.field_file}
                <div class="file-row">
                    <input
                        type="text"
                        placeholder="C:\\Users\\…\\Downloads\\extrato.xls"
                        prop:value=move || path.get()
                        on:change=move |ev| {
                            path.set(event_target_value(&ev));
                            result.set(None);
                        }
                    />
                    <button on:click=pick>{t.choose_file}</button>
                </div>
                <span class="hint">{t.drop_hint}</span>
            </label>
            // Not a <label>: a click on the hint would open nothing useful.
            <div class="wide field">
                {t.start_date}
                <DateInput value=start label=t.start_date invalid=start_invalid />
                <span class="hint">{t.import_start_hint}</span>
            </div>
            <div class="wide buttons">
                <button prop:disabled=move || !ready() on:click=move |_| run(true, false)>
                    {t.preview}
                </button>
                <button class="primary" prop:disabled=move || !ready() on:click=move |_| run(false, false)>
                    {move || if busy.get() { t.working } else { t.import_button }}
                </button>
            </div>
        </section>
        {move || result.get().map(|r| result_view(t, r, move || run(false, true)))}
        <section class="card">
            <h2>{t.past_imports}</h2>
            {move || match history.get() {
                None => view! { <Loading /> }.into_any(),
                Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
                Some(Ok(list)) if list.is_empty() => view! { <p class="muted">{t.no_imports}</p> }.into_any(),
                Some(Ok(list)) => {
                    let when = format!("{} %H:%M", t.format.date);
                    view! {
                        <table class="data">
                            <thead>
                                <tr>
                                    <th scope="col">{t.col_date}</th>
                                    <th scope="col">{t.col_account}</th>
                                    <th scope="col">{t.col_source}</th>
                                    <th scope="col" class="num">{t.nav_transactions}</th>
                                </tr>
                            </thead>
                            <tbody>
                                {list
                                    .into_iter()
                                    .map(|i| {
                                        // A bank sync has no file to name.
                                        let source = match i.file_name {
                                            Some(name) if i.source == "file" => name,
                                            _ if i.source == "file" => t.field_file.to_owned(),
                                            _ => t.nav_bank.to_owned(),
                                        };
                                        let counts = fill(t.import_counts, &[("inserted", &i.inserted), ("rows", &i.rows)]);
                                        view! {
                                            <tr>
                                                <td class="date">{i.imported_at.format(&when).to_string()}</td>
                                                <td>{i.account}</td>
                                                <td class="desc">
                                                    <div class="desc-main" title=source.clone()>{source.clone()}</div>
                                                </td>
                                                <td class="num">{counts}</td>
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
    }
}

fn before_start_view(t: &'static Strings, count: usize) -> impl IntoView {
    (count > 0).then(|| view! { <p class="muted">{fill(t.before_start, &[("n", &count)])}</p> })
}

fn warnings_view(warnings: Vec<String>) -> impl IntoView {
    (!warnings.is_empty()).then(|| {
        view! {
            <ul class="warnings">
                {warnings.into_iter().map(|w| view! { <li>{w}</li> }).collect_view()}
            </ul>
        }
    })
}

fn result_view(t: &'static Strings, result: ImportResult, force: impl Fn() + Copy + Send + Sync + 'static) -> AnyView {
    match result {
        ImportResult::DryRun { rows, before_start, warnings } => {
            let out: i64 = rows.iter().filter(|r| r.amount_minor < 0).map(|r| -r.amount_minor).sum();
            let inc: i64 = rows.iter().filter(|r| r.amount_minor > 0).map(|r| r.amount_minor).sum();
            view! {
                <section class="card">
                    <h2>{t.preview_title}</h2>
                    <p class="count">
                        {fill(t.preview_count, &[("n", &rows.len()), ("in", &t.money(inc)), ("out", &t.money(out))])}
                    </p>
                    {before_start_view(t, before_start)}
                    {warnings_view(warnings)}
                    <table class="data">
                        <thead>
                            <tr>
                                <th scope="col">{t.col_date}</th>
                                <th scope="col">{t.col_type}</th>
                                <th scope="col" class="num">{t.col_amount}</th>
                                <th scope="col" class="num">{t.col_balance}</th>
                                <th scope="col">{t.col_description}</th>
                            </tr>
                        </thead>
                        <tbody>
                            {rows
                                .into_iter()
                                .map(|r| {
                                    view! {
                                        <tr>
                                            <td class="date">{r.booking_date.format(t.format.date).to_string()}</td>
                                            <td class="muted">{r.operation_type.unwrap_or_default()}</td>
                                            <td class="num">{amount_view(t, r.amount_minor, None)}</td>
                                            <td class="num muted">
                                                {r.balance_after_minor.map(|b| t.number(b)).unwrap_or_default()}
                                            </td>
                                            <td class="desc">
                                                <div class="desc-main">{r.description}</div>
                                            </td>
                                        </tr>
                                    }
                                })
                                .collect_view()}
                        </tbody>
                    </table>
                </section>
            }
            .into_any()
        }
        ImportResult::AlreadyImported { imported_at, inserted } => view! {
            <section class="card notice">
                <p>{fill(t.already_imported, &[("when", &imported_at), ("n", &inserted)])}</p>
                <p class="muted">{t.already_safe}</p>
                <button on:click=move |_| force()>{t.import_anyway}</button>
            </section>
        }
        .into_any(),
        ImportResult::Imported { inserted, duplicates, before_start, warnings, summary } => view! {
            <section class="card notice success">
                <h2>{fill(t.imported_title, &[("n", &inserted)])}</h2>
                <p>{fill(t.skipped, &[("n", &duplicates)])}</p>
                {before_start_view(t, before_start)}
                {summary.map(|s| view! { <p>{fill(t.categorised, &[("summary", &t.summary_text(&s))])}</p> })}
                {warnings_view(warnings)}
            </section>
        }
        .into_any(),
    }
}
