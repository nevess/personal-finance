//! Bank sync end to end: the real HTTP client against a local fake of the
//! Enable Banking API, and a temporary SQLite database.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{Duration, NaiveDate, Utc};
use pf_domain::AccountType;
use pf_openbanking::BankId;
use pf_service::bank::{self, Client};
use pf_service::config::{AppConfig, BankSyncConfig, ConfigPaths, open_store, sqlite_url};
use pf_service::import::{ImportReport, ImportRequest, import_file, load_format};
use pf_storage::{AccountRecord, NewAccount, Store, TxFilter};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

#[derive(Default)]
struct Fake {
    /// Next answers to `GET …/transactions`: (status, body).
    transactions: VecDeque<(u16, Value)>,
    /// "METHOD /path?query" of every request.
    requests: Vec<String>,
    last_state: String,
    sessions: u32,
}

type Shared = Arc<Mutex<Fake>>;

fn answer(fake: &mut Fake, method: &str, target: &str, body: &Value) -> (u16, Value) {
    fake.requests.push(format!("{method} {target}"));
    let path = target.split('?').next().unwrap();
    match (method, path) {
        ("GET", "/aspsps") => (
            200,
            json!({ "aspsps": [{ "name": "Banco Teste", "country": "PT", "maximum_consent_validity": 7_776_000 }] }),
        ),
        ("POST", "/auth") => {
            fake.last_state = body["state"].as_str().unwrap().to_owned();
            assert_eq!(body["aspsp"], json!({ "name": "Banco Teste", "country": "PT" }));
            (200, json!({ "url": "https://bank.example/consent" }))
        }
        ("POST", "/sessions") => {
            fake.sessions += 1;
            let n = fake.sessions;
            (
                200,
                json!({
                    "session_id": format!("session-{n}"),
                    "access": { "valid_until": (Utc::now() + Duration::days(90)).to_rfc3339() },
                    "accounts": [{ "uid": format!("uid-{n}"), "identification_hash": "hash", "currency": "EUR",
                                   "account_id": { "iban": "PT50000000000000000001234" }, "product": "Conta Ordem" }],
                }),
            )
        }
        ("GET", _) if path.ends_with("/transactions") => fake.transactions.pop_front().expect("unexpected fetch"),
        ("DELETE", _) => (200, json!({ "message": "OK" })),
        _ => (404, json!({ "message": "not found" })),
    }
}

async fn start_fake() -> (Shared, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let fake = Shared::default();
    let shared = fake.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let (head, body) = loop {
                let mut buf = [0; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                data.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&data).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    assert!(n > 0, "connection closed early");
                    continue;
                };
                let length = head
                    .lines()
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse().ok())
                    .unwrap_or(0);
                if body.len() >= length {
                    break (head.to_owned(), body.to_owned());
                }
            };
            assert!(head.to_ascii_lowercase().contains("authorization: bearer ey"), "every request is signed");
            let mut line = head.lines().next().unwrap().split(' ');
            let (method, target) = (line.next().unwrap(), line.next().unwrap());
            let body = serde_json::from_str(&body).unwrap_or(Value::Null);
            let (status, reply) = answer(&mut shared.lock().unwrap(), method, target, &body);
            let reply = reply.to_string();
            let response = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (fake, address)
}

const SIGNED_FORMAT: &str = r#"
delimiter = ";"
date_column = "Data"
date_format = "%d-%m-%Y"
description_columns = ["Descricao"]
decimal_separator = ","
[amount]
kind = "single"
column = "Valor"
"#;

struct Setup {
    fake: Shared,
    store: Store,
    settings: BankSyncConfig,
    client: Client,
    account: AccountRecord,
    dir: tempfile::TempDir,
}

fn key_file() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../openbanking/tests/data/test-only-key.pem")
}

