//! Personal Finance UI (Leptos, client-side rendered inside Tauri).

mod chart;
mod components;
mod i18n;
mod pages;
mod tauri;

use std::time::Duration;

use i18n::{Lang, Strings};
use leptos::mount::mount_to_body;
use leptos::prelude::*;
use pf_api::{Account, Category};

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
}

impl Page {
    const ALL: [Page; 8] = [
        Page::Review,
        Page::Transactions,
        Page::Import,
        Page::Rules,
        Page::Categories,
        Page::Report,
        Page::Budgets,
        Page::Accounts,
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
        toast: RwSignal::new(None),
        toast_seq: RwSignal::new(0),
    };
    provide_context(ctx);
    Effect::new(move || lang.get().apply());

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
    console_error_panic_hook::set_once();
    mount_to_body(App);
}
