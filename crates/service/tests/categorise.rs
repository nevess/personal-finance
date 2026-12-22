//! End-to-end categorisation on a temporary SQLite database seeded with the
//! default categories and rules. Descriptions mimic real bank exports.

use chrono::NaiveDate;
use pf_domain::fingerprint::fingerprints;
use pf_domain::{AccountType, CategorySource, Direction, ImportSource, MatchField, MatchOp, RawTransaction};
use pf_service::categorise::{add_rule, categorise_all, preview_rule, set_category};
use pf_service::config::{open_store, sqlite_url};
use pf_service::report::spending_report;
use pf_storage::{AccountRecord, NewAccount, NewImport, NewRule, Store, TransactionRecord, TxFilter};
use uuid::Uuid;

fn tx(day: u32, amount: i64, desc: &str, op: Option<&str>) -> RawTransaction {
    RawTransaction {
        booking_date: NaiveDate::from_ymd_opt(2026, 12, day).unwrap(),
        value_date: None,
        amount_minor: amount,
        description: desc.into(),
        operation_type: op.map(Into::into),
        counterparty_iban: None,
        balance_after_minor: None,
    }
}

async fn account(store: &Store, name: &str) -> AccountRecord {
    store
        .create_account(NewAccount {
            name: name.into(),
            institution: name.into(),
            account_type: AccountType::Current,
            currency: "EUR".into(),
            iban_masked: None,
        })
        .await
        .unwrap()
}

async fn import(store: &Store, account: &AccountRecord, txs: Vec<RawTransaction>) {
    let fps = fingerprints(account.id, &txs);
    store
        .record_import(NewImport {
            account_id: account.id,
            source: ImportSource::File,
            file_name: None,
            file_hash: None,
            instance_id: Uuid::now_v7(),
            currency: "EUR".into(),
            start_date: None,
            rows: txs.into_iter().zip(fps).collect(),
        })
        .await
        .unwrap();
}

async fn by_description(store: &Store) -> Vec<TransactionRecord> {
    store.list_transactions(&TxFilter::default()).await.unwrap()
}

fn find<'a>(rows: &'a [TransactionRecord], needle: &str) -> &'a TransactionRecord {
    rows.iter().find(|t| t.description.contains(needle)).unwrap_or_else(|| panic!("no row with '{needle}'"))
}