impl Setup {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (fake, address) = start_fake().await;
        let store = open_store(&sqlite_url(&dir.path().join("pf.db"))).await.unwrap();
        let account = store
            .create_account(NewAccount {
                name: "Conta".into(),
                institution: "Banco Teste".into(),
                account_type: AccountType::Current,
                currency: "EUR".into(),
                iban_masked: None,
            })
            .await
            .unwrap();
        let settings = BankSyncConfig {
            application_id: "app".into(),
            private_key_file: key_file(),
            redirect_url: bank::DEFAULT_REDIRECT_URL.into(),
            api_url: Some(address),
        };
        let config = AppConfig { instance_id: Uuid::now_v7(), database_url: None, bank_sync: Some(settings.clone()) };
        let client = bank::client(&config).unwrap().1.with_retry_waits(vec![std::time::Duration::ZERO; 3]);
        Self { fake, store, settings, client, account, dir }
    }

    /// Connects the bank and links its account.
    async fn connected() -> Self {
        let s = Self::new().await;
        let bank = BankId { name: "Banco Teste".into(), country: "PT".into() };
        bank::start_connection(&s.store, &s.client, &s.settings, &bank).await.unwrap();
        let connection = s.finish().await;
        s.store.link_bank_account(connection.accounts[0].id, Some(s.account.id), None).await.unwrap();
        s
    }

    async fn finish(&self) -> pf_storage::BankConnectionRecord {
        let address = format!("https://localhost/personal-finance?state={}&code=c", self.state());
        bank::finish_connection(&self.store, &self.client, &address).await.unwrap()
    }

    fn state(&self) -> String {
        self.fake.lock().unwrap().last_state.clone()
    }

    fn reply(&self, status: u16, body: Value) {
        self.fake.lock().unwrap().transactions.push_back((status, body));
    }

    fn fetches(&self) -> Vec<String> {
        let fake = self.fake.lock().unwrap();
        fake.requests.iter().filter(|r| r.contains("/transactions")).cloned().collect()
    }

    async fn sync(&self, force: bool) -> bank::SyncReport {
        bank::sync(&self.store, &self.client, Uuid::now_v7(), force).await.unwrap()
    }

    async fn stored(&self) -> usize {
        self.store.list_transactions(&TxFilter::default()).await.unwrap().len()
    }

    async fn connection(&self) -> pf_storage::BankConnectionRecord {
        bank::connections(&self.store).await.unwrap().remove(0)
    }
}

fn debit(date: &str, amount: &str, text: &str) -> Value {
    json!({ "transaction_amount": { "currency": "EUR", "amount": amount }, "credit_debit_indicator": "DBIT",
            "status": "BOOK", "booking_date": date, "remittance_information": [text] })
}

fn page(transactions: &[Value], next: Option<&str>) -> Value {
    json!({ "transactions": transactions, "continuation_key": next })
}

#[tokio::test]
async fn connects_links_and_syncs() {
    let s = Setup::connected().await;
    let connection = s.connection().await;
    assert_eq!(connection.accounts[0].iban_masked.as_deref(), Some("…1234"), "the full IBAN isn't stored");

    // First sync: everything the bank has, across pages (one of them empty).
    let first = [debit("2026-12-01", "5.00", "CAFE"), debit("2026-12-01", "5.00", "CAFE")];
    s.reply(200, page(&first, Some("k 1")));
    s.reply(200, page(&[], Some("k2")));
    s.reply(200, page(&[debit("2026-12-02", "62.45", "COMPRA PINGO DOCE")], None));
    let report = s.sync(false).await;
    assert_eq!(report.accounts[0].result.as_ref().unwrap().inserted, 3);
    assert!(report.categorised.is_some());
    let fetches = s.fetches();
    assert_eq!(fetches[0], "GET /accounts/uid-1/transactions?strategy=longest");
    assert_eq!(fetches[1], "GET /accounts/uid-1/transactions?strategy=longest&continuation_key=k+1");

    // Not due again yet, unless asked to; then only recent days, no duplicates.
    assert!(s.sync(false).await.accounts.is_empty());
    s.reply(200, page(&first, None));
    assert_eq!(s.sync(true).await.inserted(), 0);
    let from = (Utc::now() - Duration::days(10)).date_naive();
    assert_eq!(s.fetches()[3], format!("GET /accounts/uid-1/transactions?date_from={from}"));
    assert_eq!(s.stored().await, 3);
}

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

