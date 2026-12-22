//! Tauri command adapters: fetch the store from state, call `api`, turn
//! errors into strings for the UI.

use pf_api as dto;
use pf_service::config::{AppConfig, ConfigPaths, redact_url};
use pf_service::logging;
use pf_storage::Store;
use tauri::State;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::{AppState, api};

type CmdResult<T> = Result<T, String>;

fn store<'a>(state: &'a State<'_, AppState>) -> CmdResult<&'a Store> {
    state.store.as_ref().map_err(Clone::clone)
}

/// The text for the UI; also goes to the log.
fn err(e: anyhow::Error) -> String {
    logging::log_error(&e);
    format!("{e:#}")
}

#[tauri::command]
pub async fn app_info(state: State<'_, AppState>) -> CmdResult<dto::AppInfo> {
    Ok(dto::AppInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        database: state.ctx.as_ref().map(|c| redact_url(&c.database_url)).unwrap_or_default(),
        backend: state.store.as_ref().map(|s| s.backend_name().to_owned()).unwrap_or_default(),
        instance_id: state.ctx.as_ref().map(|c| c.config.instance_id.to_string()).unwrap_or_default(),
        error: state.store.as_ref().err().cloned(),
    })
}

#[tauri::command]
pub async fn list_accounts(state: State<'_, AppState>) -> CmdResult<Vec<dto::Account>> {
    api::list_accounts(store(&state)?).await.map_err(err)
}

#[tauri::command]
pub async fn create_account(state: State<'_, AppState>, account: dto::NewAccount) -> CmdResult<dto::Account> {
    api::create_account(store(&state)?, account).await.map_err(err)
}

#[tauri::command]
pub async fn list_formats() -> CmdResult<Vec<dto::ImportFormat>> {
    Ok(api::list_formats())
}

/// Opens the native file picker. `None` if cancelled.
#[tauri::command]
pub async fn pick_import_file(app: tauri::AppHandle) -> CmdResult<Option<String>> {
    let picked = app
        .dialog()
        .file()
        .set_title("Choose a bank export")
        .add_filter("Bank exports", &["xls", "xml", "csv", "txt"])
        .add_filter("All files", &["*"])
        .blocking_pick_file();
    picked.map(|p| p.into_path().map(|p| p.to_string_lossy().into_owned()).map_err(|e| e.to_string())).transpose()
}

#[tauri::command]
pub async fn import_file(state: State<'_, AppState>, request: dto::ImportRequest) -> CmdResult<dto::ImportResult> {
    let instance_id = state.ctx.as_ref().map(|c| c.config.instance_id).unwrap_or_else(Uuid::nil);
    api::import_file(store(&state)?, instance_id, request).await.map_err(err)
}

#[tauri::command]
pub async fn list_transactions(state: State<'_, AppState>, query: dto::TxQuery) -> CmdResult<Vec<dto::Transaction>> {
    api::list_transactions(store(&state)?, query).await.map_err(err)
}

#[tauri::command]
pub async fn list_categories(state: State<'_, AppState>) -> CmdResult<Vec<dto::Category>> {
    api::list_categories(store(&state)?).await.map_err(err)
}

#[tauri::command]
pub async fn create_category(state: State<'_, AppState>, category: dto::NewCategory) -> CmdResult<dto::Category> {
    api::create_category(store(&state)?, category).await.map_err(err)
}

#[tauri::command]
pub async fn update_category(
    state: State<'_, AppState>,
    update: dto::CategoryUpdate,
) -> CmdResult<dto::CategoryUpdated> {
    api::update_category(store(&state)?, update).await.map_err(err)
}

#[tauri::command]
pub async fn category_usage(state: State<'_, AppState>, id: Uuid) -> CmdResult<dto::CategoryUsage> {
    api::category_usage(store(&state)?, id).await.map_err(err)
}

#[tauri::command]
pub async fn set_category_archived(
    state: State<'_, AppState>,
    request: dto::ArchiveCategory,
) -> CmdResult<dto::CategoriseSummary> {
    api::set_category_archived(store(&state)?, request).await.map_err(err)
}

