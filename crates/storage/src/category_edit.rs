//! Editing the category tree: rename, move, change kind, archive/restore,
//! delete (optionally merging into another category).
//!
//! Invariants kept here:
//! - a sub-category has its parent's kind (changing a top-level kind
//!   cascades; moving a category adopts the new parent's kind);
//! - no cycles, no two siblings with the same name (case/accent-insensitive);
//! - archiving cascades down, restoring also restores the ancestors;
//! - built-in categories can't be deleted (archive them instead);
//! - edits use the row version, so a change made meanwhile on another app
//!   instance is reported instead of overwritten.

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use pf_domain::{CategoryKind, CategorySource};
use sea_orm::sea_query::{Expr, ExprTrait};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QuerySelect, TransactionTrait};
use uuid::Uuid;

use crate::categorisation::{CategoryRecord, fold_key, valid_category_name};
use crate::entities::{category, merchant_memory, rule, txn};
use crate::store::{Result, Store, StoreError};

#[derive(Debug, Clone)]
pub struct CategoryUpdate {
    pub id: Uuid,
    /// The version the edit was based on.
    pub version: i32,
    pub name: String,
    pub parent_id: Option<Uuid>,
    /// Only used for top-level categories; sub-categories take the parent's.
    pub kind: CategoryKind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CategoryUsage {
    pub transactions: u64,
    /// Of those, categorised by hand.
    pub manual: u64,
    pub rules: u64,
    pub merchants: u64,
    pub children: u64,
}

/// Ids of every category below `id` (not including it).
fn descendants(id: Uuid, all: &[CategoryRecord]) -> HashSet<Uuid> {
    let mut found = HashSet::new();
    let mut frontier = vec![id];
    while let Some(parent) = frontier.pop() {
        for c in all.iter().filter(|c| c.parent_id == Some(parent)) {
            if found.insert(c.id) {
                frontier.push(c.id);
            }
        }
    }
    found
}

fn ancestors(id: Uuid, all: &[CategoryRecord]) -> Vec<Uuid> {
    let by_id: HashMap<Uuid, &CategoryRecord> = all.iter().map(|c| (c.id, c)).collect();
    let mut out = Vec::new();
    let mut current = by_id.get(&id).and_then(|c| c.parent_id);
    while let Some(p) = current {
        if out.contains(&p) {
            break;
        }
        out.push(p);
        current = by_id.get(&p).and_then(|c| c.parent_id);
    }
    out
}

fn find(all: &[CategoryRecord], id: Uuid) -> Result<&CategoryRecord> {
    all.iter().find(|c| c.id == id).ok_or_else(|| StoreError::Invalid("category not found".into()))
}

impl Store {
    pub async fn update_category(&self, update: CategoryUpdate) -> Result<CategoryRecord> {
        let all = self.list_categories().await?;
        let current = find(&all, update.id)?;
        let name = valid_category_name(&update.name)?;

        let parent = match update.parent_id {
            Some(p) if p == update.id || descendants(update.id, &all).contains(&p) => {
                return Err(StoreError::Invalid("a category can't be moved inside itself".into()));
            }
            Some(p) => Some(find(&all, p)?),
            None => None,
        };
        if parent.is_some_and(|p| p.archived) && !current.archived {
            return Err(StoreError::Invalid("the parent category is archived".into()));
        }
        if all
            .iter()
            .any(|c| c.id != update.id && c.parent_id == update.parent_id && fold_key(&c.name) == fold_key(name))
        {
            return Err(StoreError::Conflict(format!("category '{name}' already exists there")));
        }
        let kind = parent.map(|p| p.kind).unwrap_or(update.kind);

        let db_tx = self.db.begin().await?;
        let now = Utc::now();
        let updated = category::Entity::update_many()
            .col_expr(category::Column::Name, Expr::value(name))
            .col_expr(category::Column::ParentId, Expr::value(update.parent_id))
            .col_expr(category::Column::Kind, Expr::value(kind.as_str()))
            .col_expr(category::Column::UpdatedAt, Expr::value(now))
            .col_expr(category::Column::Version, Expr::col(category::Column::Version).add(1))
            .filter(category::Column::Id.eq(update.id))
            .filter(category::Column::Version.eq(update.version))
            .exec(&db_tx)
            .await?;
        if updated.rows_affected == 0 {
            return Err(StoreError::Conflict(
                "this category was changed elsewhere in the meantime; reload and try again".into(),
            ));
        }
        let below: Vec<Uuid> = descendants(update.id, &all).into_iter().collect();
        if !below.is_empty() {
            category::Entity::update_many()
                .col_expr(category::Column::Kind, Expr::value(kind.as_str()))
                .col_expr(category::Column::UpdatedAt, Expr::value(now))
                .col_expr(category::Column::Version, Expr::col(category::Column::Version).add(1))
                .filter(category::Column::Id.is_in(below))
                .filter(category::Column::Kind.ne(kind.as_str()))
                .exec(&db_tx)
                .await?;
        }
        db_tx.commit().await?;

        let refreshed = self.list_categories().await?;
        Ok(find(&refreshed, update.id)?.clone())
    }

