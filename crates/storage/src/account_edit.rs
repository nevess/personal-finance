//! Changing and deleting accounts, and what was imported into them.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use pf_domain::{AccountType, ImportSource};
use sea_orm::sea_query::{Expr, Query};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect, TransactionTrait,
};
use uuid::Uuid;

use crate::entities::{account, bank_account, import_batch, rule, txn};
use crate::store::{AccountRecord, Result, Store, StoreError, parse_column};

/// What can change on an account. Its currency can't: its transactions are in it.
#[derive(Debug, Clone)]
pub struct AccountUpdate {
    pub name: String,
    pub institution: String,
    pub account_type: AccountType,
}

/// One import, for the history: a file, or a bank sync that brought something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastImport {
    pub account_id: Uuid,
    pub source: ImportSource,
    pub file_name: Option<String>,
    /// Transactions it contained, and how many of them were new.
    pub row_count: i32,
    pub inserted_count: i32,
    pub imported_at: DateTime<Utc>,
}

impl Store {
    /// The latest imports, newest first. Bank syncs that found nothing new
    /// are left out: there is one every few hours.
    pub async fn list_imports(&self, limit: u64) -> Result<Vec<PastImport>> {
        import_batch::Entity::find()
            .filter(
                Condition::any()
                    .add(import_batch::Column::Source.eq(ImportSource::File.as_str()))
                    .add(import_batch::Column::InsertedCount.gt(0)),
            )
            .order_by_desc(import_batch::Column::ImportedAt)
            .limit(limit)
            .all(&self.db)
            .await?
            .into_iter()
            .map(|b| {
                Ok(PastImport {
                    account_id: b.account_id,
                    source: parse_column(&b.source)?,
                    file_name: b.file_name,
                    row_count: b.row_count,
                    inserted_count: b.inserted_count,
                    imported_at: b.imported_at,
                })
            })
            .collect()
    }

    /// How many transactions each account has (accounts with none are absent).
    pub async fn account_transaction_counts(&self) -> Result<HashMap<Uuid, u64>> {
        let rows: Vec<(Uuid, i64)> = txn::Entity::find()
            .select_only()
            .column(txn::Column::AccountId)
            .column_as(txn::Column::Id.count(), "n")
            .group_by(txn::Column::AccountId)
            .into_tuple()
            .all(&self.db)
            .await?;
        Ok(rows.into_iter().map(|(id, n)| (id, u64::try_from(n).unwrap_or(0))).collect())
    }

    pub async fn update_account(&self, id: Uuid, update: AccountUpdate) -> Result<AccountRecord> {
        let name = update.name.trim();
        let institution_name = update.institution.trim();
        if name.is_empty() || institution_name.is_empty() {
            return Err(StoreError::Invalid("account name and institution are required".into()));
        }
        let gone = || StoreError::Invalid("that account no longer exists".into());
        let existing = account::Entity::find_by_id(id).one(&self.db).await?.ok_or_else(gone)?;
        let taken = |a: &AccountRecord| a.id != id && a.name.to_lowercase() == name.to_lowercase();
        if self.list_accounts().await?.iter().any(taken) {
            return Err(StoreError::Conflict(format!("an account named '{name}' already exists")));
        }

        let institution = self.get_or_create_institution(institution_name).await?;
        let version = existing.version;
        let mut model: account::ActiveModel = existing.into();
        model.name = Set(name.to_owned());
        model.institution_id = Set(institution.id);
        model.account_type = Set(update.account_type.as_str().to_owned());
        model.version = Set(version + 1);
        model.updated_at = Set(Utc::now());
        model.update(&self.db).await?;
        self.list_accounts().await?.into_iter().find(|a| a.id == id).ok_or_else(gone)
    }

    /// Deletes an account nothing refers to. One with transactions, imports,
    /// rules of its own or a linked bank account is refused, saying why.
    pub async fn delete_account(&self, id: Uuid) -> Result<()> {
        let existing = account::Entity::find_by_id(id)
            .one(&self.db)
            .await?
            .ok_or_else(|| StoreError::Invalid("that account no longer exists".into()))?;
        let uses = [
            (txn::Entity::find().filter(txn::Column::AccountId.eq(id)).count(&self.db).await?, "transactions"),
            (
                import_batch::Entity::find().filter(import_batch::Column::AccountId.eq(id)).count(&self.db).await?,
                "imports",
            ),
            (rule::Entity::find().filter(rule::Column::AccountId.eq(id)).count(&self.db).await?, "rules"),
            (
                bank_account::Entity::find().filter(bank_account::Column::AccountId.eq(id)).count(&self.db).await?,
                "linked bank accounts",
            ),
        ];
        let uses: Vec<String> = uses.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
        if !uses.is_empty() {
            return Err(StoreError::Conflict(format!(
                "'{}' is still in use ({}); only an unused account can be deleted",
                existing.name,
                uses.join(", ")
            )));
        }
        account::Entity::delete_by_id(id).exec(&self.db).await?;
        Ok(())
    }

    /// Deletes an account with everything imported into it, all or nothing:
    /// its transactions and import history, and the rules that apply only
    /// to it. A bank account that fed it stays connected, linked to nothing.
    /// Returns the number of transactions deleted.
    pub async fn delete_account_with_data(&self, id: Uuid) -> Result<u64> {
        account::Entity::find_by_id(id)
            .one(&self.db)
            .await?
            .ok_or_else(|| StoreError::Invalid("that account no longer exists".into()))?;
        let db_tx = self.db.begin().await?;
        // Rules made from one of its transactions stay, without that origin.
        let its_transactions = Query::select()
            .column(txn::Column::Id)
            .from(txn::Entity)
            .and_where(txn::Column::AccountId.eq(id))
            .to_owned();
        rule::Entity::update_many()
            .col_expr(rule::Column::CreatedFromTxnId, Expr::value(None::<Uuid>))
            .filter(rule::Column::CreatedFromTxnId.in_subquery(its_transactions))
            .exec(&db_tx)
            .await?;
        let deleted =
            txn::Entity::delete_many().filter(txn::Column::AccountId.eq(id)).exec(&db_tx).await?.rows_affected;
        import_batch::Entity::delete_many().filter(import_batch::Column::AccountId.eq(id)).exec(&db_tx).await?;
        rule::Entity::delete_many().filter(rule::Column::AccountId.eq(id)).exec(&db_tx).await?;
        bank_account::Entity::update_many()
            .col_expr(bank_account::Column::AccountId, Expr::value(None::<Uuid>))
            .filter(bank_account::Column::AccountId.eq(id))
            .exec(&db_tx)
            .await?;
        account::Entity::delete_by_id(id).exec(&db_tx).await?;
        db_tx.commit().await?;
        tracing::info!("account deleted with {deleted} transactions");
        Ok(deleted)
    }
}
