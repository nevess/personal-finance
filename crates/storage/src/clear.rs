//! Clearing the imported data, to start over without losing the setup.

use pf_domain::CategorySource;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, TransactionTrait};
use uuid::Uuid;

use crate::entities::{bank_account, import_batch, rule, txn};
use crate::store::{Result, Store};

/// What [`Store::clear_imported_data`] would delete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportedData {
    pub transactions: u64,
    /// Of those, how many were categorised by hand.
    pub manual: u64,
    pub imports: u64,
    /// Accounts linked to a bank: the next sync downloads their history again.
    pub linked_accounts: u64,
}

impl Store {
    pub async fn imported_data(&self) -> Result<ImportedData> {
        Ok(ImportedData {
            transactions: txn::Entity::find().count(&self.db).await?,
            manual: txn::Entity::find()
                .filter(txn::Column::CategorySource.eq(CategorySource::Manual.as_str()))
                .count(&self.db)
                .await?,
            imports: import_batch::Entity::find().count(&self.db).await?,
            linked_accounts: bank_account::Entity::find()
                .filter(bank_account::Column::AccountId.is_not_null())
                .count(&self.db)
                .await?,
        })
    }

    /// Deletes every transaction and the import history, from files and bank
    /// sync alike, all or nothing. Everything else stays: accounts,
    /// categories, rules, remembered merchants, budgets, bank connections.
    /// Returns the number of transactions deleted.
    pub async fn clear_imported_data(&self) -> Result<u64> {
        let db_tx = self.db.begin().await?;
        let deleted = txn::Entity::delete_many().exec(&db_tx).await?.rows_affected;
        // With the history gone, the same file can be imported again.
        import_batch::Entity::delete_many().exec(&db_tx).await?;
        rule::Entity::update_many()
            .col_expr(rule::Column::CreatedFromTxnId, Expr::value(None::<Uuid>))
            .filter(rule::Column::CreatedFromTxnId.is_not_null())
            .exec(&db_tx)
            .await?;
        // Otherwise the next sync would only bring the last few days.
        bank_account::Entity::update_many()
            .col_expr(bank_account::Column::LastSyncedAt, Expr::value(None::<chrono::DateTime<chrono::Utc>>))
            .exec(&db_tx)
            .await?;
        db_tx.commit().await?;
        tracing::info!("imported data cleared: {deleted} transactions deleted");
        Ok(deleted)
    }
}
