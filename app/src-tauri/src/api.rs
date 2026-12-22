//! The command implementations, independent of Tauri so they can be tested
//! with a plain `Store`. `commands.rs` only adapts them to Tauri.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use chrono::{Local, NaiveDate, Utc};
use pf_api as dto;
use pf_categoriser::fold;
use pf_domain::defaults::PATH_SEPARATOR;
use pf_domain::{AccountType, CategoryKind, Direction, MatchField, MatchOp};
use pf_openbanking::BankId;
use pf_service::categorise::{self, CategoriseSummary};
use pf_service::config::{AppConfig, BankSyncConfig, ConfigPaths};
use pf_service::import::{ImportReport, ImportRequest, import_file as service_import, load_format};
use pf_service::report::spending_report as service_report;
use pf_service::{bank, budgets, categories};
use pf_storage::{
    AccountRecord, AccountUpdate, CategoryUpdate, NewAccount, NewCategory, NewRule, Store, TransactionRecord, TxFilter,
    short_id,
};
use uuid::Uuid;

/// How many past imports the history shows.
const IMPORT_HISTORY: u64 = 50;

/// Upper bound on rows sent to the UI in one list.
const MAX_ROWS: u64 = 2_000;

fn summary(s: CategoriseSummary) -> dto::CategoriseSummary {
    dto::CategoriseSummary {
        total: s.total,
        manual: s.manual,
        transfers: s.transfers,
        by_rule: s.by_rule,
        by_merchant: s.by_merchant,
        uncategorised: s.uncategorised,
        changed: s.changed,
    }
}

fn account_dto(a: AccountRecord, transactions: u64) -> dto::Account {
    dto::Account {
        id: a.id,
        name: a.name,
        institution: a.institution,
        account_type: a.account_type.to_string(),
        currency: a.currency,
        transactions,
    }
}

pub async fn list_accounts(store: &Store) -> Result<Vec<dto::Account>> {
    let counts = store.account_transaction_counts().await?;
    Ok(store
        .list_accounts()
        .await?
        .into_iter()
        .map(|a| {
            let transactions = counts.get(&a.id).copied().unwrap_or(0);
            account_dto(a, transactions)
        })
        .collect())
}

/// Renames an account or changes its institution or type.
pub async fn update_account(store: &Store, u: dto::AccountUpdate) -> Result<dto::Account> {
    let update = AccountUpdate {
        name: u.name,
        institution: u.institution,
        account_type: u.account_type.parse::<AccountType>()?,
    };
    let a = store.update_account(u.id, update).await?;
    let transactions = store.account_transaction_counts().await?.get(&a.id).copied().unwrap_or(0);
    Ok(account_dto(a, transactions))
}

/// Deletes an account that nothing uses, or says what still does. With
/// `with_transactions` it goes together with what was imported into it, and
/// the rest is re-categorised (a transfer may have lost its other half).
pub async fn delete_account(store: &Store, req: dto::DeleteAccount) -> Result<()> {
    if req.with_transactions {
        store.delete_account_with_data(req.id).await?;
        categorise::categorise_all(store).await?;
    } else {
        store.delete_account(req.id).await?;
    }
    Ok(())
}

pub async fn create_account(store: &Store, new: dto::NewAccount) -> Result<dto::Account> {
    let a = store
        .create_account(NewAccount {
            name: new.name,
            institution: new.institution,
            account_type: new.account_type.parse::<AccountType>()?,
            currency: new.currency,
            iban_masked: None,
        })
        .await?;
    Ok(account_dto(a, 0))
}

pub fn list_formats() -> Vec<dto::ImportFormat> {
    pf_importers::presets::all()
        .iter()
        .map(|p| dto::ImportFormat { id: p.id.to_owned(), description: p.description() })
        .collect()
}

