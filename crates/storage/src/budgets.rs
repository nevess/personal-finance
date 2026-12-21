//! Budget rows. Which amount applies to which month is decided in the
//! service crate; storage only keeps the dated rows.

use chrono::{Datelike, NaiveDate, Utc};
use pf_domain::CategoryKind;
use sea_orm::sea_query::{Expr, ExprTrait, OnConflict};
use sea_orm::{ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use uuid::Uuid;

use crate::entities::budget;
use crate::store::{Result, Store, StoreError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetRecord {
    pub id: Uuid,
    pub category_id: Uuid,
    /// Monthly limit in minor units; 0 = no budget from `valid_from` on.
    pub amount_minor: i64,
    /// First day of the month this amount starts applying.
    pub valid_from: NaiveDate,
}

impl Store {
    /// All rows, ordered by category then month.
    pub async fn list_budgets(&self) -> Result<Vec<BudgetRecord>> {
        Ok(budget::Entity::find()
            .order_by_asc(budget::Column::CategoryId)
            .order_by_asc(budget::Column::ValidFrom)
            .all(&self.db)
            .await?
            .into_iter()
            .map(|b| BudgetRecord {
                id: b.id,
                category_id: b.category_id,
                amount_minor: b.amount_minor,
                valid_from: b.valid_from,
            })
            .collect())
    }

    /// Sets the monthly amount for a category from `month` on (any day of
    /// that month). `0` removes the budget from that month on. Only expense
    /// categories can have a budget.
    pub async fn set_budget(&self, category_id: Uuid, month: NaiveDate, amount_minor: i64) -> Result<()> {
        if amount_minor < 0 {
            return Err(StoreError::Invalid("a budget can't be negative".into()));
        }
        let category = self
            .list_categories()
            .await?
            .into_iter()
            .find(|c| c.id == category_id)
            .ok_or_else(|| StoreError::Invalid("category not found".into()))?;
        if amount_minor > 0 && category.kind != CategoryKind::Expense {
            return Err(StoreError::Invalid(format!("'{}' isn't an expense category", category.path)));
        }
        let valid_from = month.with_day(1).ok_or_else(|| StoreError::Invalid("invalid month".into()))?;
        let now = Utc::now();
        budget::Entity::insert(budget::ActiveModel {
            id: Set(Uuid::now_v7()),
            category_id: Set(category_id),
            amount_minor: Set(amount_minor),
            valid_from: Set(valid_from),
            version: Set(1),
            created_at: Set(now),
            updated_at: Set(now),
        })
        .on_conflict(
            OnConflict::columns([budget::Column::CategoryId, budget::Column::ValidFrom])
                .update_columns([budget::Column::AmountMinor, budget::Column::UpdatedAt])
                .value(budget::Column::Version, Expr::col(budget::Column::Version).add(1))
                .to_owned(),
        )
        .exec_without_returning(&self.db)
        .await?;
        Ok(())
    }

    /// Deletes every row of a category (its whole budget history).
    pub async fn clear_budget_history(&self, category_id: Uuid) -> Result<()> {
        budget::Entity::delete_many().filter(budget::Column::CategoryId.eq(category_id)).exec(&self.db).await?;
        Ok(())
    }
}
