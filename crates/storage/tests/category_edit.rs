//! Category editing invariants, on a temporary SQLite database.

use chrono::NaiveDate;
use pf_domain::fingerprint::fingerprints;
use pf_domain::{
    AccountType, CategoryKind, CategorySource, Direction, ImportSource, MatchField, MatchOp, RawTransaction,
};
use pf_storage::{CategoryRecord, CategoryUpdate, NewAccount, NewCategory, NewImport, NewRule, Store, StoreError};
use uuid::Uuid;

async fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pf.db").to_string_lossy().replace('\\', "/");
    let store = Store::connect(&format!("sqlite://{path}?mode=rwc")).await.unwrap();
    store.migrate().await.unwrap();
    store.sync_defaults().await.unwrap();
    (dir, store)
}

async fn get(store: &Store, path: &str) -> CategoryRecord {
    store.find_category(path).await.unwrap()
}

fn update(c: &CategoryRecord) -> CategoryUpdate {
    CategoryUpdate { id: c.id, version: c.version, name: c.name.clone(), parent_id: c.parent_id, kind: c.kind }
}

#[tokio::test]
async fn rename_move_and_kind_rules() {
    let (_dir, store) = store().await;
    let food = get(&store, "Alimentação").await;
    let market = get(&store, "Alimentação > Supermercado").await;
    assert!(market.builtin);

    // Rename keeps the id (so the startup sync doesn't bring the old name back).
    let renamed = store.update_category(CategoryUpdate { name: "Mercearia".into(), ..update(&market) }).await.unwrap();
    assert_eq!(renamed.path, "Alimentação > Mercearia");
    assert_eq!(store.sync_defaults().await.unwrap(), 0);

    // A stale version is a conflict, not a silent overwrite.
    let stale = store.update_category(CategoryUpdate { name: "X".into(), ..update(&market) }).await;
    assert!(matches!(stale, Err(StoreError::Conflict(_))), "{stale:?}");

    // No cycles, no duplicate sibling names (accent/case-insensitive).
    let cycle = store.update_category(CategoryUpdate { parent_id: Some(renamed.id), ..update(&food) }).await;
    assert!(matches!(cycle, Err(StoreError::Invalid(_))));
    let food = get(&store, "Alimentação").await;
    let dup = store.update_category(CategoryUpdate { name: "SAUDE".into(), ..update(&food) }).await;
    assert!(matches!(dup, Err(StoreError::Conflict(_))));

    // Changing a top-level kind cascades to its sub-categories...
    let food = store.update_category(CategoryUpdate { kind: CategoryKind::Ignore, ..update(&food) }).await.unwrap();
    assert_eq!(food.kind, CategoryKind::Ignore);
    assert_eq!(get(&store, "Alimentação > Restauração").await.kind, CategoryKind::Ignore);

    // ...and a moved category takes its new parent's kind, whatever was asked.
    let salary = get(&store, "Rendimentos > Salário").await;
    let moved = store
        .update_category(CategoryUpdate { parent_id: Some(food.id), kind: CategoryKind::Income, ..update(&salary) })
        .await
        .unwrap();
    assert_eq!((moved.path.as_str(), moved.kind), ("Alimentação > Salário", CategoryKind::Ignore));

    // Moving to the top level keeps it there with the kind given.
    let top = store
        .update_category(CategoryUpdate { parent_id: None, kind: CategoryKind::Income, ..update(&moved) })
        .await
        .unwrap();
    assert_eq!((top.path.as_str(), top.depth, top.kind), ("Salário", 0, CategoryKind::Income));

    // New sub-categories always take the parent's kind.
    let child = store
        .create_category(NewCategory {
            name: "Bónus".into(),
            parent_id: Some(top.id),
            kind: Some(CategoryKind::Expense),
        })
        .await
        .unwrap();
    assert_eq!(child.kind, CategoryKind::Income);
}

