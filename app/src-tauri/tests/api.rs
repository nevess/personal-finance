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
            start_date: None,
            rows: txs.into_iter().zip(fps).collect(),
        })
        .await
        .unwrap();
    api::categorise_all(&store).await.unwrap();

    let query = |q: dto::TxQuery| api::list_transactions(&store, dto::TxQuery { limit: 100, ..q });
    assert_eq!(query(dto::TxQuery::default()).await.unwrap().len(), 3);
    let found = query(dto::TxQuery { search: Some("cafe".into()), ..Default::default() }).await.unwrap();
    assert_eq!(found.len(), 1, "accent-insensitive search");

    // Sorting is over everything, before the limit: the biggest expense, not the newest.
    let sorted = |key: &str, descending| {
        let sort = Some(dto::TxSort { key: key.into(), descending });
        api::list_transactions(&store, dto::TxQuery { limit: 1, sort, ..Default::default() })
    };
    assert_eq!(query(dto::TxQuery::default()).await.unwrap()[0].amount_minor, -2_000, "newest first");
    assert_eq!(sorted("amount", false).await.unwrap()[0].amount_minor, -6_245);
    assert_eq!(sorted("amount", true).await.unwrap()[0].amount_minor, -1_250);
    assert_eq!(sorted("date", false).await.unwrap()[0].amount_minor, -6_245, "oldest");
    assert_eq!(sorted("description", false).await.unwrap()[0].amount_minor, -2_000, "Café before Pingo Doce");
    assert!(sorted("colour", false).await.is_err());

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
            start_date: None,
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
            start_date: None,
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

