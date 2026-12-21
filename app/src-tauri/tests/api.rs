//! The desktop command layer against a temporary SQLite database.

// Amounts are written as euros_cents (70_00 = 70,00 €).
#![allow(clippy::inconsistent_digit_grouping)]

use chrono::NaiveDate;
use pf_api as dto;
use pf_desktop::api;
use pf_domain::fingerprint::fingerprints;
use pf_domain::{ImportSource, RawTransaction};
use pf_service::config::{AppConfig, ConfigPaths, open_store, sqlite_url};
use pf_storage::NewImport;
use uuid::Uuid;

fn tx(day: u32, amount: i64, desc: &str) -> RawTransaction {
    RawTransaction {
        booking_date: NaiveDate::from_ymd_opt(2026, 12, day).unwrap(),
        value_date: None,
        amount_minor: amount,
        description: desc.into(),
        operation_type: None,
        counterparty_iban: None,
        balance_after_minor: None,
    }
}

#[tokio::test]
async fn commands_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&sqlite_url(&dir.path().join("pf.db"))).await.unwrap();

    let account = api::create_account(
        &store,
        dto::NewAccount {
            name: "Conta".into(),
            institution: "Banco".into(),
            account_type: "current".into(),
            currency: "EUR".into(),
        },
    )
    .await
    .unwrap();
    let txs = vec![
        tx(2, -6_245, "COMPRA MB CARTAO **** 111* PINGO DOCE        1000-001 LISB"),
        tx(3, -1_250, "COMPRA MB CARTAO **** 111* QUINTA DO ZE      3000-001 COIM"),
        tx(4, -2_000, "COMPRA MB CARTAO **** 111* Café Exemplo      3000-001 COIM"),
    ];
    let fps = fingerprints(account.id, &txs);
    store
        .record_import(NewImport {
            account_id: account.id,
            source: ImportSource::File,
            file_name: None,
            file_hash: None,
            instance_id: Uuid::now_v7(),
            currency: "EUR".into(),
            rows: txs.into_iter().zip(fps).collect(),
        })
        .await
        .unwrap();
    api::categorise_all(&store).await.unwrap();

    let query = |q: dto::TxQuery| api::list_transactions(&store, dto::TxQuery { limit: 100, ..q });
    assert_eq!(query(dto::TxQuery::default()).await.unwrap().len(), 3);
    let found = query(dto::TxQuery { search: Some("cafe".into()), ..Default::default() }).await.unwrap();
    assert_eq!(found.len(), 1, "accent-insensitive search");

    let categories = api::list_categories(&store).await.unwrap();
    let food = categories.iter().find(|c| c.path == "Alimentação").unwrap();
    let in_food = query(dto::TxQuery { category_id: Some(food.id), ..Default::default() }).await.unwrap();
    assert_eq!(in_food.len(), 2, "sub-categories included: supermarket + café");
    assert_eq!(query(dto::TxQuery { uncategorised: true, ..Default::default() }).await.unwrap().len(), 1);

    // Rule preview, add, then delete.
    let restaurant = categories.iter().find(|c| c.path == "Alimentação > Restauração").unwrap();
    let draft = dto::RuleDraft {
        field: "description".into(),
        op: "contains".into(),
        pattern: "quinta do ze".into(),
        direction: "debit".into(),
        amount_min: None,
        amount_max: None,
        account_id: None,
        category_id: restaurant.id,
        priority: 100,
    };
    assert_eq!(api::preview_rule(&store, draft.clone()).await.unwrap().count, 1);
    assert_eq!(api::add_rule(&store, draft).await.unwrap().uncategorised, 0);
    let rules = api::list_rules(&store).await.unwrap();
    let mine = rules.iter().find(|r| !r.builtin).unwrap();
    assert_eq!(mine.category, "Alimentação > Restauração");
    assert_eq!(api::delete_rule(&store, mine.id).await.unwrap().uncategorised, 1);

    // Deleting a built-in rule only disables it.
    let builtin = rules.iter().find(|r| r.builtin).unwrap();
    api::delete_rule(&store, builtin.id).await.unwrap();
    let after = api::list_rules(&store).await.unwrap();
    assert!(!after.iter().find(|r| r.id == builtin.id).unwrap().enabled);

    let report = api::spending_report(&store, dto::ReportQuery { from: "2026-12".into(), months: 1 }).await.unwrap();
    assert_eq!(report.months, vec!["2026-12"]);
    assert_eq!(report.total_spending, vec![6_245 + 1_250 + 2_000]);
    assert!(api::spending_report(&store, dto::ReportQuery { from: "dez".into(), months: 1 }).await.is_err());
}

