//! Calls into the Tauri backend (`window.__TAURI__.core.invoke`, enabled by
//! `withGlobalTauri`) and the typed wrappers for each command.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use pf_api::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = ["window", "__TAURI__", "core"], js_name = invoke)]
    async fn tauri_invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
}

#[wasm_bindgen]
extern "C" {
    // Not async: after a panic nothing would be left to drive a future.
    #[wasm_bindgen(catch, js_namespace = ["window", "__TAURI__", "core"], js_name = invoke)]
    fn tauri_send(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
}

/// Tells the backend, which writes the log, that the UI panicked.
pub fn report_crash(place: &str) {
    let args = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&args, &"place".into(), &place.into());
    let _ = tauri_send("ui_crashed", args.into());
}

fn js_error(e: JsValue) -> String {
    if let Some(s) = e.as_string() {
        return s;
    }
    js_sys::Reflect::get(&e, &"message".into())
        .ok()
        .and_then(|m| m.as_string())
        .map(|m| format!("{m} (is the app running inside Tauri?)"))
        .unwrap_or_else(|| format!("{e:?}"))
}

/// Invokes `cmd` with `{ key: value }` (or `{}` without a key).
async fn call<V: Serialize, R: DeserializeOwned>(cmd: &str, arg: Option<(&str, &V)>) -> Result<R, String> {
    let serializer = serde_wasm_bindgen::Serializer::json_compatible();
    let args = js_sys::Object::new();
    if let Some((key, value)) = arg {
        let value = value.serialize(&serializer).map_err(|e| e.to_string())?;
        js_sys::Reflect::set(&args, &key.into(), &value).map_err(js_error)?;
    }
    let result = tauri_invoke(cmd, args.into()).await.map_err(js_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| e.to_string())
}

async fn call0<R: DeserializeOwned>(cmd: &str) -> Result<R, String> {
    call::<(), R>(cmd, None).await
}

pub async fn app_info() -> Result<AppInfo, String> {
    call0("app_info").await
}
pub async fn list_accounts() -> Result<Vec<Account>, String> {
    call0("list_accounts").await
}
pub async fn create_account(account: NewAccount) -> Result<Account, String> {
    call("create_account", Some(("account", &account))).await
}
pub async fn list_formats() -> Result<Vec<ImportFormat>, String> {
    call0("list_formats").await
}
pub async fn pick_import_file() -> Result<Option<String>, String> {
    call0("pick_import_file").await
}
pub async fn import_file(request: ImportRequest) -> Result<ImportResult, String> {
    call("import_file", Some(("request", &request))).await
}
pub async fn list_transactions(query: TxQuery) -> Result<Vec<Transaction>, String> {
    call("list_transactions", Some(("query", &query))).await
}
pub async fn list_categories() -> Result<Vec<Category>, String> {
    call0("list_categories").await
}
pub async fn create_category(category: NewCategory) -> Result<Category, String> {
    call("create_category", Some(("category", &category))).await
}
pub async fn update_category(update: CategoryUpdate) -> Result<CategoryUpdated, String> {
    call("update_category", Some(("update", &update))).await
}
pub async fn category_usage(id: Uuid) -> Result<CategoryUsage, String> {
    call("category_usage", Some(("id", &id))).await
}
pub async fn set_category_archived(request: ArchiveCategory) -> Result<CategoriseSummary, String> {
    call("set_category_archived", Some(("request", &request))).await
}
pub async fn delete_category(request: DeleteCategory) -> Result<CategoriseSummary, String> {
    call("delete_category", Some(("request", &request))).await
}
pub async fn set_category(request: SetCategory) -> Result<ManualResult, String> {
    call("set_category", Some(("request", &request))).await
}
pub async fn set_categories(request: SetCategories) -> Result<CategoriseSummary, String> {
    call("set_categories", Some(("request", &request))).await
}
pub async fn categorise_all() -> Result<CategoriseSummary, String> {
    call0("categorise_all").await
}
pub async fn list_rules() -> Result<Vec<Rule>, String> {
    call0("list_rules").await
}
pub async fn preview_rule(draft: RuleDraft) -> Result<RulePreview, String> {
    call("preview_rule", Some(("draft", &draft))).await
}
pub async fn add_rule(draft: RuleDraft) -> Result<CategoriseSummary, String> {
    call("add_rule", Some(("draft", &draft))).await
}
pub async fn delete_rule(id: Uuid) -> Result<CategoriseSummary, String> {
    call("delete_rule", Some(("id", &id))).await
}
pub async fn update_rule(request: RuleUpdate) -> Result<CategoriseSummary, String> {
    call("update_rule", Some(("request", &request))).await
}
pub async fn set_rule_enabled(request: EnableRule) -> Result<CategoriseSummary, String> {
    call("set_rule_enabled", Some(("request", &request))).await
}
pub async fn update_account(request: AccountUpdate) -> Result<Account, String> {
    call("update_account", Some(("request", &request))).await
}
pub async fn delete_account(request: DeleteAccount) -> Result<(), String> {
    call("delete_account", Some(("request", &request))).await
}
pub async fn budget_report(query: BudgetQuery) -> Result<BudgetReport, String> {
    call("budget_report", Some(("query", &query))).await
}
pub async fn set_budget(request: SetBudget) -> Result<(), String> {
    call("set_budget", Some(("request", &request))).await
}
pub async fn bank_status() -> Result<BankStatus, String> {
    call0("bank_status").await
}
pub async fn save_bank_settings(settings: BankSettings) -> Result<(), String> {
    call("save_bank_settings", Some(("settings", &settings))).await
}
pub async fn pick_key_file() -> Result<Option<String>, String> {
    call0("pick_key_file").await
}
pub async fn list_banks(country: &str) -> Result<Vec<String>, String> {
    call("list_banks", Some(("country", &country))).await
}
pub async fn connect_bank(request: ConnectBank) -> Result<String, String> {
    call("connect_bank", Some(("request", &request))).await
}
pub async fn finish_bank_connection(address: String) -> Result<(), String> {
    call("finish_bank_connection", Some(("address", &address))).await
}
pub async fn link_bank_account(request: LinkBankAccount) -> Result<(), String> {
    call("link_bank_account", Some(("request", &request))).await
}
pub async fn disconnect_bank(id: Uuid) -> Result<bool, String> {
    call("disconnect_bank", Some(("id", &id))).await
}
pub async fn sync_banks(force: bool) -> Result<BankSyncResult, String> {
    call("sync_banks", Some(("force", &force))).await
}
pub async fn imported_data() -> Result<ImportedData, String> {
    call0("imported_data").await
}
pub async fn list_imports() -> Result<Vec<PastImport>, String> {
    call0("list_imports").await
}
pub async fn open_link(url: String) -> Result<(), String> {
    call("open_link", Some(("url", &url))).await
}