pub async fn import_file(store: &Store, instance_id: Uuid, req: dto::ImportRequest) -> Result<dto::ImportResult> {
    let format = load_format(&req.format)?;
    let account =
        store.list_accounts().await?.into_iter().find(|a| a.id == req.account_id).context("account not found")?;
    let report = service_import(
        store,
        instance_id,
        ImportRequest {
            account: &account,
            file: Path::new(&req.path),
            format: &format,
            start_date: req.start_date,
            dry_run: req.dry_run,
            force: req.force,
        },
    )
    .await?;
    Ok(match report {
        ImportReport::DryRun { transactions, before_start, warnings } => dto::ImportResult::DryRun {
            rows: transactions
                .into_iter()
                .map(|t| dto::ParsedRow {
                    booking_date: t.booking_date,
                    value_date: t.value_date,
                    operation_type: t.operation_type,
                    amount_minor: t.amount_minor,
                    balance_after_minor: t.balance_after_minor,
                    description: t.description,
                })
                .collect(),
            before_start,
            warnings,
        },
        ImportReport::AlreadyImported(batch) => dto::ImportResult::AlreadyImported {
            imported_at: batch.imported_at.format("%Y-%m-%d %H:%M UTC").to_string(),
            inserted: batch.inserted_count,
        },
        ImportReport::Imported { outcome, before_start, warnings, categorised } => dto::ImportResult::Imported {
            inserted: outcome.inserted,
            duplicates: outcome.duplicates(),
            before_start,
            warnings,
            summary: categorised.map(summary),
        },
    })
}

fn category_dto(c: pf_storage::CategoryRecord, counts: &HashMap<Uuid, u64>) -> dto::Category {
    dto::Category {
        transactions: counts.get(&c.id).copied().unwrap_or(0),
        id: c.id,
        parent_id: c.parent_id,
        name: c.name,
        path: c.path,
        depth: c.depth,
        kind: c.kind.to_string(),
        archived: c.archived,
        builtin: c.builtin,
        version: c.version,
    }
}

/// All categories in tree order, archived ones included (flagged).
pub async fn list_categories(store: &Store) -> Result<Vec<dto::Category>> {
    let counts = store.category_transaction_counts().await?;
    Ok(store.list_categories().await?.into_iter().map(|c| category_dto(c, &counts)).collect())
}

async fn category_by_id(store: &Store, id: Uuid) -> Result<dto::Category> {
    list_categories(store).await?.into_iter().find(|c| c.id == id).context("category not found")
}

pub async fn create_category(store: &Store, new: dto::NewCategory) -> Result<dto::Category> {
    let kind = new.kind.as_deref().map(str::parse::<CategoryKind>).transpose()?;
    let created =
        categories::create_category(store, NewCategory { name: new.name, parent_id: new.parent_id, kind }).await?;
    category_by_id(store, created.id).await
}

pub async fn update_category(store: &Store, u: dto::CategoryUpdate) -> Result<dto::CategoryUpdated> {
    let (updated, summary_opt) = categories::update_category(
        store,
        CategoryUpdate { id: u.id, version: u.version, name: u.name, parent_id: u.parent_id, kind: u.kind.parse()? },
    )
    .await?;
    Ok(dto::CategoryUpdated { category: category_by_id(store, updated.id).await?, summary: summary_opt.map(summary) })
}

pub async fn category_usage(store: &Store, id: Uuid) -> Result<dto::CategoryUsage> {
    let u = store.category_usage(id).await?;
    Ok(dto::CategoryUsage {
        transactions: u.transactions,
        manual: u.manual,
        rules: u.rules,
        merchants: u.merchants,
        children: u.children,
    })
}

pub async fn set_category_archived(store: &Store, req: dto::ArchiveCategory) -> Result<dto::CategoriseSummary> {
    Ok(summary(categories::set_archived(store, req.id, req.archived).await?))
}

pub async fn delete_category(store: &Store, req: dto::DeleteCategory) -> Result<dto::CategoriseSummary> {
    Ok(summary(categories::delete_category(store, req.id, req.reassign_to).await?))
}

