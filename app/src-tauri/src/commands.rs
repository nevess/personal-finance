//! Tauri command adapters: fetch the store from state, call `api`, turn
//! errors into strings for the UI.

use pf_api as dto;
use pf_service::config::redact_url;
use pf_storage::Store;
use tauri::State;
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

use crate::{AppState, api};

type CmdResult<T> = Result<T, String>;

fn store<'a>(state: &'a State<'_, AppState>) -> CmdResult<&'a Store> {
    state.store.as_ref().map_err(Clone::clone)
}

fn err(e: anyhow::Error) -> String {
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