#[tokio::test]
async fn syncs_from_the_chosen_day() {
    let s = Setup::connected().await;
    let id = s.connection().await.accounts[0].id;
    let start = async |date: Option<NaiveDate>| {
        s.store.link_bank_account(id, Some(s.account.id), date).await.unwrap();
    };
    let last_synced = async || s.connection().await.accounts[0].last_synced_at;
    let rows = [
        debit("2026-11-30", "3.00", "OLDER"),
        debit("2026-12-10", "4.00", "OLD"),
        debit("2026-12-15", "5.00", "FIRST DAY"),
    ];
    let longest = "GET /accounts/uid-1/transactions?strategy=longest";

    // The bank is asked for that day on; anything earlier it sends is ignored.
    start(Some(day("2026-12-15"))).await;
    s.reply(200, page(&rows, None));
    assert_eq!(s.sync(false).await.inserted(), 1);
    assert_eq!(s.fetches()[0], "GET /accounts/uid-1/transactions?date_from=2026-12-15");

    // The days fetched again never reach back past it.
    let recent = Utc::now().date_naive() - Duration::days(2);
    start(Some(recent)).await;
    assert!(last_synced().await.is_some(), "a later day needs no full sync");
    s.reply(200, page(&rows, None));
    assert_eq!(s.sync(true).await.inserted(), 0);
    assert_eq!(s.fetches()[1], format!("GET /accounts/uid-1/transactions?date_from={recent}"));
    assert_eq!(s.stored().await, 1, "what is stored stays");

    // An earlier day is due at once, and brings what was left out.
    start(Some(day("2026-12-01"))).await;
    s.reply(200, page(&rows, None));
    assert_eq!(s.sync(false).await.inserted(), 1);
    assert_eq!(s.fetches()[2], "GET /accounts/uid-1/transactions?date_from=2026-12-01");
    start(None).await;
    s.reply(200, page(&rows, None));
    assert_eq!(s.sync(false).await.inserted(), 1);
    assert_eq!(s.fetches()[3], longest);

    // A sync that ran for another start day doesn't count.
    start(Some(day("2026-12-01"))).await;
    start(None).await;
    s.store.bank_sync_succeeded(id, s.account.id, Some(day("2026-12-01")), Utc::now()).await.unwrap();
    assert_eq!(last_synced().await, None);

    // Unlinking forgets the day.
    start(Some(day("2026-12-01"))).await;
    s.store.link_bank_account(id, None, Some(day("2026-12-01"))).await.unwrap();
    assert_eq!(s.connection().await.accounts[0].start_date, None);
}

#[tokio::test]
async fn renewing_keeps_the_start_day() {
    let s = Setup::connected().await;
    let connection = s.connection().await;
    let start = Some(day("2026-12-15"));
    s.store.link_bank_account(connection.accounts[0].id, Some(s.account.id), start).await.unwrap();
    bank::renew_connection(&s.store, &s.client, &s.settings, connection.id).await.unwrap();
    assert_eq!(s.finish().await.accounts[0].start_date, start);
}

#[tokio::test]
async fn imports_a_file_from_the_chosen_day() {
    let s = Setup::new().await;
    let csv = "Data;Descricao;Valor\n30-11-2026;OLD;-3,00\n01-12-2026;CAFE;-5,00\n02-12-2026;RENDA;-400,00\n";
    let file = s.dir.path().join("x.csv");
    std::fs::write(&file, csv).unwrap();
    let format_file = s.dir.path().join("x.toml");
    std::fs::write(&format_file, SIGNED_FORMAT).unwrap();
    let format = load_format(format_file.to_str().unwrap()).unwrap();
    let import = |start_date, dry_run| {
        let request =
            ImportRequest { account: &s.account, file: &file, format: &format, start_date, dry_run, force: false };
        import_file(&s.store, Uuid::nil(), request)
    };
    let first = Some(day("2026-12-01"));

    let ImportReport::DryRun { transactions, before_start, .. } = import(first, true).await.unwrap() else { panic!() };
    assert_eq!((transactions.len(), before_start), (2, 1), "the start day itself is included");
    let ImportReport::Imported { outcome, before_start, .. } = import(first, false).await.unwrap() else { panic!() };
    assert_eq!((outcome.total, outcome.inserted, before_start), (2, 2, 1));

    // Nothing new from the same day or a later one, but there is from before it.
    for start in [first, Some(day("2026-12-02"))] {
        assert!(matches!(import(start, false).await.unwrap(), ImportReport::AlreadyImported(_)));
    }
    let ImportReport::Imported { outcome, .. } = import(None, false).await.unwrap() else { panic!() };
    assert_eq!((outcome.total, outcome.inserted), (3, 1));
    assert!(matches!(import(first, false).await.unwrap(), ImportReport::AlreadyImported(_)));
}

