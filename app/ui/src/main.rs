//! Personal Finance UI (Leptos, client-side rendered inside Tauri).

mod chart;
mod components;
mod i18n;
mod pages;
mod tauri;

use std::time::Duration;

use i18n::{Lang, Strings, fill};
use leptos::mount::mount_to_body;
use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{Account, BankStatus, Category};

/// How often to ask the backend whether a bank account is due for syncing.
/// The backend decides; most of the time there is nothing to do.
const SYNC_CHECK: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Review,
    Transactions,
    Import,
    Rules,
    Categories,
    Report,
    Budgets,
    Accounts,
    Bank,
}

impl Page {
    const ALL: [Page; 9] = [
        Page::Review,
        Page::Transactions,
        Page::Import,
        Page::Rules,
        Page::Categories,
        Page::Report,
        Page::Budgets,
        Page::Accounts,
        Page::Bank,
    ];

    fn label(self, t: &Strings) -> &'static str {
        match self {
            Page::Review => t.nav_review,
            Page::Transactions => t.nav_transactions,
            Page::Import => t.nav_import,
            Page::Rules => t.nav_rules,
            Page::Categories => t.nav_categories,
            Page::Report => t.nav_report,
            Page::Budgets => t.nav_budgets,
            Page::Accounts => t.nav_accounts,
            Page::Bank => t.nav_bank,
        }
    }
}

/// App-wide state, provided as context.
#[derive(Clone, Copy)]
pub struct AppCtx {
    pub page: RwSignal<Page>,
    pub lang: RwSignal<Lang>,
    /// Bumped after every change, so lists that track it refetch.
    pub data_version: RwSignal<u32>,
    pub categories: LocalResource<Result<Vec<Category>, String>>,
    pub accounts: LocalResource<Result<Vec<Account>, String>>,
    pub bank: LocalResource<Result<BankStatus, String>>,
    /// A bank sync is running.
    pub syncing: RwSignal<bool>,
    /// (is_error, message)
    pub toast: RwSignal<Option<(bool, String)>>,
    toast_seq: RwSignal<u32>,
}

impl AppCtx {
    /// The current language's texts. Pages read this once when they are
    /// built: switching language rebuilds the page.
    pub fn t(&self) -> &'static Strings {
        self.lang.get_untracked().strings()
    }

    pub fn changed(&self) {
        self.data_version.update(|v| *v += 1);
    }

    fn show(&self, error: bool, message: String) {
        self.toast.set(Some((error, message)));
        self.toast_seq.update(|s| *s += 1);
        let seq = self.toast_seq.get_untracked();
        let (toast, toast_seq) = (self.toast, self.toast_seq);
        set_timeout(
            move || {
                if toast_seq.get_untracked() == seq {
                    toast.set(None);
                }
            },
            Duration::from_secs(if error { 10 } else { 6 }),
        );
    }

    pub fn notify(&self, message: impl Into<String>) {
        self.show(false, message.into());
    }

    pub fn error(&self, message: impl Into<String>) {
        self.show(true, message.into());
    }

    pub fn categories(&self) -> Vec<Category> {
        self.categories.get().and_then(Result::ok).unwrap_or_default()
    }

    pub fn accounts(&self) -> Vec<Account> {
        self.accounts.get().and_then(Result::ok).unwrap_or_default()
    }
}

/// Fetches new transactions for the bank accounts that are due, or for all of
/// them with `force` (asked by the user, so it always reports back).
pub fn sync_banks(ctx: AppCtx, force: bool) {
    if ctx.syncing.get_untracked() {
        return;
    }
    ctx.syncing.set(true);
    spawn_local(async move {
        let result = tauri::sync_banks(force).await;
        ctx.syncing.set(false);
        let t = ctx.t();
        match result {
            Ok(r) => {
                let mut message = Vec::new();
                if r.inserted > 0 {
                    message.push(fill(t.bank_synced, &[("n", &r.inserted)]));
                } else if force && r.failed == 0 {
                    message.push(t.bank_nothing_new.to_owned());
                }
                if r.skipped > 0 && (force || r.inserted > 0) {
                    message.push(fill(t.bank_skipped, &[("n", &r.skipped)]));
                }
                if r.failed > 0 {
                    message.push(fill(t.bank_failed, &[("n", &r.failed)]));
                }
                if !message.is_empty() {
                    ctx.show(r.failed > 0, message.join(" "));
                }
                // Reloading discards unsaved picks, so only when needed.
                if r.inserted > 0 {
                    ctx.changed();
                } else if r.accounts > 0 {
                    ctx.bank.refetch();
                }
            }
            Err(e) if force => ctx.error(e),
            // Not asked for: the page shows the problem when opened.
            Err(_) => {}
        }
    });
}