/// Orders newest-first rows by a column; rows that tie keep that order.
fn sort_transactions(rows: &mut [TransactionRecord], sort: &dto::TxSort) -> Result<()> {
    let shown = |t: &TransactionRecord| fold(t.merchant.as_deref().unwrap_or(&t.description));
    // Uncategorised last when ascending.
    let category = |t: &TransactionRecord| (t.category.is_none(), t.category.as_deref().map(fold));
    match sort.key.as_str() {
        "date" => rows.sort_by_key(|t| t.booking_date),
        "account" => rows.sort_by_cached_key(|t| fold(&t.account_name)),
        "amount" => rows.sort_by_key(|t| t.amount_minor),
        "description" => rows.sort_by_cached_key(shown),
        "category" => rows.sort_by_cached_key(category),
        other => bail!("can't sort transactions by '{other}'"),
    }
    if sort.descending {
        rows.reverse();
    }
    Ok(())
}

pub async fn list_transactions(store: &Store, q: dto::TxQuery) -> Result<Vec<dto::Transaction>> {
    let category_ids = match q.category_id {
        Some(root_id) => {
            let all = store.list_categories().await?;
            let root = all.iter().find(|c| c.id == root_id).context("category not found")?;
            let prefix = format!("{}{PATH_SEPARATOR}", root.path);
            Some(all.iter().filter(|c| c.id == root_id || c.path.starts_with(&prefix)).map(|c| c.id).collect())
        }
        None => None,
    };
    let search = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(fold);
    let limit = q.limit.clamp(1, MAX_ROWS);
    let rows = store
        .list_transactions(&TxFilter {
            account_id: q.account_id,
            from: q.from,
            to: q.to,
            category_ids,
            uncategorised: q.uncategorised,
            rule_id: q.rule_id,
            // Text search and sorting happen after the query, over everything.
            limit: if search.is_some() || q.sort.is_some() { None } else { Some(limit) },
        })
        .await?;
    let matches = |t: &TransactionRecord| {
        search.as_ref().is_none_or(|s| {
            fold(&t.description).contains(s.as_str())
                || t.merchant.as_deref().is_some_and(|m| fold(m).contains(s.as_str()))
        })
    };
    let mut rows: Vec<TransactionRecord> = rows.into_iter().filter(matches).collect();
    if let Some(sort) = &q.sort {
        sort_transactions(&mut rows, sort)?;
    }
    let rows: Vec<TransactionRecord> = rows.into_iter().take(limit as usize).collect();
    // Only worked out when something on the page has no category.
    let suggestions = if rows.iter().any(|t| t.category_id.is_none()) {
        categorise::suggest_categories(store).await?
    } else {
        HashMap::new()
    };
    let paths: HashMap<Uuid, String> = if suggestions.is_empty() {
        HashMap::new()
    } else {
        store.list_categories().await?.into_iter().map(|c| (c.id, c.path)).collect()
    };
    // Whose rule chose each category: the user's own, or one that came with the app.
    let builtin: HashMap<Uuid, bool> = if rows.iter().any(|t| t.rule_id.is_some()) {
        store.list_rules().await?.into_iter().map(|r| (r.id, r.builtin)).collect()
    } else {
        HashMap::new()
    };
    Ok(rows
        .into_iter()
        .map(|t| dto::Transaction {
            rule: t.rule_id.and_then(|id| Some(dto::RuleRef { id, builtin: *builtin.get(&id)? })),
            suggestion: suggestions.get(&t.id).filter(|_| t.category_id.is_none()).and_then(|s| {
                Some(dto::Suggestion {
                    category_id: s.category_id,
                    category: paths.get(&s.category_id)?.clone(),
                    like: s.like.clone(),
                })
            }),
            id: t.id,
            account_id: t.account_id,
            account_name: t.account_name,
            booking_date: t.booking_date,
            amount_minor: t.amount_minor,
            currency: t.currency,
            description: t.description,
            operation_type: t.operation_type,
            merchant: t.merchant,
            category_id: t.category_id,
            category: t.category,
            source: t.category_source.to_string(),
        })
        .collect())
}

