//! Personal Finance UI (Leptos, client-side rendered inside Tauri).

mod chart;
mod components;
mod i18n;
mod pages;
mod picker;
mod tauri;

use std::sync::Arc;
use std::time::Duration;

use chrono::NaiveDate;
use i18n::{Lang, Strings, fill};
use leptos::mount::mount_to_body;
use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{Account, BankStatus, Category};
use uuid::Uuid;

/// How often to ask the backend whether a bank account is due for syncing.
/// The backend decides; most of the time there is nothing to do.
const SYNC_CHECK: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Overview,
    Review,
    Transactions,
    Import,
    Rules,
    Categories,
    Report,
    Budgets,
    Accounts,
    Bank,
    Settings,
}

impl Page {
    /// The sidebar: everyday pages, then insights, then setup. Settings sits
    /// apart, at the bottom.
    const GROUPS: [&'static [Page]; 3] = [
        &[Page::Overview, Page::Review, Page::Transactions],
        &[Page::Report, Page::Budgets],
        &[Page::Import, Page::Bank, Page::Accounts, Page::Categories, Page::Rules],
    ];

    /// The inside of its 16×16 sidebar icon, drawn with strokes.
    #[rustfmt::skip]
    fn icon(self) -> &'static str {
        match self {
            Page::Overview => r#"<rect x="2" y="2" width="5" height="5" rx="1"/><rect x="9" y="2" width="5" height="5" rx="1"/><rect x="2" y="9" width="5" height="5" rx="1"/><rect x="9" y="9" width="5" height="5" rx="1"/>"#,
            Page::Review => r#"<circle cx="8" cy="8" r="6"/><path d="M5.3 8.3l1.9 1.9 3.5-3.9"/>"#,
            Page::Transactions => r#"<path d="M2.5 4h11M2.5 8h11M2.5 12h11"/>"#,
            Page::Report => r#"<path d="M3.5 13.5V8M8 13.5v-11M12.5 13.5V6"/>"#,
            Page::Budgets => r#"<circle cx="8" cy="8" r="6"/><path d="M8 8V2M8 8l4.6 3.8"/>"#,
            Page::Import => r#"<path d="M8 2v8M5 7.2L8 10l3-2.8M2.5 11.5v2h11v-2"/>"#,
            Page::Bank => r#"<path d="M2 6l6-4 6 4M3.5 6.5v5M6.5 6.5v5M9.5 6.5v5M12.5 6.5v5M2 13.5h12"/>"#,
            Page::Accounts => r#"<rect x="2" y="3.5" width="12" height="9" rx="1.5"/><path d="M2 7h12"/>"#,
            Page::Categories => r#"<path d="M2.5 2.5h5l6 6-5 5-6-6z"/><circle cx="5.3" cy="5.3" r="0.6"/>"#,
            Page::Rules => r#"<path d="M2.5 3h11L9.5 8v5l-3-1.5V8z"/>"#,
            Page::Settings => r#"<path d="M2 5h5M11 5h3M2 11h2M8 11h6"/><circle cx="9" cy="5" r="1.8"/><circle cx="6" cy="11" r="1.8"/>"#,
        }
    }

    fn group_label(group: usize, t: &Strings) -> Option<&'static str> {
        match group {
            1 => Some(t.nav_group_insights),
            2 => Some(t.nav_group_setup),
            _ => None,
        }
    }

    fn label(self, t: &Strings) -> &'static str {
        match self {
            Page::Overview => t.nav_overview,
            Page::Review => t.nav_review,
            Page::Transactions => t.nav_transactions,
            Page::Import => t.nav_import,
            Page::Rules => t.nav_rules,
            Page::Categories => t.nav_categories,
            Page::Report => t.nav_report,
            Page::Budgets => t.nav_budgets,
            Page::Accounts => t.nav_accounts,
            Page::Bank => t.nav_bank,
            Page::Settings => t.settings_title,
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
    pub toast: RwSignal<Option<Toast>>,
    toast_seq: RwSignal<u32>,
    /// The transaction whose category picker takes the focus when its row is
    /// next built: lists are rebuilt after every change.
    pub focus_txn: RwSignal<Option<Uuid>>,
    /// The rule the Rules page shows first, set by a transaction's "by rule".
    pub rule_focus: RwSignal<Option<Uuid>>,
    /// Filters the Transactions page starts with, set by links to it.
    pub tx_preset: RwSignal<Option<TxPreset>>,
}