#[tokio::test]
async fn categorisation_pipeline() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&sqlite_url(&dir.path().join("pf.db"))).await.unwrap();
    assert!(!store.list_categories().await.unwrap().is_empty(), "defaults seeded");
    assert_eq!(store.sync_defaults().await.unwrap(), 0, "already in sync");

    let nb = account(&store, "Novo Banco").await;
    let best = account(&store, "Banco Best").await;
    import(
        &store,
        &nb,
        vec![
            tx(2, -6_245, "COMPRA MB CARTAO **** 111* CONTINENTE BOM DIA   1000-001 LISB", Some("TPA")),
            tx(3, -3_570, "COBRANCA SDD EDP COMERCIAL-COMER ADC 00000000000001", Some("SDD")),
            tx(4, -10_000, "LEVANTAMENTO MB CARTAO **** 111*", Some("LEV")),
            tx(5, -1_250, "COMPRA MB CARTAO **** 111* QUINTA DO ZE        3000-001 COIM", Some("TPA")),
            tx(9, 25_000, "TRANSFERENCIA CONTA SERVICO DE 0006 1111 2222", Some("CRD")),
        ],
    )
    .await;
    import(
        &store,
        &best,
        vec![
            tx(8, -25_000, "TRF IMEDIATA SEPA+ PARA TITULAR EXEMPLO", None),
            tx(15, 148_917, "TRF CRED SEPA+ DE Exemplo Consulting. SA-EDP", None),
        ],
    )
    .await;

    let summary = categorise_all(&store).await.unwrap();
    assert_eq!(summary.total, 7);
    assert_eq!(summary.transfers, 2, "{summary:?}");

    let rows = by_description(&store).await;
    let cat = |needle| find(&rows, needle).category.clone();
    assert_eq!(cat("CONTINENTE").as_deref(), Some("Alimentação > Supermercado"));
    assert_eq!(find(&rows, "CONTINENTE").merchant.as_deref(), Some("CONTINENTE BOM DIA"));
    assert_eq!(cat("EDP COMERCIAL").as_deref(), Some("Casa > Eletricidade e gás"));
    assert_eq!(cat("LEVANTAMENTO").as_deref(), Some("Levantamentos"));
    assert_eq!(cat("TRF IMEDIATA").as_deref(), Some("Transferências"));
    assert_eq!(cat("CONTA SERVICO").as_deref(), Some("Transferências"));
    assert_eq!(find(&rows, "TRF IMEDIATA").transfer_group_id, find(&rows, "CONTA SERVICO").transfer_group_id);
    assert_eq!(cat("Exemplo Consulting"), None, "a credit never matches the EDP expense rule");
    assert_eq!(cat("QUINTA DO ZE"), None);

    assert_eq!(categorise_all(&store).await.unwrap().changed, 0, "idempotent");

    // Manual category + rule from it.
    let quinta = find(&rows, "QUINTA DO ZE").id;
    let outcome = set_category(&store, &quinta.to_string(), Some("restauração"), true).await.unwrap();
    assert_eq!(outcome.merchant.as_deref(), Some("QUINTA DO ZE"));
    let rule = outcome.rule.unwrap();
    assert_eq!((rule.field, rule.op, rule.pattern.as_str()), (MatchField::Merchant, MatchOp::Equals, "QUINTA DO ZE"));

    // The next visit to the same place is categorised by that rule.
    import(&store, &nb, vec![tx(12, -1_800, "COMPRA MB CARTAO **** 222* QUINTA DO ZE        3000-001 COIM", None)])
        .await;
    categorise_all(&store).await.unwrap();
    let rows = by_description(&store).await;
    let visits: Vec<_> = rows.iter().filter(|t| t.description.contains("QUINTA")).collect();
    assert_eq!(visits.len(), 2);
    assert!(visits.iter().any(|t| t.category_source == CategorySource::Manual));
    assert!(visits.iter().any(|t| t.category_source == CategorySource::Rule && t.rule_id == Some(rule.id)));

    // A user rule beats the built-ins: salary from a company.
    let salary = NewRule {
        priority: 100,
        name: None,
        field: MatchField::Description,
        op: MatchOp::Contains,
        pattern: "Exemplo Consulting".into(),
        direction: Direction::Credit,
        amount_min: None,
        amount_max: None,
        account_id: None,
        category_id: store.find_category("Salário").await.unwrap().id,
        created_from_txn_id: None,
    };
    assert_eq!(preview_rule(&store, &salary).await.unwrap().len(), 1);
    add_rule(&store, salary).await.unwrap();
    categorise_all(&store).await.unwrap();
    let rows = by_description(&store).await;
    assert_eq!(find(&rows, "Exemplo Consulting").category.as_deref(), Some("Rendimentos > Salário"));

    // Handing a transaction back to automatic categorisation.
    set_category(&store, &quinta.to_string(), None, false).await.unwrap();
    let rows = by_description(&store).await;
    let first_visit = rows.iter().find(|t| t.id == quinta).unwrap();
    assert_eq!(first_visit.category_source, CategorySource::Rule, "the rule now applies to it too");

    // Report: transfers excluded, income separate.
    let report = spending_report(&store, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), 1).await.unwrap();
    let row = |name: &str| report.rows.iter().find(|r| r.category == name).map(|r| r.total);
    assert_eq!(row("Alimentação"), Some(6_245 + 1_250 + 1_800));
    assert_eq!(row("Casa"), Some(3_570));
    assert_eq!(row("Levantamentos"), Some(10_000));
    assert_eq!(row("Transferências"), None);
    assert_eq!(report.income, vec![148_917]);
    assert_eq!(report.uncategorised, vec![0]);
    assert_eq!(report.total_spending, vec![6_245 + 1_250 + 1_800 + 3_570 + 10_000]);
}