#[component]
fn App() -> impl IntoView {
    let data_version = RwSignal::new(0u32);
    let lang = RwSignal::new(Lang::detect());
    let ctx = AppCtx {
        page: RwSignal::new(Page::Review),
        lang,
        data_version,
        categories: LocalResource::new(move || {
            data_version.track();
            tauri::list_categories()
        }),
        accounts: LocalResource::new(move || {
            data_version.track();
            tauri::list_accounts()
        }),
        bank: LocalResource::new(move || {
            data_version.track();
            tauri::bank_status()
        }),
        syncing: RwSignal::new(false),
        toast: RwSignal::new(None),
        toast_seq: RwSignal::new(0),
    };
    provide_context(ctx);
    Effect::new(move || lang.get().apply());

    sync_banks(ctx, false);
    set_interval(move || sync_banks(ctx, false), SYNC_CHECK);

    let info = LocalResource::new(tauri::app_info);
    let uncategorised = LocalResource::new(move || {
        data_version.track();
        tauri::list_transactions(pf_api::TxQuery { uncategorised: true, limit: 2_000, ..Default::default() })
    });

    let nav = Page::ALL
        .into_iter()
        .map(|page| {
            let badge = move || match (page, uncategorised.get()) {
                (Page::Review, Some(Ok(rows))) if !rows.is_empty() => {
                    Some(view! { <span class="badge">{rows.len()}</span> })
                }
                (Page::Bank, _) => {
                    let problems = ctx.bank.get().and_then(Result::ok).map_or(0, |s| s.problems());
                    (problems > 0).then(|| view! { <span class="badge">{problems}</span> })
                }
                _ => None,
            };
            view! {
                <button
                    class="nav-item"
                    class:active=move || ctx.page.get() == page
                    on:click=move |_| ctx.page.set(page)
                >
                    <span>{move || page.label(lang.get().strings())}</span>
                    {badge}
                </button>
            }
        })
        .collect_view();

    let startup_error = move || {
        let message = match info.get()? {
            Ok(i) => i.error?,
            Err(e) => e,
        };
        Some(view! {
            <div class="banner error">
                <strong>{move || lang.get().strings().db_error}</strong>
                " "
                {message}
            </div>
        })
    };

    let language_picker = view! {
        <label class="language">
            <span>{move || lang.get().strings().language}</span>
            <select on:change=move |ev| {
                if let Some(l) = Lang::from_code(&event_target_value(&ev)) {
                    lang.set(l);
                }
            }>
                {Lang::ALL
                    .into_iter()
                    .map(|l| view! { <option value=l.code() selected=move || lang.get() == l>{l.native_name()}</option> })
                    .collect_view()}
            </select>
        </label>
    };

    view! {
        <div class="app">
            <nav class="sidebar">
                <div class="brand">"Personal Finance"</div>
                {nav}
                <div class="sidebar-foot">
                    {language_picker}
                    {move || {
                        info.get()
                            .and_then(Result::ok)
                            .map(|i| view! { <span title=i.database.clone()>{i.backend} " · v" {i.version}</span> })
                    }}
                </div>
            </nav>
            <main class="content">
                {startup_error}
                {move || {
                    // Rebuild the page when the language changes.
                    lang.track();
                    match ctx.page.get() {
                        Page::Review => view! { <pages::ReviewPage /> }.into_any(),
                        Page::Transactions => view! { <pages::TransactionsPage /> }.into_any(),
                        Page::Import => view! { <pages::ImportPage /> }.into_any(),
                        Page::Rules => view! { <pages::RulesPage /> }.into_any(),
                        Page::Categories => view! { <pages::CategoriesPage /> }.into_any(),
                        Page::Report => view! { <pages::ReportPage /> }.into_any(),
                        Page::Budgets => view! { <pages::BudgetsPage /> }.into_any(),
                        Page::Accounts => view! { <pages::AccountsPage /> }.into_any(),
                        Page::Bank => view! { <pages::BankPage /> }.into_any(),
                    }
                }}
            </main>
            {move || {
                ctx.toast
                    .get()
                    .map(|(error, message)| {
                        view! {
                            <div class="toast" class:error=error role="status" on:click=move |_| ctx.toast.set(None)>
                                {message}
                            </div>
                        }
                    })
            }}
        </div>
    }
}

fn main() {
    std::panic::set_hook(Box::new(|panic| {
        console_error_panic_hook::hook(panic);
        tauri::report_crash(&panic.location().map(ToString::to_string).unwrap_or_default());
    }));
    mount_to_body(App);
}