#[tokio::test]
async fn files_and_sync_do_not_duplicate_each_other() {
    let s = Setup::connected().await;
    let format = load_format(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples/formats/generic-pt-debit-credit.toml")
            .to_str()
            .unwrap(),
    )
    .unwrap();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sample-statement.csv");
    let import = |force| {
        import_file(
            &s.store,
            Uuid::nil(),
            ImportRequest {
                account: &s.account,
                file: &file,
                format: &format,
                start_date: None,
                dry_run: false,
                force,
            },
        )
    };
    let ImportReport::Imported { outcome, .. } = import(false).await.unwrap() else { panic!() };
    assert!(outcome.inserted > 0);

    // The bank reports the same transactions in other words, plus one more
    // that has the same day and amount as an existing one.
    let imported = s.store.list_transactions(&TxFilter::default()).await.unwrap();
    let as_api = |t: &pf_storage::TransactionRecord, text: &str| {
        let cents = t.amount_minor.abs();
        let mut v = debit(&t.booking_date.to_string(), &format!("{}.{:02}", cents / 100, cents % 100), text);
        v["credit_debit_indicator"] = json!(if t.amount_minor < 0 { "DBIT" } else { "CRDT" });
        v
    };
    let mut same: Vec<Value> = imported.iter().enumerate().map(|(i, t)| as_api(t, &format!("API {i}"))).collect();
    same.push(as_api(&imported[0], "ANOTHER ONE"));
    s.reply(200, page(&same, None));
    assert_eq!(s.sync(true).await.inserted(), 1);
    s.reply(200, page(&same, None));
    assert_eq!(s.sync(true).await.inserted(), 0, "stable when repeated");

    let ImportReport::Imported { outcome: again, .. } = import(true).await.unwrap() else { panic!() };
    assert_eq!((again.inserted, again.total), (0, outcome.total));
    assert_eq!(s.stored().await, imported.len() + 1);
}

#[tokio::test]
async fn importing_a_file_after_syncing_adds_nothing() {
    let s = Setup::connected().await;
    let csv = "Data;Descricao;Valor\n01-12-2026;CAFE CENTRAL;-5,00\n02-12-2026;RENDA;-400,00\n";
    let file = s.dir.path().join("x.csv");
    std::fs::write(&file, csv).unwrap();
    let format_file = s.dir.path().join("x.toml");
    std::fs::write(&format_file, SIGNED_FORMAT).unwrap();
    s.reply(200, page(&[debit("2026-12-01", "5.00", "Compra cafe")], None));
    assert_eq!(s.sync(false).await.inserted(), 1);

    let format = load_format(format_file.to_str().unwrap()).unwrap();
    let request = ImportRequest {
        account: &s.account,
        file: &file,
        format: &format,
        start_date: None,
        dry_run: false,
        force: false,
    };
    let ImportReport::Imported { outcome, .. } = import_file(&s.store, Uuid::nil(), request).await.unwrap() else {
        panic!()
    };
    assert_eq!((outcome.total, outcome.inserted), (2, 1), "only the rent is new");
}

