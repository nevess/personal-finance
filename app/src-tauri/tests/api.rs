//! The desktop command layer against a temporary SQLite database.

use chrono::NaiveDate;
use pf_api as dto;
use pf_desktop::api;
use pf_domain::fingerprint::fingerprints;
use pf_domain::{ImportSource, RawTransaction};
use pf_service::config::{open_store, sqlite_url};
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