#[tauri::command]
pub async fn delete_category(
    state: State<'_, AppState>,
    request: dto::DeleteCategory,
) -> CmdResult<dto::CategoriseSummary> {
    api::delete_category(store(&state)?, request).await.map_err(err)
}

#[tauri::command]
pub async fn set_category(state: State<'_, AppState>, request: dto::SetCategory) -> CmdResult<dto::ManualResult> {
    api::set_category(store(&state)?, request).await.map_err(err)
}

#[tauri::command]
pub async fn categorise_all(state: State<'_, AppState>) -> CmdResult<dto::CategoriseSummary> {
    api::categorise_all(store(&state)?).await.map_err(err)
}

#[tauri::command]
pub async fn set_categories(
    state: State<'_, AppState>,
    request: dto::SetCategories,
) -> CmdResult<dto::CategoriseSummary> {
    api::set_categories(store(&state)?, request).await.map_err(err)
}

#[tauri::command]
pub async fn list_rules(state: State<'_, AppState>) -> CmdResult<Vec<dto::Rule>> {
    api::list_rules(store(&state)?).await.map_err(err)
}

#[tauri::command]
pub async fn preview_rule(state: State<'_, AppState>, draft: dto::RuleDraft) -> CmdResult<dto::RulePreview> {
    api::preview_rule(store(&state)?, draft).await.map_err(err)
}

#[tauri::command]
pub async fn add_rule(state: State<'_, AppState>, draft: dto::RuleDraft) -> CmdResult<dto::CategoriseSummary> {
    api::add_rule(store(&state)?, draft).await.map_err(err)
}

#[tauri::command]
pub async fn delete_rule(state: State<'_, AppState>, id: Uuid) -> CmdResult<dto::CategoriseSummary> {
    api::delete_rule(store(&state)?, id).await.map_err(err)
}

#[tauri::command]
pub async fn update_rule(state: State<'_, AppState>, request: dto::RuleUpdate) -> CmdResult<dto::CategoriseSummary> {
    api::update_rule(store(&state)?, request).await.map_err(err)
}

#[tauri::command]
pub async fn set_rule_enabled(
    state: State<'_, AppState>,
    request: dto::EnableRule,
) -> CmdResult<dto::CategoriseSummary> {
    api::set_rule_enabled(store(&state)?, request).await.map_err(err)
}

#[tauri::command]
pub async fn update_account(state: State<'_, AppState>, request: dto::AccountUpdate) -> CmdResult<dto::Account> {
    api::update_account(store(&state)?, request).await.map_err(err)
}

#[tauri::command]
pub async fn delete_account(state: State<'_, AppState>, request: dto::DeleteAccount) -> CmdResult<()> {
    api::delete_account(store(&state)?, request).await.map_err(err)
}

#[tauri::command]
pub async fn budget_report(state: State<'_, AppState>, query: dto::BudgetQuery) -> CmdResult<dto::BudgetReport> {
    let today = chrono::Local::now().date_naive();
    api::budget_report(store(&state)?, query, today).await.map_err(err)
}

#[tauri::command]
pub async fn set_budget(state: State<'_, AppState>, request: dto::SetBudget) -> CmdResult<()> {
    api::set_budget(store(&state)?, request).await.map_err(err)
}

#[tauri::command]
pub async fn spending_report(state: State<'_, AppState>, query: dto::ReportQuery) -> CmdResult<dto::Report> {
    api::spending_report(store(&state)?, query).await.map_err(err)
}

/// Read again each time: bank sync can be set up while the app runs.
fn config(state: &State<'_, AppState>) -> CmdResult<AppConfig> {
    AppConfig::load_or_create(paths(state)?).map_err(err)
}

fn paths<'a>(state: &'a State<'_, AppState>) -> CmdResult<&'a ConfigPaths> {
    state.ctx.as_ref().map(|c| &c.paths).ok_or_else(|| "the configuration couldn't be read".to_owned())
}