    /// Archiving also archives the sub-categories; restoring also restores
    /// the sub-categories and the ancestors.
    pub async fn set_category_archived(&self, id: Uuid, archived: bool) -> Result<()> {
        let all = self.list_categories().await?;
        find(&all, id)?;
        let mut ids: Vec<Uuid> = descendants(id, &all).into_iter().collect();
        ids.push(id);
        if !archived {
            ids.extend(ancestors(id, &all));
        }
        category::Entity::update_many()
            .col_expr(category::Column::Archived, Expr::value(archived))
            .col_expr(category::Column::UpdatedAt, Expr::value(Utc::now()))
            .col_expr(category::Column::Version, Expr::col(category::Column::Version).add(1))
            .filter(category::Column::Id.is_in(ids))
            .filter(category::Column::Archived.ne(archived))
            .exec(&self.db)
            .await?;
        Ok(())
    }

    pub async fn category_usage(&self, id: Uuid) -> Result<CategoryUsage> {
        let in_category = || txn::Entity::find().filter(txn::Column::CategoryId.eq(id));
        Ok(CategoryUsage {
            transactions: in_category().count(&self.db).await?,
            manual: in_category()
                .filter(txn::Column::CategorySource.eq(CategorySource::Manual.as_str()))
                .count(&self.db)
                .await?,
            rules: rule::Entity::find().filter(rule::Column::CategoryId.eq(id)).count(&self.db).await?,
            merchants: merchant_memory::Entity::find()
                .filter(merchant_memory::Column::CategoryId.eq(id))
                .count(&self.db)
                .await?,
            children: category::Entity::find().filter(category::Column::ParentId.eq(id)).count(&self.db).await?,
        })
    }

    /// Number of transactions per category (directly, not including
    /// sub-categories).
    pub async fn category_transaction_counts(&self) -> Result<HashMap<Uuid, u64>> {
        let rows: Vec<(Option<Uuid>, i64)> = txn::Entity::find()
            .select_only()
            .column(txn::Column::CategoryId)
            .column_as(txn::Column::Id.count(), "n")
            .group_by(txn::Column::CategoryId)
            .into_tuple()
            .all(&self.db)
            .await?;
        Ok(rows.into_iter().filter_map(|(id, n)| id.map(|id| (id, u64::try_from(n).unwrap_or(0)))).collect())
    }

    /// Deletes a category of the user's. Its transactions, rules and
    /// remembered merchants move to `reassign_to`, or (with `None`) the
    /// transactions become uncategorised and the rules and memories go.
    pub async fn delete_category(&self, id: Uuid, reassign_to: Option<Uuid>) -> Result<()> {
        let all = self.list_categories().await?;
        let current = find(&all, id)?;
        if current.builtin {
            return Err(StoreError::Invalid("built-in categories can't be deleted; archive it instead".into()));
        }
        if all.iter().any(|c| c.parent_id == Some(id)) {
            return Err(StoreError::Invalid("move or delete its sub-categories first".into()));
        }
        if let Some(target) = reassign_to {
            if target == id {
                return Err(StoreError::Invalid("can't move transactions to the category being deleted".into()));
            }
            find(&all, target)?;
        }

        let now = Utc::now();
        let db_tx = self.db.begin().await?;
        let txns = txn::Entity::update_many()
            .col_expr(txn::Column::UpdatedAt, Expr::value(now))
            .col_expr(txn::Column::Version, Expr::col(txn::Column::Version).add(1))
            .filter(txn::Column::CategoryId.eq(id));
        match reassign_to {
            Some(target) => {
                txns.col_expr(txn::Column::CategoryId, Expr::value(target)).exec(&db_tx).await?;
                rule::Entity::update_many()
                    .col_expr(rule::Column::CategoryId, Expr::value(target))
                    .col_expr(rule::Column::UpdatedAt, Expr::value(now))
                    .filter(rule::Column::CategoryId.eq(id))
                    .exec(&db_tx)
                    .await?;
                merchant_memory::Entity::update_many()
                    .col_expr(merchant_memory::Column::CategoryId, Expr::value(target))
                    .filter(merchant_memory::Column::CategoryId.eq(id))
                    .exec(&db_tx)
                    .await?;
            }
            None => {
                txns.col_expr(txn::Column::CategoryId, Expr::value(Option::<Uuid>::None))
                    .col_expr(txn::Column::CategorySource, Expr::value(CategorySource::None.as_str()))
                    .col_expr(txn::Column::RuleId, Expr::value(Option::<Uuid>::None))
                    .exec(&db_tx)
                    .await?;
                rule::Entity::delete_many().filter(rule::Column::CategoryId.eq(id)).exec(&db_tx).await?;
                merchant_memory::Entity::delete_many()
                    .filter(merchant_memory::Column::CategoryId.eq(id))
                    .exec(&db_tx)
                    .await?;
            }
        }
        category::Entity::delete_by_id(id).exec(&db_tx).await?;
        db_tx.commit().await?;
        Ok(())
    }
}

/// Kinds a user can pick for a top-level category.
pub const CATEGORY_KINDS: [CategoryKind; 4] =
    [CategoryKind::Expense, CategoryKind::Income, CategoryKind::Transfer, CategoryKind::Ignore];
