//! Runs against a temporary SQLite file. Set `PF_TEST_POSTGRES_URL` to also
//! run the same checks against an (empty, disposable) PostgreSQL database.

use chrono::NaiveDate;
use pf_domain::fingerprint::fingerprints;
use pf_domain::{AccountType, CategorySource, ImportSource, RawTransaction};
use pf_storage::{NewAccount, NewImport, Store, StoreError, TxFilter};
use uuid::Uuid;

fn tx(day: u32, amount: i64, desc: &str) -> RawTransaction {
    RawTransaction {
        booking_date: NaiveDate::from_ymd_opt(2026, 12, day).unwrap(),
        value_date: None,
        amount_minor: amount,
        description: desc.to_owned(),
        operation_type: Some("TPA".into()),
        counterparty_iban: None,
        balance_after_minor: Some(10_000),
    }
}

async fn exercise(store: &Store) {
    let status = store.migrate().await.unwrap();
    assert!(status.pending.is_empty() && status.unknown.is_empty());
    assert_eq!(store.migrate().await.unwrap(), status, "migrate is idempotent");

    let account = store
        .create_account(NewAccount {
            name: format!("Novo Banco Ordem {}", Uuid::now_v7()),
            institution: "Novo Banco".into(),
            account_type: AccountType::Current,
            currency: "eur".into(),
            iban_masked: None,
        })
        .await
        .unwrap();
    assert_eq!(account.currency, "EUR");
    assert!(matches!(
        store
            .create_account(NewAccount {
                name: account.name.to_uppercase(),
                institution: "Novo Banco".into(),
                account_type: AccountType::Savings,
                currency: "EUR".into(),
                iban_masked: None,
            })
            .await,
        Err(StoreError::Conflict(_))
    ));
    assert_eq!(store.find_account(&account.id.to_string()).await.unwrap().unwrap().name, account.name);

    let import = |txs: Vec<RawTransaction>, hash: &str| {
        let fps = fingerprints(account.id, &txs);
        NewImport {
            account_id: account.id,
            source: ImportSource::File,
            file_name: Some("extrato.csv".into()),
            file_hash: Some(hash.into()),
            instance_id: Uuid::now_v7(),
            currency: account.currency.clone(),
            start_date: None,
            rows: txs.into_iter().zip(fps).collect(),
        }
    };

    let first = store
        .record_import(import(vec![tx(1, -120, "CAFE"), tx(1, -120, "CAFE"), tx(2, -4_530, "CONTINENTE")], "h1"))
        .await
        .unwrap();
    assert_eq!((first.total, first.inserted), (3, 3));

    // Overlapping second export: only the new day is inserted.
    let second =
        store.record_import(import(vec![tx(2, -4_530, "Continente"), tx(3, 200_000, "SALARIO")], "h2")).await.unwrap();
    assert_eq!((second.inserted, second.duplicates()), (1, 1));

    let batch = store.find_batch_by_hash(account.id, "h1", None).await.unwrap().unwrap();
    assert_eq!(batch.inserted_count, 3);

    let all = store.list_transactions(&TxFilter { account_id: Some(account.id), ..Default::default() }).await.unwrap();
    assert_eq!(all.len(), 4);
    assert_eq!(all[0].description, "SALARIO", "newest first");
    assert_eq!(all[0].category_source, CategorySource::None);
    assert_eq!(all[0].operation_type.as_deref(), Some("TPA"));

    let ranged = store
        .list_transactions(&TxFilter {
            account_id: Some(account.id),
            from: NaiveDate::from_ymd_opt(2026, 12, 2),
            to: NaiveDate::from_ymd_opt(2026, 12, 2),
            limit: Some(10),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(ranged.len(), 1);
}

#[tokio::test]
async fn sqlite_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db").to_string_lossy().replace('\\', "/");
    let store = Store::connect(&format!("sqlite://{path}?mode=rwc")).await.unwrap();
    assert_eq!(store.backend_name(), "SQLite");
    exercise(&store).await;
}

#[tokio::test]
async fn postgres_end_to_end() {
    let Ok(url) = std::env::var("PF_TEST_POSTGRES_URL") else {
        eprintln!("PF_TEST_POSTGRES_URL not set; skipping");
        return;
    };
    let store = Store::connect(&url).await.unwrap();
    exercise(&store).await;
}