/// Keeps a file-drop listener alive; dropping it stops listening.
pub struct FileDrop {
    _on_drop: Closure<dyn Fn(JsValue)>,
    /// Tauri's "stop listening", once it has answered; `stopped` if that came too late.
    unlisten: Rc<RefCell<Option<js_sys::Function>>>,
    stopped: Rc<Cell<bool>>,
}

impl Drop for FileDrop {
    fn drop(&mut self) {
        self.stopped.set(true);
        if let Some(unlisten) = self.unlisten.borrow_mut().take() {
            let _ = unlisten.call0(&JsValue::NULL);
        }
    }
}

/// Calls `on_drop` with the path of a file dropped on the window. Tauri
/// reports the path; a web page alone never learns it. `None` outside Tauri.
pub fn on_file_drop(on_drop: impl Fn(String) + 'static) -> Option<FileDrop> {
    let get = |target: &JsValue, key: &str| js_sys::Reflect::get(target, &key.into()).ok();
    let event = get(&get(&web_sys::window()?.into(), "__TAURI__")?, "event")?;
    let listen = get(&event, "listen")?.dyn_into::<js_sys::Function>().ok()?;
    let handler = Closure::<dyn Fn(JsValue)>::new(move |event: JsValue| {
        let paths = get(&event, "payload").and_then(|payload| get(&payload, "paths"));
        if let Some(path) = paths.and_then(|paths| js_sys::Array::from(&paths).get(0).as_string()) {
            on_drop(path);
        }
    });
    let promise = listen.call2(&event, &"tauri://drag-drop".into(), handler.as_ref()).ok()?;
    let (unlisten, stopped) = (Rc::new(RefCell::new(None)), Rc::new(Cell::new(false)));
    wasm_bindgen_futures::spawn_local({
        let (unlisten, stopped) = (unlisten.clone(), stopped.clone());
        async move {
            let Ok(answer) = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::from(promise)).await else { return };
            let Ok(stop) = answer.dyn_into::<js_sys::Function>() else { return };
            if stopped.get() {
                let _ = stop.call0(&JsValue::NULL);
            } else {
                *unlisten.borrow_mut() = Some(stop);
            }
        }
    });
    Some(FileDrop { _on_drop: handler, unlisten, stopped })
}

/// Puts text on the clipboard; `false` where the webview won't allow it.
pub fn copy_text(text: &str) -> bool {
    let Some(window) = web_sys::window() else { return false };
    let clipboard = js_sys::Reflect::get(&window.navigator(), &"clipboard".into()).unwrap_or(JsValue::UNDEFINED);
    let write =
        js_sys::Reflect::get(&clipboard, &"writeText".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    write.is_some_and(|write| write.call1(&clipboard, &text.into()).is_ok())
}

pub async fn open_log_folder() -> Result<(), String> {
    call0("open_log_folder").await
}
pub async fn clear_imported_data() -> Result<u64, String> {
    call0("clear_imported_data").await
}
pub async fn spending_report(query: ReportQuery) -> Result<Report, String> {
    call("spending_report", Some(("query", &query))).await
}