#[tokio::test]
async fn expired_consent_is_renewed_and_keeps_the_link() {
    let s = Setup::connected().await;
    s.reply(401, json!({ "code": 401, "message": "Session is expired", "error": "EXPIRED_SESSION" }));
    let report = s.sync(false).await;
    assert!(report.accounts[0].result.as_ref().unwrap_err().contains("Session is expired"));
    let connection = s.connection().await;
    assert!(!bank::is_active(&connection, Utc::now()));
    assert!(s.sync(true).await.accounts.is_empty(), "nothing to try until it is renewed");

    bank::renew_connection(&s.store, &s.client, &s.settings, connection.id).await.unwrap();
    let renewed = s.finish().await;
    assert_eq!(renewed.id, connection.id);
    assert_eq!(renewed.accounts.len(), 1);
    assert_eq!(renewed.accounts[0].account_id, Some(s.account.id));
    assert_eq!(renewed.accounts[0].last_error, None);
    s.reply(200, page(&[debit("2026-12-01", "5.00", "CAFE")], None));
    assert_eq!(s.sync(false).await.inserted(), 1);
    assert!(s.fetches().last().unwrap().contains("uid-2"), "uses the new session's account id");
}

#[tokio::test]
async fn failures_are_recorded_and_retried_later() {
    let s = Setup::connected().await;
    let hours_to_next = |c: pf_storage::BankConnectionRecord| {
        (c.accounts[0].next_sync_at.unwrap() - Utc::now()).num_minutes() as f64 / 60.0
    };
    s.reply(429, json!({ "message": "Limit", "error": "ASPSP_RATE_LIMIT_EXCEEDED" }));
    assert!(s.sync(false).await.accounts[0].result.is_err());
    assert!(hours_to_next(s.connection().await) > 5.0, "the daily limit needs a long wait");

    s.reply(500, json!("oops"));
    assert!(s.sync(true).await.accounts[0].result.is_err());
    let c = s.connection().await;
    assert!(c.accounts[0].last_error.is_some() && bank::is_active(&c, Utc::now()));
    assert!(hours_to_next(c) <= 1.0);

    // Too far back for the bank: falls back to what it has.
    s.reply(200, page(&[], None));
    s.sync(true).await;
    s.reply(422, json!({ "message": "Period", "error": "WRONG_TRANSACTIONS_PERIOD" }));
    s.reply(200, page(&[debit("2026-12-01", "5.00", "CAFE")], None));
    assert_eq!(s.sync(true).await.inserted(), 1);
    assert!(s.fetches().last().unwrap().ends_with("&strategy=longest"));
    assert_eq!(s.connection().await.accounts[0].last_error, None);
}

#[tokio::test]
async fn retries_a_page_when_the_bank_fails_for_a_moment() {
    let s = Setup::connected().await;
    let down = || {
        json!({ "code": 400, "message": "Error interacting with ASPSP", "error": "ASPSP_ERROR",
                "detail": { "message": "Service unavailable", "error_name": "HttpException" } })
    };
    s.reply(200, page(&[debit("2026-12-02", "5.00", "CAFE")], Some("k2")));
    s.reply(400, down());
    s.reply(400, down());
    s.reply(200, page(&[debit("2026-12-01", "6.00", "CAFE")], None));
    assert_eq!(s.sync(false).await.inserted(), 2);
    let fetches = s.fetches();
    assert_eq!(fetches.len(), 4);
    assert!(fetches[1..].iter().all(|f| f.ends_with("continuation_key=k2")), "only the failed page is repeated");

    // It doesn't go on forever, and says what the bank said.
    (0..4).for_each(|_| s.reply(400, down()));
    let report = s.sync(true).await;
    let error = report.accounts[0].result.as_ref().unwrap_err();
    assert_eq!(error, "Error interacting with ASPSP: Service unavailable (ASPSP_ERROR)");
    assert_eq!(s.fetches().len(), 8);
}

#[tokio::test]
async fn refuses_wrong_answers_and_links() {
    let s = Setup::connected().await;
    let used = s.state();
    let s = &s;
    let error = |address: String| async move {
        bank::finish_connection(&s.store, &s.client, &address).await.unwrap_err().to_string()
    };
    assert!(error("https://localhost/personal-finance".into()).await.contains("whole address"));
    assert!(error(format!("https://localhost/x?state={used}&code=c")).await.contains("already finished"));
    let connection = s.connection().await;
    bank::renew_connection(&s.store, &s.client, &s.settings, connection.id).await.unwrap();
    let denied = format!("https://localhost/x?state={}&error=access_denied", s.state());
    assert!(error(denied).await.contains("access_denied"));

    let dollars = s
        .store
        .create_account(NewAccount {
            name: "USD".into(),
            institution: "X".into(),
            account_type: AccountType::Current,
            currency: "USD".into(),
            iban_masked: None,
        })
        .await
        .unwrap();
    assert!(s.store.link_bank_account(connection.accounts[0].id, Some(dollars.id), None).await.is_err());

    assert!(bank::disconnect(&s.store, Some(&s.client), connection.id).await.unwrap());
    assert!(bank::connections(&s.store).await.unwrap().is_empty());
    assert_eq!(s.fake.lock().unwrap().requests.last().unwrap(), "DELETE /sessions/session-1");
}