#[tokio::test]
async fn archive_restore_and_delete() {
    let (_dir, store) = store().await;
    let shopping = get(&store, "Compras").await;
    let clothes = get(&store, "Compras > Vestuário e calçado").await;

    store.set_category_archived(shopping.id, true).await.unwrap();
    assert!(get(&store, "Compras > Vestuário e calçado").await.archived, "archive cascades down");
    store.set_category_archived(clothes.id, false).await.unwrap();
    assert!(!get(&store, "Compras").await.archived, "restore brings the parent back");
    assert!(get(&store, "Compras > Eletrónica").await.archived, "but not the siblings");

    // Built-ins can't be deleted; parents with children can't either.
    assert!(store.delete_category(clothes.id, None).await.is_err());
    let mine =
        store.create_category(NewCategory { name: "Animais".into(), parent_id: None, kind: None }).await.unwrap();
    let vet = store
        .create_category(NewCategory { name: "Veterinário".into(), parent_id: Some(mine.id), kind: None })
        .await
        .unwrap();
    assert!(store.delete_category(mine.id, None).await.is_err());

    // Give "Veterinário" a transaction, a rule and a merchant memory, then merge it.
    let account = store
        .create_account(NewAccount {
            name: "Conta".into(),
            institution: "Banco".into(),
            account_type: AccountType::Current,
            currency: "EUR".into(),
            iban_masked: None,
        })
        .await
        .unwrap();
    let raw = vec![RawTransaction {
        booking_date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
        value_date: None,
        amount_minor: -4_500,
        description: "COMPRA CLINICA VET".into(),
        operation_type: None,
        counterparty_iban: None,
        balance_after_minor: None,
    }];
    let fps = fingerprints(account.id, &raw);
    store
        .record_import(NewImport {
            account_id: account.id,
            source: ImportSource::File,
            file_name: None,
            file_hash: None,
            instance_id: Uuid::now_v7(),
            currency: "EUR".into(),
            start_date: None,
            rows: raw.into_iter().zip(fps).collect(),
        })
        .await
        .unwrap();
    let txn_id = store.categorisation_rows().await.unwrap()[0].id;
    store.set_manual_category(txn_id, Some(vet.id)).await.unwrap();
    store.remember_merchant("CLINICA VET", Some(vet.id)).await.unwrap();
    store
        .create_rule(NewRule {
            priority: 100,
            name: None,
            field: MatchField::Description,
            op: MatchOp::Contains,
            pattern: "VET".into(),
            direction: Direction::Debit,
            amount_min: None,
            amount_max: None,
            account_id: None,
            category_id: vet.id,
            created_from_txn_id: None,
        })
        .await
        .unwrap();
    let usage = store.category_usage(vet.id).await.unwrap();
    assert_eq!((usage.transactions, usage.manual, usage.rules, usage.merchants), (1, 1, 1, 1));
    assert_eq!(store.category_transaction_counts().await.unwrap().get(&vet.id), Some(&1));

    let health = get(&store, "Saúde").await;
    store.delete_category(vet.id, Some(health.id)).await.unwrap();
    let moved = store.category_usage(health.id).await.unwrap();
    assert_eq!((moved.transactions, moved.manual, moved.rules, moved.merchants), (1, 1, 1, 1));

    // Deleting without a target leaves transactions uncategorised and drops rules.
    let row = store.categorisation_rows().await.unwrap().remove(0);
    let tmp = store.create_category(NewCategory { name: "Temp".into(), parent_id: None, kind: None }).await.unwrap();
    store.set_manual_category(row.id, Some(tmp.id)).await.unwrap();
    store.delete_category(tmp.id, None).await.unwrap();
    let after = store.categorisation_rows().await.unwrap().remove(0);
    assert_eq!((after.category_id, after.category_source), (None, CategorySource::None));
    assert!(store.find_category("Temp").await.is_err());
    store.delete_category(mine.id, None).await.unwrap_or_else(|e| panic!("{e}"));
}
