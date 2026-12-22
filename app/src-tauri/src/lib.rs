//! Tauri backend: opens the database once at startup and exposes the
//! use cases of `pf-service` as commands for the Leptos UI.

pub mod api;
mod commands;

use pf_service::config::ConfigPaths;
use pf_service::{AppContext, logging};
use pf_storage::Store;
use tauri::Manager;

/// Shared by all commands. If the database couldn't be opened, `store` is
/// an error that every command returns, and the UI shows it.
pub struct AppState {
    pub ctx: Option<AppContext>,
    pub store: Result<Store, String>,
}

impl AppState {
    pub async fn open(url_override: Option<String>) -> Self {
        match AppContext::load(url_override) {
            Ok(ctx) => {
                let store = ctx.open_store().await.inspect_err(logging::log_error).map_err(|e| format!("{e:#}"));
                Self { ctx: Some(ctx), store }
            }
            Err(e) => {
                logging::log_error(&e);
                Self { ctx: None, store: Err(format!("{e:#}")) }
            }
        }
    }
}

pub fn run() {
    // A log that can't be written is no reason not to start.
    let _ = ConfigPaths::resolve().and_then(|p| logging::init(&p.log_dir, "app", env!("CARGO_PKG_VERSION")));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // Same configuration as the CLI: PF_DATABASE_URL, then the config file.
            let state = tauri::async_runtime::block_on(AppState::open(std::env::var("PF_DATABASE_URL").ok()));
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::list_accounts,
            commands::create_account,
            commands::list_formats,
            commands::pick_import_file,
            commands::import_file,
            commands::list_transactions,
            commands::list_categories,
            commands::create_category,
            commands::update_category,
            commands::category_usage,
            commands::set_category_archived,
            commands::delete_category,
            commands::set_category,
            commands::set_categories,
            commands::categorise_all,
            commands::list_rules,
            commands::preview_rule,
            commands::add_rule,
            commands::delete_rule,
            commands::update_rule,
            commands::set_rule_enabled,
            commands::update_account,
            commands::delete_account,
            commands::spending_report,
            commands::budget_report,
            commands::set_budget,
            commands::bank_status,
            commands::save_bank_settings,
            commands::pick_key_file,
            commands::list_banks,
            commands::connect_bank,
            commands::finish_bank_connection,
            commands::link_bank_account,
            commands::disconnect_bank,
            commands::sync_banks,
            commands::imported_data,
            commands::clear_imported_data,
            commands::open_log_folder,
            commands::open_link,
            commands::list_imports,
            commands::ui_crashed,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Personal Finance app");
}