#[test]
fn settings_are_checked_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ConfigPaths {
        config_file: dir.path().join("config.toml"),
        default_db_file: dir.path().join("pf.db"),
        log_dir: dir.path().join("logs"),
    };
    let settings = |id: &str, key: &Path| BankSyncConfig {
        application_id: id.into(),
        private_key_file: key.into(),
        redirect_url: bank::DEFAULT_REDIRECT_URL.into(),
        api_url: None,
    };
    assert!(bank::save_settings(&paths, settings(" ", &key_file())).is_err());
    assert!(bank::save_settings(&paths, settings("app", Path::new("missing.pem"))).is_err());
    assert!(bank::client(&AppConfig::load_or_create(&paths).unwrap()).is_err(), "nothing was saved");
    bank::save_settings(&paths, settings(" app ", &key_file())).unwrap();
    let saved = AppConfig::load_or_create(&paths).unwrap();
    assert_eq!(saved.bank_sync, Some(settings("app", &key_file())));
}

#[tokio::test]
async fn clearing_removes_only_imported_data() {
    let s = Setup::connected().await;
    let rows = [debit("2026-12-01", "5.00", "COMPRA MB CARTAO **** 111* CAFE X        1000-001 LISB")];
    s.reply(200, page(&rows, None));
    s.sync(false).await;
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sample-statement.csv");
    let format = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/formats/generic-pt-debit-credit.toml");
    let format = load_format(format.to_str().unwrap()).unwrap();
    let import = || {
        let request = ImportRequest {
            account: &s.account,
            file: &file,
            format: &format,
            start_date: None,
            dry_run: false,
            force: false,
        };
        import_file(&s.store, Uuid::nil(), request)
    };
    import().await.unwrap();

    // My own work: a category, a rule made from a transaction, a remembered merchant, a budget.
    let category = s
        .store
        .create_category(pf_storage::NewCategory { name: "Minha".into(), parent_id: None, kind: None })
        .await
        .unwrap();
    let cafe = s.store.list_transactions(&TxFilter::default()).await.unwrap();
    let cafe = cafe.iter().find(|t| t.description.contains("CAFE X")).unwrap();
    pf_service::categorise::set_category(&s.store, &cafe.id.to_string(), Some("Minha"), true).await.unwrap();
    s.store.set_budget(category.id, Utc::now().date_naive(), 100).await.unwrap();
    let kept = async || {
        let rules = s.store.list_rules().await.unwrap();
        (
            s.store.list_categories().await.unwrap().len(),
            rules.iter().map(|r| r.id).collect::<Vec<_>>(),
            s.store.merchant_memory().await.unwrap(),
            s.store.list_budgets().await.unwrap(),
            s.store.list_accounts().await.unwrap(),
        )
    };
    let before = kept().await;
    assert!(!before.2.is_empty());

    let data = s.store.imported_data().await.unwrap();
    assert_eq!((data.manual, data.imports, data.linked_accounts), (1, 2, 1));
    assert_eq!(s.store.clear_imported_data().await.unwrap(), data.transactions);
    let empty = s.store.imported_data().await.unwrap();
    assert_eq!((empty.transactions, empty.manual, empty.imports), (0, 0, 0));
    assert_eq!(kept().await, before);
    assert_eq!(s.connection().await.accounts[0].account_id, Some(s.account.id), "still linked");

    // Starting over: the full history again, categorised with what was learnt.
    s.reply(200, page(&rows, None));
    assert_eq!(s.sync(true).await.inserted(), 1);
    assert!(s.fetches().last().unwrap().ends_with("?strategy=longest"));
    let again = s.store.list_transactions(&TxFilter::default()).await.unwrap();
    assert_eq!(again[0].category_id, Some(category.id));
    assert!(matches!(import().await.unwrap(), ImportReport::Imported { .. }), "the same file isn't refused");
}

