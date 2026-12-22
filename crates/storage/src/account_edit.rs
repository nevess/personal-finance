//! Changing and deleting accounts.

use std::collections::HashMap;

use chrono::Utc;
use pf_domain::AccountType;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QuerySelect};
use uuid::Uuid;

use crate::entities::{account, bank_account, import_batch, rule, txn};
use crate::store::{AccountRecord, Result, Store, StoreError};

/// What can change on an account. Its currency can't: its transactions are in it.
#[derive(Debug, Clone)]
pub struct AccountUpdate {
    pub name: String,
    pub institution: String,
    pub account_type: AccountType,
}

impl Store {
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
}
