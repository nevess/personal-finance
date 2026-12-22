use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use pf_domain::{AccountType, CategorySource, ImportSource, RawTransaction};
use sea_orm::sea_query::{Expr, OnConflict};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectOptions, ConnectionTrait, Database, DatabaseConnection,
    DbBackend, DbErr, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Statement, TransactionTrait,
};
use sea_orm_migration::{MigratorTrait, SchemaManager};
use uuid::Uuid;

use crate::entities::{account, import_batch, institution, txn};
use crate::migration::Migrator;

/// Rows per INSERT; keeps us well below SQLite's bound-parameter limit.
const INSERT_CHUNK: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Db(#[from] DbErr),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Schema(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaStatus {
    pub applied: Vec<String>,
    pub pending: Vec<String>,
    /// Applied in the database but unknown to this build: the DB is newer.
    pub unknown: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct NewAccount {
    pub name: String,
    pub institution: String,
    pub account_type: AccountType,
    pub currency: String,
    pub iban_masked: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRecord {
    pub id: Uuid,
    pub name: String,
    pub institution: String,
    pub account_type: AccountType,
    pub currency: String,
    pub iban_masked: Option<String>,
    pub archived: bool,
}

#[derive(Debug, Clone)]
pub struct NewImport {
    pub account_id: Uuid,
    pub source: ImportSource,
    pub file_name: Option<String>,
    pub file_hash: Option<String>,
    pub instance_id: Uuid,
    pub currency: String,
    /// Earlier transactions were left out of `rows`. `None`: nothing was.
    pub start_date: Option<NaiveDate>,
    /// Each transaction with its fingerprint.
    pub rows: Vec<(RawTransaction, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportOutcome {
    pub batch_id: Uuid,
    pub total: usize,
    pub inserted: usize,
}

impl ImportOutcome {
    pub fn duplicates(&self) -> usize {
        self.total - self.inserted
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportBatchRecord {
    pub id: Uuid,
    pub file_name: Option<String>,
    pub imported_at: DateTime<Utc>,
    pub inserted_count: i32,
}

#[derive(Debug, Clone, Default)]
pub struct TxFilter {
    pub account_id: Option<Uuid>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// Only these categories (the caller expands sub-categories).
    pub category_ids: Option<Vec<Uuid>>,
    /// Only transactions without a category.
    pub uncategorised: bool,
    /// Only those whose category this rule chose.
    pub rule_id: Option<Uuid>,
    pub limit: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionRecord {
    pub id: Uuid,
    pub account_id: Uuid,
    pub account_name: String,
    pub booking_date: NaiveDate,
    pub value_date: Option<NaiveDate>,
    pub amount_minor: i64,
    pub currency: String,
    pub description: String,
    pub operation_type: Option<String>,
    pub merchant: Option<String>,
    pub category_id: Option<Uuid>,
    /// Full path, e.g. "Alimentação > Supermercado".
    pub category: Option<String>,
    pub category_source: CategorySource,
    pub rule_id: Option<Uuid>,
    pub transfer_group_id: Option<Uuid>,
}

pub struct Store {
    pub(crate) db: DatabaseConnection,
}

impl Store {
    /// Connects without touching the schema. Use [`Store::migrate`] next.
    pub async fn connect(url: &str) -> Result<Self> {
        let mut options = ConnectOptions::new(url.to_owned());
        options.sqlx_logging(false);
        Ok(Self { db: Database::connect(options).await? })
    }

    pub fn backend_name(&self) -> &'static str {
        match self.db.get_database_backend() {
            DbBackend::Sqlite => "SQLite",
            DbBackend::Postgres => "PostgreSQL",
            DbBackend::MySql => "MySQL",
            _ => "unknown",
        }
    }

    pub async fn schema_status(&self) -> Result<SchemaStatus> {
        let known: Vec<String> = Migrator::migrations().iter().map(|m| m.name().to_owned()).collect();

        let applied: Vec<String> = if SchemaManager::new(&self.db).has_table("seaql_migrations").await? {
            let stmt = Statement::from_string(
                self.db.get_database_backend(),
                "SELECT version FROM seaql_migrations ORDER BY version",
            );
            self.db
                .query_all_raw(stmt)
                .await?
                .iter()
                .map(|row| row.try_get::<String>("", "version"))
                .collect::<std::result::Result<_, _>>()?
        } else {
            Vec::new()
        };

        Ok(SchemaStatus {
            pending: known.iter().filter(|k| !applied.contains(k)).cloned().collect(),
            unknown: applied.iter().filter(|a| !known.contains(a)).cloned().collect(),
            applied,
        })
    }

    /// Applies pending migrations. Refuses to run against a database whose
    /// schema is newer than this build, so an old instance can't corrupt it.
    pub async fn migrate(&self) -> Result<SchemaStatus> {
        let status = self.schema_status().await?;
        if !status.unknown.is_empty() {
            return Err(StoreError::Schema(format!(
                "the database was migrated by a newer version of the app ({}); update this app before using it",
                status.unknown.join(", ")
            )));
        }
        if !status.pending.is_empty() {
            Migrator::up(&self.db, None).await?;
        }
        self.schema_status().await
    }

    pub(crate) async fn get_or_create_institution(&self, name: &str) -> Result<institution::Model> {
        let find = || institution::Entity::find().filter(institution::Column::Name.eq(name)).one(&self.db);
        if let Some(existing) = find().await? {
            return Ok(existing);
        }
        let new = institution::ActiveModel {
            id: Set(Uuid::now_v7()),
            name: Set(name.to_owned()),
            bic: Set(None),
            created_at: Set(Utc::now()),
        };
        match new.insert(&self.db).await {
            Ok(model) => Ok(model),
            // Another instance may have created it at the same moment.
            Err(err) => find().await?.ok_or(StoreError::Db(err)),
        }
    }

    pub async fn create_account(&self, new: NewAccount) -> Result<AccountRecord> {
        let name = new.name.trim();
        let institution_name = new.institution.trim();
        let currency = new.currency.trim().to_ascii_uppercase();
        if name.is_empty() || institution_name.is_empty() {
            return Err(StoreError::Invalid("account name and institution are required".into()));
        }
        if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_alphabetic()) {
            return Err(StoreError::Invalid(format!("'{}' is not an ISO currency code like EUR", new.currency)));
        }
        if self.find_account(name).await?.is_some() {
            return Err(StoreError::Conflict(format!("an account named '{name}' already exists")));
        }

        let institution = self.get_or_create_institution(institution_name).await?;
        let now = Utc::now();
        let model = account::ActiveModel {
            id: Set(Uuid::now_v7()),
            institution_id: Set(institution.id),
            name: Set(name.to_owned()),
            account_type: Set(new.account_type.as_str().to_owned()),
            currency: Set(currency),
            iban_masked: Set(new.iban_masked.filter(|s| !s.trim().is_empty())),
            archived: Set(false),
            version: Set(1),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&self.db)
        .await?;
        account_record(model, &institution.name)
    }

    pub async fn list_accounts(&self) -> Result<Vec<AccountRecord>> {
        let institutions: HashMap<Uuid, String> =
            institution::Entity::find().all(&self.db).await?.into_iter().map(|i| (i.id, i.name)).collect();
        account::Entity::find()
            .order_by_asc(account::Column::Name)
            .all(&self.db)
            .await?
            .into_iter()
            .map(|a| {
                let inst = institutions.get(&a.institution_id).cloned().unwrap_or_default();
                account_record(a, &inst)
            })
            .collect()
    }

    /// Finds an account by id, exact name, or case-insensitive name.
    pub async fn find_account(&self, key: &str) -> Result<Option<AccountRecord>> {
        let key = key.trim();
        let accounts = self.list_accounts().await?;
        let by_id = Uuid::parse_str(key).ok();
        let found = accounts
            .iter()
            .find(|a| Some(a.id) == by_id || a.name == key)
            .or_else(|| accounts.iter().find(|a| a.name.to_lowercase() == key.to_lowercase()))
            .cloned();
        Ok(found)
    }

    pub async fn find_batch_by_hash(
        &self,
        account_id: Uuid,
        file_hash: &str,
        start_date: Option<NaiveDate>,
    ) -> Result<Option<ImportBatchRecord>> {
        let mut covers = sea_orm::Condition::any().add(import_batch::Column::StartDate.is_null());
        if let Some(start_date) = start_date {
            covers = covers.add(import_batch::Column::StartDate.lte(start_date));
        }
        Ok(import_batch::Entity::find()
            .filter(covers)
            .filter(import_batch::Column::AccountId.eq(account_id))
            .filter(import_batch::Column::FileHash.eq(file_hash))
            .order_by_desc(import_batch::Column::ImportedAt)
            .one(&self.db)
            .await?
            .map(|b| ImportBatchRecord {
                id: b.id,
                file_name: b.file_name,
                imported_at: b.imported_at,
                inserted_count: b.inserted_count,
            }))
    }

    /// Stores an import batch and its transactions in one DB transaction.
    /// Transactions whose fingerprint already exists are skipped, so this is
    /// safe to repeat and safe to run from several instances at once.
    pub async fn record_import(&self, import: NewImport) -> Result<ImportOutcome> {
        let batch_id = Uuid::now_v7();
        let now = Utc::now();
        let total = import.rows.len();
        let db_tx = self.db.begin().await?;

        import_batch::Entity::insert(import_batch::ActiveModel {
            id: Set(batch_id),
            account_id: Set(import.account_id),
            source: Set(import.source.as_str().to_owned()),
            file_name: Set(import.file_name),
            file_hash: Set(import.file_hash),
            instance_id: Set(import.instance_id),
            row_count: Set(i32::try_from(total).unwrap_or(i32::MAX)),
            inserted_count: Set(0),
            imported_at: Set(now),
            start_date: Set(import.start_date),
        })
        .exec_without_returning(&db_tx)
        .await?;

        let mut inserted: u64 = 0;
        for chunk in import.rows.chunks(INSERT_CHUNK) {
            let models = chunk.iter().map(|(t, fingerprint)| txn::ActiveModel {
                id: Set(Uuid::now_v7()),
                account_id: Set(import.account_id),
                import_batch_id: Set(Some(batch_id)),
                booking_date: Set(t.booking_date),
                value_date: Set(t.value_date),
                amount_minor: Set(t.amount_minor),
                currency: Set(import.currency.clone()),
                description_raw: Set(t.description.clone()),
                operation_type: Set(t.operation_type.clone()),
                description_norm: Set(None),
                merchant: Set(None),
                counterparty_iban: Set(t.counterparty_iban.clone()),
                balance_after_minor: Set(t.balance_after_minor),
                fingerprint: Set(fingerprint.clone()),
                category_id: Set(None),
                category_source: Set(CategorySource::None.as_str().to_owned()),
                rule_id: Set(None),
                transfer_group_id: Set(None),
                note: Set(None),
                version: Set(1),
                created_at: Set(now),
                updated_at: Set(now),
            });
            inserted += txn::Entity::insert_many(models)
                .on_conflict(OnConflict::column(txn::Column::Fingerprint).do_nothing().to_owned())
                .exec_without_returning(&db_tx)
                .await?;
        }

        let inserted = usize::try_from(inserted).unwrap_or(usize::MAX);
        import_batch::Entity::update_many()
            .col_expr(import_batch::Column::InsertedCount, Expr::value(i32::try_from(inserted).unwrap_or(i32::MAX)))
            .filter(import_batch::Column::Id.eq(batch_id))
            .exec(&db_tx)
            .await?;

        db_tx.commit().await?;
        Ok(ImportOutcome { batch_id, total, inserted })
    }

    /// Newest first.
    pub async fn list_transactions(&self, filter: &TxFilter) -> Result<Vec<TransactionRecord>> {
        let mut query = txn::Entity::find();
        if let Some(account_id) = filter.account_id {
            query = query.filter(txn::Column::AccountId.eq(account_id));
        }
        if let Some(from) = filter.from {
            query = query.filter(txn::Column::BookingDate.gte(from));
        }
        if let Some(to) = filter.to {
            query = query.filter(txn::Column::BookingDate.lte(to));
        }
        if let Some(ids) = &filter.category_ids {
            query = query.filter(txn::Column::CategoryId.is_in(ids.clone()));
        }
        if filter.uncategorised {
            query = query.filter(txn::Column::CategoryId.is_null());
        }
        if let Some(rule_id) = filter.rule_id {
            query = query.filter(txn::Column::RuleId.eq(rule_id));
        }
        let rows = query
            .order_by_desc(txn::Column::BookingDate)
            .order_by_desc(txn::Column::Id)
            .limit(filter.limit)
            .all(&self.db)
            .await?;

        let names: HashMap<Uuid, String> =
            account::Entity::find().all(&self.db).await?.into_iter().map(|a| (a.id, a.name)).collect();
        let categories: HashMap<Uuid, String> =
            self.list_categories().await?.into_iter().map(|c| (c.id, c.path)).collect();
        rows.into_iter()
            .map(|t| {
                Ok(TransactionRecord {
                    id: t.id,
                    account_id: t.account_id,
                    account_name: names.get(&t.account_id).cloned().unwrap_or_default(),
                    booking_date: t.booking_date,
                    value_date: t.value_date,
                    amount_minor: t.amount_minor,
                    currency: t.currency,
                    description: t.description_raw,
                    operation_type: t.operation_type,
                    merchant: t.merchant,
                    category_id: t.category_id,
                    category: t.category_id.and_then(|id| categories.get(&id).cloned()),
                    category_source: parse_column(&t.category_source)?,
                    rule_id: t.rule_id,
                    transfer_group_id: t.transfer_group_id,
                })
            })
            .collect()
    }
}

pub(crate) fn parse_column<T: std::str::FromStr<Err = pf_domain::UnknownVariant>>(value: &str) -> Result<T> {
    value.parse().map_err(|e: pf_domain::UnknownVariant| StoreError::Invalid(format!("corrupt row: {e}")))
}

fn account_record(model: account::Model, institution: &str) -> Result<AccountRecord> {
    Ok(AccountRecord {
        id: model.id,
        name: model.name,
        institution: institution.to_owned(),
        account_type: parse_column(&model.account_type)?,
        currency: model.currency,
        iban_masked: model.iban_masked,
        archived: model.archived,
    })
}