/// A log line without its leading `2026-12-22 10:45:16.514`. A line that
/// doesn't start with a time (the rest of a message that spans lines) is
/// kept whole, so nothing in it escapes the check.
fn without_time(line: &str) -> &str {
    let stamp = line.as_bytes().get(..23).filter(|stamp| {
        stamp.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            10 => *b == b' ',
            13 | 16 => *b == b':',
            19 => *b == b'.',
            _ => b.is_ascii_digit(),
        })
    });
    if stamp.is_some() { &line[23..] } else { line }
}

#[test]
fn the_time_is_all_that_is_left_out_of_a_log_line() {
    assert_eq!(without_time("2026-12-22 10:45:16.987  INFO synced 'Conta': 1 new"), "  INFO synced 'Conta': 1 new");
    // Anything else stays, digits included.
    assert_eq!(without_time("  caused by: amount 987.65"), "  caused by: amount 987.65");
    assert_eq!(without_time("2026-12-22 10:45:16 987 no milliseconds"), "2026-12-22 10:45:16 987 no milliseconds");
    assert_eq!(without_time("short"), "short");
}

#[tokio::test]
async fn the_log_explains_problems_without_private_data() {
    let s = Setup::connected().await;
    // For the whole process, like the app does: the other tests' lines land
    // here too, and must be just as clean.
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("bank-sync-logs");
    let _ = std::fs::remove_dir_all(&dir);
    pf_service::logging::init(&dir, "test", "0").unwrap();

    s.reply(
        400,
        json!({ "message": "Error interacting with ASPSP", "error": "ASPSP_ERROR",
                "detail": { "message": "Service unavailable for PT50000000000000000001234" } }),
    );
    s.reply(200, page(&[debit("2026-12-01", "987.65", "FARMACIA SECRETA")], None));
    assert_eq!(s.sync(true).await.inserted(), 1);
    s.reply(429, json!({ "message": "Limit", "error": "ASPSP_RATE_LIMIT_EXCEEDED" }));
    s.sync(true).await;

    // An import error quotes the row it can't read.
    let (file, format_file) = (s.dir.path().join("x.csv"), s.dir.path().join("x.toml"));
    std::fs::write(&file, "Data;Descricao;Valor\n01-12-2026;LOJA SECRETA;43210,9x\n").unwrap();
    std::fs::write(&format_file, SIGNED_FORMAT).unwrap();
    let format = load_format(format_file.to_str().unwrap()).unwrap();
    let request = ImportRequest {
        account: &s.account,
        file: &file,
        format: &format,
        start_date: None,
        dry_run: false,
        force: false,
    };
    let error = import_file(&s.store, Uuid::nil(), request).await.unwrap_err();
    assert!(format!("{error:#}").contains("43210"), "the user does see the value");
    pf_service::logging::log_error(&error);

    let files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).collect();
    let log: String = files.iter().map(|f| std::fs::read_to_string(f).unwrap()).collect();
    // Without the time each line starts with: its milliseconds can be any
    // three digits, "987" among them.
    let log: String = log.lines().map(|line| format!("{}\n", without_time(line))).collect();
    for expected in [
        "syncing 'Conta' from Banco Teste",
        "GET accounts/…/transactions: Error interacting with ASPSP: Service unavailable for [hidden] (ASPSP_ERROR)",
        "trying again",
        "the bank sent 1 transactions in 1 pages",
        "synced 'Conta': 1 new",
        "failed, next try in 6 h",
        "import failed: row 2",
    ] {
        assert!(log.contains(expected), "missing '{expected}' in:\n{log}");
    }
    for private in ["SECRETA", "987", "43210", "PT50", "uid-", "session-", "eyJ"] {
        assert!(!log.contains(private), "'{private}' leaked in:\n{log}");
    }
}