#[tokio::test]
async fn editing_rules_and_accounts() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&sqlite_url(&dir.path().join("pf.db"))).await.unwrap();
    let new_account = |name: &str| dto::NewAccount {
        name: name.into(),
        institution: "Banco".into(),
        account_type: "current".into(),
        currency: "EUR".into(),
    };
    let account = api::create_account(&store, new_account("Conta")).await.unwrap();
    let spare = api::create_account(&store, new_account("Outra")).await.unwrap();
    let txs = vec![
        tx(2, -6_245, "COMPRA MB CARTAO **** 111* PINGO DOCE        1000-001 LISB"),
        tx(3, -1_250, "COMPRA MB CARTAO **** 111* QUINTA DO ZE      3000-001 COIM"),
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
            start_date: None,
            rows: txs.into_iter().zip(fps).collect(),
        })
        .await
        .unwrap();
    api::categorise_all(&store).await.unwrap();

    // The import history names the account and counts what was new.
    let history = api::list_imports(&store).await.unwrap();
    assert_eq!(history.len(), 1);
    let past = &history[0];
    assert_eq!((past.account.as_str(), past.source.as_str(), past.rows, past.inserted), ("Conta", "file", 2, 2));

    // Accounts: rename, change institution and type; names stay unique.
    let update = |id, name: &str| dto::AccountUpdate {
        id,
        name: name.into(),
        institution: "Outro Banco".into(),
        account_type: "savings".into(),
    };
    let renamed = api::update_account(&store, update(spare.id, " Poupança ")).await.unwrap();
    assert_eq!(
        (renamed.name.as_str(), renamed.institution.as_str(), renamed.account_type.as_str(), renamed.currency.as_str()),
        ("Poupança", "Outro Banco", "savings", "EUR")
    );
    assert!(api::update_account(&store, update(spare.id, "conta")).await.is_err(), "the name is taken");
    assert!(api::update_account(&store, update(spare.id, "  ")).await.is_err());
    api::update_account(&store, update(spare.id, "poupança")).await.expect("its own name, in another case");

    // The list says how many transactions each holds; one in use can't be deleted.
    let listed = api::list_accounts(&store).await.unwrap();
    let count = |id| listed.iter().find(|a| a.id == id).unwrap().transactions;
    assert_eq!((count(account.id), count(spare.id)), (2, 0));
    let plain = |id| dto::DeleteAccount { id, with_transactions: false };
    let refused = api::delete_account(&store, plain(account.id)).await.unwrap_err().to_string();
    assert!(refused.contains("2 transactions") && refused.contains("1 imports"), "{refused}");
    api::delete_account(&store, plain(spare.id)).await.unwrap();
    assert_eq!(api::list_accounts(&store).await.unwrap().len(), 1);
    assert!(api::delete_account(&store, plain(spare.id)).await.is_err(), "already gone");

    // Rules: changing one of the user's re-categorises with the new version.
    let categories = api::list_categories(&store).await.unwrap();
    let category = |path: &str| categories.iter().find(|c| c.path == path).unwrap().id;
    let draft = |pattern: &str, category_id| dto::RuleDraft {
        field: "description".into(),
        op: "contains".into(),
        pattern: pattern.into(),
        direction: "debit".into(),
        amount_min: None,
        amount_max: None,
        account_id: None,
        category_id,
        priority: 100,
    };
    let quinta = || async {
        let query = dto::TxQuery { search: Some("quinta".into()), limit: 10, ..Default::default() };
        api::list_transactions(&store, query).await.unwrap().remove(0).category
    };
    api::add_rule(&store, draft("quinta do ze", category("Alimentação > Restauração"))).await.unwrap();
    assert_eq!(quinta().await.as_deref(), Some("Alimentação > Restauração"));
    let rules = api::list_rules(&store).await.unwrap();
    let mine = rules.iter().find(|r| !r.builtin).unwrap();

    // A rule knows how many transactions it decides, and they can be listed.
    assert_eq!(mine.transactions, 1);
    assert!(rules.iter().filter(|r| r.builtin).any(|r| r.transactions == 0), "most built-ins match nothing here");
    let by_mine = dto::TxQuery { rule_id: Some(mine.id), limit: 10, ..Default::default() };
    let decided = api::list_transactions(&store, by_mine).await.unwrap();
    assert_eq!(decided.iter().map(|t| t.description.contains("QUINTA DO ZE")).collect::<Vec<_>>(), [true]);

    // Each transaction says which rule chose its category: mine, or one that came with the app.
    let listed = api::list_transactions(&store, dto::TxQuery { limit: 10, ..Default::default() }).await.unwrap();
    let chosen_by = |text: &str| listed.iter().find(|t| t.description.contains(text)).unwrap().rule;
    assert_eq!(chosen_by("QUINTA DO ZE"), Some(dto::RuleRef { id: mine.id, builtin: false }));
    assert!(chosen_by("PINGO DOCE").is_some_and(|r| r.builtin));

    let changed = dto::RuleUpdate { id: mine.id, draft: draft("quinta do ze", category("Alimentação")) };
    api::update_rule(&store, changed).await.unwrap();
    assert_eq!(quinta().await.as_deref(), Some("Alimentação"));
    let no_match = dto::RuleUpdate { id: mine.id, draft: draft("nothing like it", category("Alimentação")) };
    assert_eq!(api::update_rule(&store, no_match).await.unwrap().uncategorised, 1);
    let after: Vec<dto::Rule> = api::list_rules(&store).await.unwrap().into_iter().filter(|r| !r.builtin).collect();
    assert_eq!((after.len(), after[0].id, after[0].pattern.as_str()), (1, mine.id, "nothing like it"));
    let empty = dto::RuleUpdate { id: mine.id, draft: draft("  ", category("Alimentação")) };
    assert!(api::update_rule(&store, empty).await.is_err());

    // A built-in rule can't be changed, only switched off and back on.
    let builtin = rules.iter().find(|r| r.builtin).unwrap();
    let attempt = dto::RuleUpdate { id: builtin.id, draft: draft("x", category("Alimentação")) };
    assert!(api::update_rule(&store, attempt).await.is_err());
    let enabled =
        || async { api::list_rules(&store).await.unwrap().into_iter().find(|r| r.id == builtin.id).unwrap().enabled };
    api::set_rule_enabled(&store, dto::EnableRule { id: builtin.id, enabled: false }).await.unwrap();
    assert!(!enabled().await);
    api::set_rule_enabled(&store, dto::EnableRule { id: builtin.id, enabled: true }).await.unwrap();
    assert!(enabled().await);

    // An account can go together with what was imported into it.
    api::delete_account(&store, dto::DeleteAccount { id: account.id, with_transactions: true }).await.unwrap();
    assert!(api::list_accounts(&store).await.unwrap().is_empty());
    assert!(api::list_imports(&store).await.unwrap().is_empty());
    let left = api::list_transactions(&store, dto::TxQuery { limit: 10, ..Default::default() }).await.unwrap();
    assert!(left.is_empty());
    assert_eq!(api::list_rules(&store).await.unwrap().iter().filter(|r| !r.builtin).count(), 1, "rules stay");
}