#[tokio::test]
async fn archiving_a_category_stops_automatic_assignment() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&sqlite_url(&dir.path().join("pf.db"))).await.unwrap();
    let account = api::create_account(
        &store,
        dto::NewAccount {
            name: "Conta".into(),
            institution: "Banco".into(),
            account_type: "current".into(),
            currency: "EUR".into(),
        },
    )
    .await
    .unwrap();
    let txs = vec![tx(2, -6_245, "COMPRA MB CARTAO **** 111* PINGO DOCE        1000-001 LISB")];
    let fps = fingerprints(account.id, &txs);
    store
        .record_import(NewImport {
            account_id: account.id,
            source: ImportSource::File,
            file_name: None,
            file_hash: None,
            instance_id: Uuid::now_v7(),
            currency: "EUR".into(),
            rows: txs.into_iter().zip(fps).collect(),
        })
        .await
        .unwrap();
    api::categorise_all(&store).await.unwrap();

    let market =
        |cats: &[dto::Category]| cats.iter().find(|c| c.path == "Alimentação > Supermercado").cloned().unwrap();
    let before = market(&api::list_categories(&store).await.unwrap());
    assert_eq!((before.transactions, before.archived, before.builtin), (1, false, true));

    let s = api::set_category_archived(&store, dto::ArchiveCategory { id: before.id, archived: true }).await.unwrap();
    assert_eq!(s.uncategorised, 1, "the rule no longer assigns an archived category");
    assert!(market(&api::list_categories(&store).await.unwrap()).archived);

    api::set_category_archived(&store, dto::ArchiveCategory { id: before.id, archived: false }).await.unwrap();
    assert_eq!(market(&api::list_categories(&store).await.unwrap()).transactions, 1);

    // A user category: create, rename (with the right version), delete merging into another.
    let mine =
        api::create_category(&store, dto::NewCategory { name: "Casa de praia".into(), parent_id: None, kind: None })
            .await
            .unwrap();
    let renamed = api::update_category(
        &store,
        dto::CategoryUpdate {
            id: mine.id,
            version: mine.version,
            name: "Casa de férias".into(),
            parent_id: None,
            kind: "expense".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!((renamed.category.path.as_str(), renamed.summary), ("Casa de férias", None));
    assert_eq!(api::category_usage(&store, mine.id).await.unwrap(), dto::CategoryUsage::default());
    api::delete_category(&store, dto::DeleteCategory { id: mine.id, reassign_to: Some(before.id) }).await.unwrap();
    assert!(api::list_categories(&store).await.unwrap().iter().all(|c| c.id != mine.id));
    assert!(api::delete_category(&store, dto::DeleteCategory { id: before.id, reassign_to: None }).await.is_err());
}

#[tokio::test]
async fn budgets_through_the_commands() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&sqlite_url(&dir.path().join("pf.db"))).await.unwrap();
    let account = api::create_account(
        &store,
        dto::NewAccount {
            name: "Conta".into(),
            institution: "Banco".into(),
            account_type: "current".into(),
            currency: "EUR".into(),
        },
    )
    .await
    .unwrap();
    let txs = vec![
        tx(2, -6_245, "COMPRA MB CARTAO **** 111* PINGO DOCE        1000-001 LISB"),
        tx(3, -1_250, "COMPRA MB CARTAO **** 111* PASTELARIA EXEMPLO 3000-001 COIM"),
    ];
    let fps = fingerprints(account.id, &txs);
    store
        .record_import(NewImport {
            account_id: account.id,
            source: ImportSource::File,
            file_name: None,
            file_hash: None,
            instance_id: Uuid::now_v7(),
            currency: "EUR".into(),
            rows: txs.into_iter().zip(fps).collect(),
        })
        .await
        .unwrap();
    api::categorise_all(&store).await.unwrap();
    let cats = api::list_categories(&store).await.unwrap();
    let food = cats.iter().find(|c| c.path == "Alimentação").unwrap().id;

    let set = |amount| dto::SetBudget { category_id: food, from_month: "2026-12".into(), amount_minor: amount };
    api::set_budget(&store, set(70_00)).await.unwrap();
    let today = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
    let r = api::budget_report(&store, dto::BudgetQuery { month: "2026-12".into() }, today).await.unwrap();
    assert_eq!(r.lines.len(), 1);
    assert_eq!(
        (r.lines[0].spent_minor, r.lines[0].status.as_str(), r.lines[0].since.as_str()),
        (7_495, "over", "2026-12")
    );
    assert_eq!(r.elapsed, Some(1.0));

    // Raising it from December changes December; removing from January keeps December.
    api::set_budget(&store, set(100_00)).await.unwrap();
    api::set_budget(&store, dto::SetBudget { from_month: "2027-01".into(), ..set(0) }).await.unwrap();
    let dec = api::budget_report(&store, dto::BudgetQuery { month: "2026-12".into() }, today).await.unwrap();
    assert_eq!((dec.lines[0].budget_minor, dec.lines[0].status.as_str()), (100_00, "ok"));
    let jan = api::budget_report(&store, dto::BudgetQuery { month: "2027-01".into() }, today).await.unwrap();
    assert!(jan.lines.is_empty());
    assert!(api::budget_report(&store, dto::BudgetQuery { month: "dez".into() }, today).await.is_err());
}

#[tokio::test]
async fn bank_sync_before_and_after_setup() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ConfigPaths {
        config_file: dir.path().join("config.toml"),
        default_db_file: dir.path().join("pf.db"),
        log_dir: dir.path().join("logs"),
    };
    let store = open_store(&sqlite_url(&paths.default_db_file)).await.unwrap();
    let config = || AppConfig::load_or_create(&paths).unwrap();

    let status = api::bank_status(&store, &config()).await.unwrap();
    assert!(!status.configured && status.connections.is_empty());
    assert!(status.settings.redirect_url.starts_with("https://"), "offers a default");
    // The background sync stays quiet; asking for one explains the problem.
    assert_eq!(api::sync_banks(&store, &config(), false).await.unwrap(), dto::BankSyncResult::default());
    assert!(api::sync_banks(&store, &config(), true).await.is_err());

    let key = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/openbanking/tests/data/test-only-key.pem");
    let settings = dto::BankSettings { application_id: "app".into(), private_key_file: key.into(), ..status.settings };
    api::save_bank_settings(&paths, settings.clone()).unwrap();
    let status = api::bank_status(&store, &config()).await.unwrap();
    assert!(status.configured);
    assert_eq!((&status.settings.application_id, status.problems()), (&settings.application_id, 0));
    assert_eq!(api::sync_banks(&store, &config(), true).await.unwrap().accounts, 0);
}