pub async fn set_category(store: &Store, req: dto::SetCategory) -> Result<dto::ManualResult> {
    let category_path = match req.category_id {
        Some(id) => {
            Some(store.list_categories().await?.into_iter().find(|c| c.id == id).context("category not found")?.path)
        }
        None => None,
    };
    let outcome =
        categorise::set_category(store, &req.txn_id.to_string(), category_path.as_deref(), req.create_rule).await?;
    Ok(dto::ManualResult {
        merchant: outcome.merchant,
        rule: outcome.rule.map(|r| format!("{} {} '{}'", r.field, r.op, r.pattern)),
        summary: summary(outcome.summary),
    })
}

/// Categorises several transactions by hand in one go, then re-categorises once.
pub async fn set_categories(store: &Store, req: dto::SetCategories) -> Result<dto::CategoriseSummary> {
    let changes: Vec<(Uuid, Option<Uuid>)> = req.changes.iter().map(|c| (c.txn_id, c.category_id)).collect();
    Ok(summary(categorise::set_categories(store, &changes).await?))
}

pub async fn categorise_all(store: &Store) -> Result<dto::CategoriseSummary> {
    Ok(summary(categorise::categorise_all(store).await?))
}

pub async fn list_rules(store: &Store) -> Result<Vec<dto::Rule>> {
    let paths: HashMap<Uuid, String> = store.list_categories().await?.into_iter().map(|c| (c.id, c.path)).collect();
    let counts = store.rule_transaction_counts().await?;
    Ok(store
        .list_rules()
        .await?
        .into_iter()
        .map(|r| dto::Rule {
            id: r.id,
            short_id: short_id(r.id),
            priority: r.priority,
            field: r.field.to_string(),
            op: r.op.to_string(),
            pattern: r.pattern,
            direction: r.direction.to_string(),
            amount_min: r.amount_min,
            amount_max: r.amount_max,
            account_id: r.account_id,
            category: paths.get(&r.category_id).cloned().unwrap_or_default(),
            category_id: r.category_id,
            builtin: r.builtin,
            enabled: r.enabled,
            transactions: counts.get(&r.id).copied().unwrap_or(0),
        })
        .collect())
}

fn new_rule(d: dto::RuleDraft) -> Result<NewRule> {
    if d.pattern.trim().is_empty() {
        bail!("the pattern is empty");
    }
    Ok(NewRule {
        priority: d.priority,
        name: None,
        field: d.field.parse::<MatchField>()?,
        op: d.op.parse::<MatchOp>()?,
        pattern: d.pattern,
        direction: d.direction.parse::<Direction>()?,
        amount_min: d.amount_min.map(i64::abs),
        amount_max: d.amount_max.map(i64::abs),
        account_id: d.account_id,
        category_id: d.category_id,
        created_from_txn_id: None,
    })
}

pub async fn preview_rule(store: &Store, draft: dto::RuleDraft) -> Result<dto::RulePreview> {
    let matches = categorise::preview_rule(store, &new_rule(draft)?).await?;
    Ok(dto::RulePreview {
        count: matches.len(),
        manual: matches.iter().filter(|m| m.manual).count(),
        examples: matches
            .iter()
            .take(20)
            .map(|m| dto::PreviewRow {
                booking_date: m.row.booking_date,
                amount_minor: m.row.amount_minor,
                description: m.row.description_raw.clone(),
            })
            .collect(),
    })
}

pub async fn add_rule(store: &Store, draft: dto::RuleDraft) -> Result<dto::CategoriseSummary> {
    categorise::add_rule(store, new_rule(draft)?).await?;
    categorise_all(store).await
}

/// Replaces one of the user's rules, then re-categorises.
pub async fn update_rule(store: &Store, u: dto::RuleUpdate) -> Result<dto::CategoriseSummary> {
    categorise::update_rule(store, u.id, new_rule(u.draft)?).await?;
    categorise_all(store).await
}

/// Switches a rule on or off, then re-categorises.
pub async fn set_rule_enabled(store: &Store, req: dto::EnableRule) -> Result<dto::CategoriseSummary> {
    let rule = store.find_rule(&req.id.to_string()).await?;
    store.set_rule_enabled(rule.id, req.enabled).await?;
    categorise_all(store).await
}