#[tokio::test]
async fn suggestions_and_categorising_several() {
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
        tx(2, -1_250, "COMPRA MB CARTAO **** 111* GRELHADOS ZXQ        3000-001 COIM"),
        tx(3, -900, "COMPRA MB CARTAO **** 222* GRELHADOS ZXQ        4000-001 PORT"),
        tx(4, -1_100, "COMPRA MB CARTAO **** 111* GRELHADOS ZXQ NORTE  4000-001 PORT"),
        tx(5, -500, "COMPRA MB CARTAO **** 111* LOJA WYK             1000-001 LISB"),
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
            start_date: None,
            rows: txs.into_iter().zip(fps).collect(),
        })
        .await
        .unwrap();
    api::categorise_all(&store).await.unwrap();

    // Oldest first: the four above, in order.
    let list = || async {
        let sort = Some(dto::TxSort { key: "date".into(), descending: false });
        api::list_transactions(&store, dto::TxQuery { limit: 10, sort, ..Default::default() }).await.unwrap()
    };
    let before = list().await;
    assert!(before.iter().all(|t| t.category.is_none() && t.suggestion.is_none()), "nothing to learn from yet");

    let categories = api::list_categories(&store).await.unwrap();
    let category = |path: &str| categories.iter().find(|c| c.path == path).unwrap().id;
    let restaurants = category("Alimentação > Restauração");
    let change = |txn_id, category_id| dto::CategoryChange { txn_id, category_id };

    // One by hand: the same merchant follows by itself, a similar one gets a suggestion.
    let one = dto::SetCategories { changes: vec![change(before[0].id, Some(restaurants))] };
    assert_eq!(api::set_categories(&store, one).await.unwrap().by_merchant, 1);
    let after = list().await;
    assert_eq!((after[0].source.as_str(), after[1].source.as_str()), ("manual", "merchant"));
    let suggestion = after[2].suggestion.clone().expect("the northern branch resembles the others");
    assert_eq!(
        (suggestion.category_id, suggestion.category.as_str(), suggestion.like.as_str()),
        (restaurants, "Alimentação > Restauração", "GRELHADOS ZXQ")
    );
    assert_eq!((after[2].category.as_deref(), after[3].suggestion.as_ref()), (None, None), "offered, not applied");
    assert!(after[0].suggestion.is_none() && after[1].suggestion.is_none(), "only for what has no category");

    // Several at once, each with its own category.
    let both = dto::SetCategories {
        changes: vec![change(after[2].id, Some(restaurants)), change(after[3].id, Some(category("Compras")))],
    };
    assert_eq!(api::set_categories(&store, both).await.unwrap().uncategorised, 0);
    let done = list().await;
    assert_eq!(
        done.iter().map(|t| t.category.as_deref().unwrap()).collect::<Vec<_>>(),
        ["Alimentação > Restauração", "Alimentação > Restauração", "Alimentação > Restauração", "Compras"]
    );

    // Handing one back (what Undo does), and all or nothing when something is wrong.
    let back = dto::SetCategories { changes: vec![change(done[3].id, None)] };
    assert_eq!(api::set_categories(&store, back).await.unwrap().uncategorised, 1);
    let wrong = dto::SetCategories { changes: vec![change(done[3].id, Some(restaurants)), change(Uuid::nil(), None)] };
    assert!(api::set_categories(&store, wrong).await.is_err());
    assert_eq!(list().await[3].category, None, "the valid half wasn't applied either");
}