/// What a link into the Transactions page wants to see.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct TxPreset {
    pub category_id: Option<Uuid>,
    pub uncategorised: bool,
    /// "YYYY-MM-DD", or empty.
    pub from: String,
    pub to: String,
    /// Only what this rule categorised, and how to name the rule.
    pub rule: Option<(Uuid, String)>,
}

impl TxPreset {
    /// The whole of the months `first` to `last` ("YYYY-MM").
    pub fn months(first: &str, last: &str) -> Self {
        let end = NaiveDate::parse_from_str(&format!("{last}-01"), "%Y-%m-%d")
            .ok()
            .and_then(|d| d.checked_add_months(chrono::Months::new(1)))
            .and_then(|d| d.pred_opt());
        TxPreset {
            from: format!("{first}-01"),
            to: end.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
            ..Default::default()
        }
    }
}

pub type Undo = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct Toast {
    pub error: bool,
    pub message: String,
    /// Offers "Undo" when set. Outlives the view that made it.
    pub undo: Option<Undo>,
}

impl AppCtx {
    /// The current language's texts. Pages read this once when they are
    /// built: switching language rebuilds the page.
    pub fn t(&self) -> &'static Strings {
        self.lang.get_untracked().strings()
    }

    /// Opens the Rules page at this rule.
    pub fn show_rule(&self, id: Uuid) {
        self.rule_focus.set(Some(id));
        self.page.set(Page::Rules);
    }

    /// Opens the Transactions page with these filters.
    pub fn show_transactions(&self, preset: TxPreset) {
        self.tx_preset.set(Some(preset));
        self.page.set(Page::Transactions);
    }

    pub fn changed(&self) {
        self.data_version.update(|v| *v += 1);
    }

    fn show(&self, error: bool, message: String, undo: Option<Undo>) {
        let seconds = if error {
            10
        } else if undo.is_some() {
            8
        } else {
            6
        };
        self.toast.set(Some(Toast { error, message, undo }));
        self.toast_seq.update(|s| *s += 1);
        let seq = self.toast_seq.get_untracked();
        let (toast, toast_seq) = (self.toast, self.toast_seq);
        set_timeout(
            move || {
                if toast_seq.get_untracked() == seq {
                    toast.set(None);
                }
            },
            Duration::from_secs(seconds),
        );
    }

    pub fn notify(&self, message: impl Into<String>) {
        self.show(false, message.into(), None);
    }

    /// A notice with an "Undo" button.
    pub fn notify_undo(&self, message: impl Into<String>, undo: Undo) {
        self.show(false, message.into(), Some(undo));
    }

    pub fn error(&self, message: impl Into<String>) {
        self.show(true, self.lang.get_untracked().error(&message.into()), None);
    }

    pub fn categories(&self) -> Vec<Category> {
        self.categories.get().and_then(Result::ok).unwrap_or_default()
    }

    pub fn accounts(&self) -> Vec<Account> {
        self.accounts.get().and_then(Result::ok).unwrap_or_default()
    }
}

/// One line on how bank sync is doing, for the sidebar: the text and whether
/// it needs the user. `None` while no bank account is linked.
fn sync_status(t: &Strings, status: &BankStatus, syncing: bool, today: NaiveDate) -> Option<(String, bool)> {
    if syncing {
        return Some((t.bank_syncing.to_owned(), false));
    }
    let ended: Vec<&str> = status.connections.iter().filter(|c| !c.active).map(|c| c.bank.as_str()).collect();
    let problems = status.problems();
    if let [bank] = ended[..]
        && problems == 1
    {
        return Some((fill(t.sync_renew, &[("bank", &bank)]), true));
    }
    if problems > 0 {
        return Some((fill(t.sync_problems, &[("n", &problems)]), true));
    }
    let linked = status.connections.iter().flat_map(|c| &c.accounts).filter(|a| a.account_id.is_some());
    let latest = linked.filter_map(|a| a.last_synced_at).max()?;
    let when = if latest.date() == today {
        latest.format("%H:%M").to_string()
    } else {
        latest.format(&format!("{} %H:%M", t.format.date)).to_string()
    };
    Some((fill(t.sync_last, &[("when", &when)]), false))
}