/// Deletes a user rule or disables a built-in one, then re-categorises.
pub async fn delete_rule(store: &Store, id: Uuid) -> Result<dto::CategoriseSummary> {
    let rule = store.find_rule(&id.to_string()).await?;
    if rule.builtin {
        store.set_rule_enabled(rule.id, false).await?;
    } else {
        store.delete_rule(rule.id).await?;
    }
    categorise_all(store).await
}

fn parse_month(text: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(&format!("{text}-01"), "%Y-%m-%d").with_context(|| format!("'{text}' is not YYYY-MM"))
}

pub async fn budget_report(store: &Store, q: dto::BudgetQuery, today: NaiveDate) -> Result<dto::BudgetReport> {
    let r = budgets::budget_report(store, parse_month(&q.month)?, today).await?;
    Ok(dto::BudgetReport {
        month: r.month.format("%Y-%m").to_string(),
        elapsed: r.elapsed,
        lines: r
            .lines
            .into_iter()
            .map(|l| dto::BudgetLine {
                category_id: l.category_id,
                path: l.path,
                depth: l.depth,
                budget_minor: l.budget_minor,
                spent_minor: l.spent_minor,
                expected_minor: l.expected_minor,
                average_minor: l.average_minor,
                since: l.since.format("%Y-%m").to_string(),
                status: l.status.as_str().to_owned(),
            })
            .collect(),
        total_budget_minor: r.total_budget_minor,
        total_spent_minor: r.total_spent_minor,
        unbudgeted: r
            .unbudgeted
            .into_iter()
            .map(|u| dto::UnbudgetedLine {
                category_id: u.category_id,
                path: u.path,
                spent_minor: u.spent_minor,
                average_minor: u.average_minor,
            })
            .collect(),
        uncategorised_spent_minor: r.uncategorised_spent_minor,
        average_months: budgets::AVERAGE_MONTHS,
    })
}

pub async fn set_budget(store: &Store, req: dto::SetBudget) -> Result<()> {
    budgets::set_budget(store, req.category_id, parse_month(&req.from_month)?, req.amount_minor.abs()).await
}

pub async fn spending_report(store: &Store, q: dto::ReportQuery) -> Result<dto::Report> {
    let from = NaiveDate::parse_from_str(&format!("{}-01", q.from), "%Y-%m-%d")
        .with_context(|| format!("'{}' is not YYYY-MM", q.from))?;
    if q.months == 0 || q.months > 36 {
        bail!("months must be between 1 and 36");
    }
    let r = service_report(store, from, q.months).await?;
    Ok(dto::Report {
        months: r.months.iter().map(|m| m.format("%Y-%m").to_string()).collect(),
        rows: r
            .rows
            .into_iter()
            .map(|row| dto::ReportRow { category: row.category, per_month: row.per_month, total: row.total })
            .collect(),
        uncategorised: r.uncategorised,
        uncategorised_count: r.uncategorised_count,
        total_spending: r.total_spending,
        income: r.income,
    })
}

pub async fn bank_status(store: &Store, config: &AppConfig) -> Result<dto::BankStatus> {
    let now = Utc::now();
    let settings = match &config.bank_sync {
        Some(s) => dto::BankSettings {
            application_id: s.application_id.clone(),
            private_key_file: s.private_key_file.display().to_string(),
            redirect_url: s.redirect_url.clone(),
        },
        None => dto::BankSettings { redirect_url: bank::DEFAULT_REDIRECT_URL.into(), ..Default::default() },
    };
    let connections = bank::connections(store)
        .await?
        .into_iter()
        .map(|c| dto::BankConnection {
            id: c.id,
            active: bank::is_active(&c, now),
            valid_until: c.valid_until.map(|t| t.with_timezone(&Local).date_naive()),
            bank: c.bank_name,
            accounts: c
                .accounts
                .into_iter()
                .map(|a| dto::BankAccount {
                    id: a.id,
                    name: a.name,
                    iban_masked: a.iban_masked,
                    is_card: a.is_card,
                    currency: a.currency,
                    account_id: a.account_id,
                    shared: a.uid.is_some(),
                    last_synced_at: a.last_synced_at.map(|t| t.with_timezone(&Local).naive_local()),
                    last_error: a.last_error,
                    start_date: a.start_date,
                })
                .collect(),
        })
        .collect();
    Ok(dto::BankStatus { configured: config.bank_sync.is_some(), settings, connections })
}