#[tauri::command]
pub async fn bank_status(state: State<'_, AppState>) -> CmdResult<dto::BankStatus> {
    api::bank_status(store(&state)?, &config(&state)?).await.map_err(err)
}

#[tauri::command]
pub async fn save_bank_settings(state: State<'_, AppState>, settings: dto::BankSettings) -> CmdResult<()> {
    api::save_bank_settings(paths(&state)?, settings).map_err(err)
}

/// Opens the native file picker. `None` if cancelled.
#[tauri::command]
pub async fn pick_key_file(app: tauri::AppHandle) -> CmdResult<Option<String>> {
    let picked = app
        .dialog()
        .file()
        .set_title("Choose the private key")
        .add_filter("Private keys", &["pem", "key"])
        .add_filter("All files", &["*"])
        .blocking_pick_file();
    picked.map(|p| p.into_path().map(|p| p.to_string_lossy().into_owned()).map_err(|e| e.to_string())).transpose()
}

#[tauri::command]
pub async fn list_banks(state: State<'_, AppState>, country: String) -> CmdResult<Vec<String>> {
    api::list_banks(&config(&state)?, &country).await.map_err(err)
}

/// Opens the bank's consent page in the browser and returns its address.
#[tauri::command]
pub async fn connect_bank(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    request: dto::ConnectBank,
) -> CmdResult<String> {
    let url = api::connect_bank(store(&state)?, &config(&state)?, request).await.map_err(err)?;
    // If no browser opens, the UI still shows the address.
    let _ = app.opener().open_url(&url, None::<&str>);
    Ok(url)
}

#[tauri::command]
pub async fn finish_bank_connection(state: State<'_, AppState>, address: String) -> CmdResult<()> {
    api::finish_bank_connection(store(&state)?, &config(&state)?, &address).await.map_err(err)
}

#[tauri::command]
pub async fn link_bank_account(state: State<'_, AppState>, request: dto::LinkBankAccount) -> CmdResult<()> {
    api::link_bank_account(store(&state)?, request).await.map_err(err)
}

#[tauri::command]
pub async fn disconnect_bank(state: State<'_, AppState>, id: Uuid) -> CmdResult<bool> {
    api::disconnect_bank(store(&state)?, &config(&state)?, id).await.map_err(err)
}

#[tauri::command]
pub async fn sync_banks(state: State<'_, AppState>, force: bool) -> CmdResult<dto::BankSyncResult> {
    api::sync_banks(store(&state)?, &config(&state)?, force).await.map_err(err)
}

#[tauri::command]
pub async fn imported_data(state: State<'_, AppState>) -> CmdResult<dto::ImportedData> {
    api::imported_data(store(&state)?).await.map_err(err)
}

/// The UI asks for a typed confirmation first.
#[tauri::command]
pub async fn clear_imported_data(state: State<'_, AppState>) -> CmdResult<u64> {
    api::clear_imported_data(store(&state)?).await.map_err(err)
}

#[tauri::command]
pub async fn open_log_folder(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    let dir = &paths(&state)?.log_dir;
    app.opener().open_path(dir.to_string_lossy(), None::<&str>).map_err(|e| err(e.into()))
}

#[tauri::command]
pub async fn list_imports(state: State<'_, AppState>) -> CmdResult<Vec<dto::PastImport>> {
    api::list_imports(store(&state)?).await.map_err(err)
}

/// Opens a web page in the browser again: the bank's consent page, when the
/// first attempt went unnoticed. Web addresses only.
#[tauri::command]
pub fn open_link(app: tauri::AppHandle, url: String) -> CmdResult<()> {
    if !url.starts_with("https://") {
        return Err("only https addresses can be opened".into());
    }
    app.opener().open_url(&url, None::<&str>).map_err(|e| e.to_string())
}

/// The UI stopped working; `place` is the source file and line.
#[tauri::command]
pub fn ui_crashed(place: String) {
    tracing::error!("crash in the UI at {}", place.chars().take(200).collect::<String>());
}