fn today() -> Option<NaiveDate> {
    let now = js_sys::Date::new_0();
    NaiveDate::from_ymd_opt(now.get_full_year() as i32, now.get_month() + 1, now.get_date())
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
                    ctx.show(r.failed > 0, message.join(" "), None);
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
        page: RwSignal::new(Page::Overview),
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
        focus_txn: RwSignal::new(None),
        tx_preset: RwSignal::new(None),
        rule_focus: RwSignal::new(None),
    };
    provide_context(ctx);
    Effect::new(move || lang.get().apply());

    sync_banks(ctx, false);
    set_interval(move || sync_banks(ctx, false), SYNC_CHECK);

    // Every page starts at its top.
    let content = NodeRef::<leptos::html::Main>::new();
    Effect::new(move || {
        ctx.page.track();
        if let Some(element) = content.get_untracked() {
            element.set_scroll_top(0);
        }
    });

    let info = LocalResource::new(tauri::app_info);
    let uncategorised = LocalResource::new(move || {
        data_version.track();
        tauri::list_transactions(pf_api::TxQuery { uncategorised: true, limit: 2_000, ..Default::default() })
    });

    let nav_item = move |page: Page| {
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
                aria-current=move || (ctx.page.get() == page).then_some("page")
                on:click=move |_| ctx.page.set(page)
            >
                <span class="nav-label">
                    <svg class="icon" viewBox="0 0 16 16" aria-hidden="true" inner_html=page.icon()></svg>
                    <span>{move || page.label(lang.get().strings())}</span>
                </span>
                {badge}
            </button>
        }
    };
    let nav = Page::GROUPS
        .into_iter()
        .enumerate()
        .map(|(i, pages)| {
            let heading = Page::group_label(i, Lang::En.strings()).is_some().then(|| {
                view! {
                    <div class="nav-group">{move || Page::group_label(i, lang.get().strings())}</div>
                }
            });
            view! {
                {heading}
                {pages.iter().map(|page| nav_item(*page)).collect_view()}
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

    view! {
        <div class="app">
            <nav class="sidebar">
                <div class="brand">"Personal Finance"</div>
                {nav}
                <div class="sidebar-foot">
                    {move || {
                        let status = ctx.bank.get().and_then(Result::ok)?;
                        let (text, problem) = sync_status(lang.get().strings(), &status, ctx.syncing.get(), today()?)?;
                        Some(
                            view! {
                                <button
                                    class="sync-status"
                                    class:problem=problem
                                    on:click=move |_| ctx.page.set(Page::Bank)
                                >
                                    {text}
                                </button>
                            },
                        )
                    }}
                    {nav_item(Page::Settings)}
                    {move || {
                        info.get()
                            .and_then(Result::ok)
                            .map(|i| view! { <span class="version" title=i.database.clone()>{i.backend} " · v" {i.version}</span> })
                    }}
                </div>
            </nav>
            <main class="content" node_ref=content>
                {startup_error}
                {move || {
                    // Rebuild the page when the language changes.
                    lang.track();
                    match ctx.page.get() {
                        Page::Overview => view! { <pages::OverviewPage /> }.into_any(),
                        Page::Review => view! { <pages::ReviewPage /> }.into_any(),
                        Page::Transactions => view! { <pages::TransactionsPage /> }.into_any(),
                        Page::Import => view! { <pages::ImportPage /> }.into_any(),
                        Page::Rules => view! { <pages::RulesPage /> }.into_any(),
                        Page::Categories => view! { <pages::CategoriesPage /> }.into_any(),
                        Page::Report => view! { <pages::ReportPage /> }.into_any(),
                        Page::Budgets => view! { <pages::BudgetsPage /> }.into_any(),
                        Page::Accounts => view! { <pages::AccountsPage /> }.into_any(),
                        Page::Bank => view! { <pages::BankPage /> }.into_any(),
                        Page::Settings => view! { <pages::SettingsPage /> }.into_any(),
                    }
                }}
            </main>
            {move || {
                ctx.toast
                    .get()
                    .map(|toast| {
                        let role = if toast.error { "alert" } else { "status" };
                        let undo = toast
                            .undo
                            .map(|undo| {
                                view! {
                                    <button
                                        class="toast-action"
                                        on:click=move |ev| {
                                            ev.stop_propagation();
                                            ctx.toast.set(None);
                                            undo();
                                        }
                                    >
                                        {ctx.t().undo}
                                    </button>
                                }
                            });
                        view! {
                            <div class="toast" class:error=toast.error role=role on:click=move |_| ctx.toast.set(None)>
                                <span>{toast.message}</span>
                                {undo}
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

#[cfg(test)]
mod tests {
    use pf_api::{BankAccount, BankConnection, BankSettings};

    use super::*;

    fn account(linked: bool, synced: Option<&str>, error: Option<&str>) -> BankAccount {
        BankAccount {
            id: Uuid::nil(),
            name: "Conta".into(),
            iban_masked: None,
            is_card: false,
            currency: "EUR".into(),
            account_id: linked.then(Uuid::nil),
            shared: true,
            last_synced_at: synced.map(|s| s.parse().unwrap()),
            last_error: error.map(Into::into),
            start_date: None,
        }
    }

    fn status(connections: Vec<(&str, bool, Vec<BankAccount>)>) -> BankStatus {
        let connections = connections
            .into_iter()
            .map(|(bank, active, accounts)| BankConnection {
                id: Uuid::nil(),
                bank: bank.into(),
                active,
                valid_until: None,
                accounts,
            })
            .collect();
        BankStatus { configured: true, settings: BankSettings::default(), connections }
    }

    #[test]
    fn month_links() {
        let preset = TxPreset::months("2026-11", "2027-02");
        assert_eq!((preset.from.as_str(), preset.to.as_str()), ("2026-11-01", "2027-02-28"));
        assert_eq!(TxPreset::months("2026-12", "2026-12").to, "2026-12-31");
    }

    #[test]
    fn sidebar_sync_status() {
        let t = Lang::En.strings();
        let today = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let line = |s: &BankStatus, syncing| sync_status(t, s, syncing, today);

        // Nothing linked: nothing to say.
        assert_eq!(line(&status(vec![("A", true, vec![account(false, None, None)])]), false), None);
        assert_eq!(line(&status(vec![]), true), Some(("Syncing…".into(), false)));

        // The latest sync of a linked account; unlinked ones don't count.
        let fine = status(vec![(
            "A",
            true,
            vec![
                account(true, Some("2026-12-21T08:15:00"), None),
                account(true, Some("2026-12-19T07:40:00"), None),
                account(false, Some("2026-12-21T09:00:00"), None),
            ],
        )]);
        assert_eq!(line(&fine, false), Some(("Last sync: 08:15".into(), false)));
        let old = status(vec![("A", true, vec![account(true, Some("2026-12-19T07:40:00"), None)])]);
        assert_eq!(line(&old, false), Some(("Last sync: 19/12/2026 07:40".into(), false)));

        // Problems come first: one ended consent is named, more are counted.
        let ended =
            status(vec![("A", true, vec![account(true, Some("2026-12-21T08:15:00"), None)]), ("B", false, vec![])]);
        assert_eq!(line(&ended, false), Some(("B: renew access".into(), true)));
        let several = status(vec![("A", true, vec![account(true, None, Some("boom"))]), ("B", false, vec![])]);
        assert_eq!(line(&several, false), Some(("2 sync problems".into(), true)));
    }
}