pub fn save_bank_settings(paths: &ConfigPaths, s: dto::BankSettings) -> Result<()> {
    bank::save_settings(
        paths,
        BankSyncConfig {
            application_id: s.application_id,
            private_key_file: s.private_key_file.trim().into(),
            redirect_url: s.redirect_url,
            api_url: None,
        },
    )
}

pub async fn list_banks(config: &AppConfig, country: &str) -> Result<Vec<String>> {
    let (_, client) = bank::client(config)?;
    Ok(bank::available_banks(&client, country).await?.into_iter().map(|b| b.id.name).collect())
}

/// Returns the address of the bank's consent page.
pub async fn connect_bank(store: &Store, config: &AppConfig, request: dto::ConnectBank) -> Result<String> {
    let (settings, client) = bank::client(config)?;
    match request {
        dto::ConnectBank::New { bank: name, country } => {
            bank::start_connection(store, &client, settings, &BankId { name, country }).await
        }
        dto::ConnectBank::Renew { id } => bank::renew_connection(store, &client, settings, id).await,
    }
}

pub async fn finish_bank_connection(store: &Store, config: &AppConfig, address: &str) -> Result<()> {
    let (_, client) = bank::client(config)?;
    bank::finish_connection(store, &client, address).await.map(|_| ())
}

pub async fn link_bank_account(store: &Store, request: dto::LinkBankAccount) -> Result<()> {
    Ok(store.link_bank_account(request.bank_account_id, request.account_id, request.start_date).await?)
}

/// `false` if the consent couldn't be ended at the bank.
pub async fn disconnect_bank(store: &Store, config: &AppConfig, id: Uuid) -> Result<bool> {
    let client = bank::client(config).ok().map(|(_, client)| client);
    bank::disconnect(store, client.as_ref(), id).await
}

/// Without `force`, only accounts that are due; does nothing if bank sync
/// isn't set up on this computer.
pub async fn sync_banks(store: &Store, config: &AppConfig, force: bool) -> Result<dto::BankSyncResult> {
    if config.bank_sync.is_none() && !force {
        return Ok(dto::BankSyncResult::default());
    }
    let (_, client) = bank::client(config)?;
    let report = bank::sync(store, &client, config.instance_id, force).await?;
    let synced = || report.accounts.iter().filter_map(|a| a.result.as_ref().ok());
    Ok(dto::BankSyncResult {
        accounts: report.accounts.len(),
        failed: report.accounts.len() - synced().count(),
        inserted: report.inserted(),
        skipped: synced().map(|s| s.skipped).sum(),
    })
}

/// The latest imports, newest first.
pub async fn list_imports(store: &Store) -> Result<Vec<dto::PastImport>> {
    let names: HashMap<Uuid, String> = store.list_accounts().await?.into_iter().map(|a| (a.id, a.name)).collect();
    Ok(store
        .list_imports(IMPORT_HISTORY)
        .await?
        .into_iter()
        .map(|i| dto::PastImport {
            imported_at: i.imported_at.with_timezone(&Local).naive_local(),
            account: names.get(&i.account_id).cloned().unwrap_or_default(),
            source: i.source.to_string(),
            file_name: i.file_name,
            rows: i.row_count,
            inserted: i.inserted_count,
        })
        .collect())
}

pub async fn imported_data(store: &Store) -> Result<dto::ImportedData> {
    let d = store.imported_data().await?;
    Ok(dto::ImportedData {
        transactions: d.transactions,
        manual: d.manual,
        imports: d.imports,
        linked_accounts: d.linked_accounts,
    })
}

/// Returns the number of transactions deleted.
pub async fn clear_imported_data(store: &Store) -> Result<u64> {
    Ok(store.clear_imported_data().await?)
}
