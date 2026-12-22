//! Categories, rules, merchant memory, and writing categorisation results.

use std::collections::HashMap;

use chrono::{NaiveDate, Utc};
use pf_domain::defaults::{self, PATH_SEPARATOR};
use pf_domain::{CategoryKind, CategorySource, Direction, MatchField, MatchOp};
use sea_orm::sea_query::{Expr, ExprTrait, OnConflict};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    TransactionTrait,
};
use uuid::Uuid;

use crate::entities::{category, merchant_memory, rule, txn};
use crate::store::{Result, Store, StoreError, parse_column};

const MANUAL: &str = "manual";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryRecord {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub kind: CategoryKind,
    /// e.g. "Alimentação > Supermercado".
    pub path: String,
    pub depth: usize,
    pub irs_category: Option<String>,
    pub archived: bool,
    /// One of the default categories: can be renamed, moved or archived,
    /// but not deleted (the startup sync would bring it back).
    pub builtin: bool,
    /// For optimistic locking when editing.
    pub version: i32,
}

#[derive(Debug, Clone)]
pub struct NewCategory {
    pub name: String,
    pub parent_id: Option<Uuid>,
    /// Defaults to the parent's kind, or `expense` at the top level.
    pub kind: Option<CategoryKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleRecord {
    pub id: Uuid,
    pub priority: i32,
    pub name: Option<String>,
    pub enabled: bool,
    pub builtin: bool,
    pub field: MatchField,
    pub op: MatchOp,
    pub pattern: String,
    pub direction: Direction,
    pub amount_min: Option<i64>,
    pub amount_max: Option<i64>,
    pub account_id: Option<Uuid>,
    pub category_id: Uuid,
}

#[derive(Debug, Clone)]
pub struct NewRule {
    pub priority: i32,
    pub name: Option<String>,
    pub field: MatchField,
    pub op: MatchOp,
    pub pattern: String,
    pub direction: Direction,
    pub amount_min: Option<i64>,
    pub amount_max: Option<i64>,
    pub account_id: Option<Uuid>,
    pub category_id: Uuid,
    pub created_from_txn_id: Option<Uuid>,
}

/// What categorisation needs to know about a stored transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategorisationRow {
    pub id: Uuid,
    pub account_id: Uuid,
    pub booking_date: NaiveDate,
    pub amount_minor: i64,
    pub currency: String,
    pub description_raw: String,
    pub operation_type: Option<String>,
    pub description_norm: Option<String>,
    pub merchant: Option<String>,
    pub category_id: Option<Uuid>,
    pub category_source: CategorySource,
    pub rule_id: Option<Uuid>,
    pub transfer_group_id: Option<Uuid>,
}

/// New categorisation state for one transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategorisationUpdate {
    pub id: Uuid,
    pub description_norm: String,
    pub merchant: Option<String>,
    /// `None`: leave the category columns alone (manual transactions).
    pub category: Option<CategoryAssignment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryAssignment {
    pub category_id: Option<Uuid>,
    pub source: CategorySource,
    pub rule_id: Option<Uuid>,
    pub transfer_group_id: Option<Uuid>,
}

impl Store {
    /// Inserts the default categories and built-in rules that are missing, so
    /// a new database gets the full set and an existing one picks up new
    /// built-ins. Existing rows are never changed; a built-in rule the user
    /// doesn't want is disabled rather than deleted, so it doesn't come back.
    /// Safe to run concurrently: ids are deterministic and inserts skip rows
    /// that already exist. Returns how many rows were added.
    pub async fn sync_defaults(&self) -> Result<u64> {
        let now = Utc::now();
        let db_tx = self.db.begin().await?;

        let categories = defaults::CATEGORIES.iter().enumerate().map(|(i, c)| category::ActiveModel {
            id: Set(c.id()),
            parent_id: Set(c.parent_id()),
            name: Set(c.name().to_owned()),
            kind: Set(c.kind.as_str().to_owned()),
            irs_category: Set(c.irs_category.map(str::to_owned)),
            sort: Set(i32::try_from(i).unwrap_or(i32::MAX)),
            archived: Set(false),
            version: Set(1),
            created_at: Set(now),
            updated_at: Set(now),
        });
        let mut added = category::Entity::insert_many(categories)
            .on_conflict(OnConflict::column(category::Column::Id).do_nothing().to_owned())
            .exec_without_returning(&db_tx)
            .await?;

        let rules = defaults::rules().into_iter().map(|r| rule::ActiveModel {
            id: Set(r.id()),
            priority: Set(r.priority),
            name: Set(None),
            enabled: Set(true),
            builtin: Set(true),
            match_field: Set(r.field.as_str().to_owned()),
            match_op: Set(r.op.as_str().to_owned()),
            pattern: Set(r.pattern.to_owned()),
            direction: Set(r.direction.as_str().to_owned()),
            amount_min: Set(None),
            amount_max: Set(None),
            account_id: Set(None),
            category_id: Set(r.category_id()),
            created_from_txn_id: Set(None),
            version: Set(1),
            created_at: Set(now),
            updated_at: Set(now),
        });
        added += rule::Entity::insert_many(rules.collect::<Vec<_>>())
            .on_conflict(OnConflict::column(rule::Column::Id).do_nothing().to_owned())
            .exec_without_returning(&db_tx)
            .await?;

        db_tx.commit().await?;
        Ok(added)
    }

    /// All categories in tree order (each parent followed by its children).
    pub async fn list_categories(&self) -> Result<Vec<CategoryRecord>> {
        let models = category::Entity::find()
            .order_by_asc(category::Column::Sort)
            .order_by_asc(category::Column::Name)
            .all(&self.db)
            .await?;
        let by_id: HashMap<Uuid, &category::Model> = models.iter().map(|m| (m.id, m)).collect();

        let path_of = |m: &category::Model| {
            let mut parts = vec![m.name.clone()];
            let mut parent = m.parent_id;
            // Bounded walk in case of a corrupt cycle.
            for _ in 0..16 {
                let Some(p) = parent.and_then(|id| by_id.get(&id)) else { break };
                parts.push(p.name.clone());
                parent = p.parent_id;
            }
            parts.reverse();
            parts
        };

        fn visit(
            parent: Option<Uuid>,
            models: &[category::Model],
            path_of: &dyn Fn(&category::Model) -> Vec<String>,
            records: &mut Vec<CategoryRecord>,
        ) -> Result<()> {
            for m in models.iter().filter(|m| m.parent_id == parent) {
                let parts = path_of(m);
                records.push(CategoryRecord {
                    id: m.id,
                    parent_id: m.parent_id,
                    name: m.name.clone(),
                    kind: parse_column(&m.kind)?,
                    depth: parts.len() - 1,
                    path: parts.join(PATH_SEPARATOR),
                    irs_category: m.irs_category.clone(),
                    archived: m.archived,
                    builtin: defaults::CATEGORIES.iter().any(|d| d.id() == m.id),
                    version: m.version,
                });
                visit(Some(m.id), models, path_of, records)?;
            }
            Ok(())
        }

        let mut records = Vec::with_capacity(models.len());
        visit(None, &models, &path_of, &mut records)?;
        Ok(records)
    }

    /// Finds a category by full path or by unique name (case- and
    /// accent-insensitive, " > " or "/" between levels).
    pub async fn find_category(&self, key: &str) -> Result<CategoryRecord> {
        let wanted = fold_key(&key.replace('/', PATH_SEPARATOR));
        let categories = self.list_categories().await?;
        if let Some(c) = categories.iter().find(|c| fold_key(&c.path) == wanted) {
            return Ok(c.clone());
        }
        let by_name: Vec<&CategoryRecord> = categories.iter().filter(|c| fold_key(&c.name) == wanted).collect();
        match by_name.as_slice() {
            [one] => Ok((*one).clone()),
            [] => Err(StoreError::Invalid(format!("no category '{key}'. See: pf category list"))),
            many => Err(StoreError::Invalid(format!(
                "'{key}' is ambiguous: {}",
                many.iter().map(|c| c.path.as_str()).collect::<Vec<_>>().join(", ")
            ))),
        }
    }

    pub async fn create_category(&self, new: NewCategory) -> Result<CategoryRecord> {
        let name = valid_category_name(&new.name)?;
        let categories = self.list_categories().await?;
        let parent = match new.parent_id {
            Some(id) => Some(
                categories
                    .iter()
                    .find(|c| c.id == id)
                    .ok_or_else(|| StoreError::Invalid("parent category not found".into()))?,
            ),
            None => None,
        };
        if parent.is_some_and(|p| p.archived) {
            return Err(StoreError::Invalid("the parent category is archived".into()));
        }
        if categories.iter().any(|c| c.parent_id == new.parent_id && fold_key(&c.name) == fold_key(name)) {
            return Err(StoreError::Conflict(format!("category '{name}' already exists there")));
        }
        // A sub-category always has its parent's kind.
        let kind = parent.map(|p| p.kind).or(new.kind).unwrap_or(CategoryKind::Expense);
        let now = Utc::now();
        let sort = categories.len() as i32 + 1000;
        let model = category::ActiveModel {
            id: Set(Uuid::now_v7()),
            parent_id: Set(new.parent_id),
            name: Set(name.to_owned()),
            kind: Set(kind.as_str().to_owned()),
            irs_category: Set(None),
            sort: Set(sort),
            archived: Set(false),
            version: Set(1),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&self.db)
        .await?;
        let created = self.list_categories().await?.into_iter().find(|c| c.id == model.id);
        created.ok_or_else(|| StoreError::Invalid("category vanished after insert".into()))
    }

    pub async fn list_rules(&self) -> Result<Vec<RuleRecord>> {
        rule::Entity::find()
            .order_by_asc(rule::Column::Priority)
            .order_by_asc(rule::Column::Id)
            .all(&self.db)
            .await?
            .into_iter()
            .map(rule_record)
            .collect()
    }

    pub async fn create_rule(&self, new: NewRule) -> Result<RuleRecord> {
        let now = Utc::now();
        let model = rule::ActiveModel {
            id: Set(Uuid::now_v7()),
            priority: Set(new.priority),
            name: Set(new.name),
            enabled: Set(true),
            builtin: Set(false),
            match_field: Set(new.field.as_str().to_owned()),
            match_op: Set(new.op.as_str().to_owned()),
            pattern: Set(new.pattern.trim().to_owned()),
            direction: Set(new.direction.as_str().to_owned()),
            amount_min: Set(new.amount_min),
            amount_max: Set(new.amount_max),
            account_id: Set(new.account_id),
            category_id: Set(new.category_id),
            created_from_txn_id: Set(new.created_from_txn_id),
            version: Set(1),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&self.db)
        .await?;
        rule_record(model)
    }

    /// Replaces what a rule of the user's matches and assigns. Built-in rules
    /// can only be switched off and on.
    pub async fn update_rule(&self, id: Uuid, new: NewRule) -> Result<RuleRecord> {
        let existing = rule::Entity::find_by_id(id)
            .one(&self.db)
            .await?
            .ok_or_else(|| StoreError::Invalid("that rule no longer exists".into()))?;
        if existing.builtin {
            return Err(StoreError::Invalid("built-in rules can't be changed; disable it and add your own".into()));
        }
        let version = existing.version;
        let mut model: rule::ActiveModel = existing.into();
        model.priority = Set(new.priority);
        model.match_field = Set(new.field.as_str().to_owned());
        model.match_op = Set(new.op.as_str().to_owned());
        model.pattern = Set(new.pattern.trim().to_owned());
        model.direction = Set(new.direction.as_str().to_owned());
        model.amount_min = Set(new.amount_min);
        model.amount_max = Set(new.amount_max);
        model.account_id = Set(new.account_id);
        model.category_id = Set(new.category_id);
        model.version = Set(version + 1);
        model.updated_at = Set(Utc::now());
        rule_record(model.update(&self.db).await?)
    }

    /// How many transactions get their category from each rule (rules that
    /// decide none are absent).
    pub async fn rule_transaction_counts(&self) -> Result<HashMap<Uuid, u64>> {
        let rows: Vec<(Option<Uuid>, i64)> = txn::Entity::find()
            .select_only()
            .column(txn::Column::RuleId)
            .column_as(txn::Column::Id.count(), "n")
            .filter(txn::Column::RuleId.is_not_null())
            .group_by(txn::Column::RuleId)
            .into_tuple()
            .all(&self.db)
            .await?;
        Ok(rows.into_iter().filter_map(|(id, n)| id.map(|id| (id, u64::try_from(n).unwrap_or(0)))).collect())
    }

    /// Finds a rule by full id or by the end of its id (as `pf` displays it).
    pub async fn find_rule(&self, key: &str) -> Result<RuleRecord> {
        let rules = self.list_rules().await?;
        let ids: Vec<Uuid> = rules.iter().map(|r| r.id).collect();
        let id = resolve_id(key, &ids, "rule")?;
        Ok(rules.into_iter().find(|r| r.id == id).expect("resolved from this list"))
    }

    /// Deletes a rule. Transactions it categorised keep their category until
    /// the next re-categorisation.
    pub async fn delete_rule(&self, id: Uuid) -> Result<()> {
        rule::Entity::delete_by_id(id).exec(&self.db).await?;
        Ok(())
    }

    pub async fn set_rule_enabled(&self, id: Uuid, enabled: bool) -> Result<()> {
        rule::Entity::update_many()
            .col_expr(rule::Column::Enabled, Expr::value(enabled))
            .col_expr(rule::Column::UpdatedAt, Expr::value(Utc::now()))
            .col_expr(rule::Column::Version, Expr::col(rule::Column::Version).add(1))
            .filter(rule::Column::Id.eq(id))
            .exec(&self.db)
            .await?;
        Ok(())
    }

    pub async fn merchant_memory(&self) -> Result<HashMap<String, Uuid>> {
        Ok(merchant_memory::Entity::find()
            .all(&self.db)
            .await?
            .into_iter()
            .map(|m| (m.merchant, m.category_id))
            .collect())
    }

    /// Remembers (or forgets, with `None`) the category for a merchant.
    pub async fn remember_merchant(&self, merchant: &str, category_id: Option<Uuid>) -> Result<()> {
        let Some(category_id) = category_id else {
            merchant_memory::Entity::delete_by_id(merchant.to_owned()).exec(&self.db).await?;
            return Ok(());
        };
        merchant_memory::Entity::insert(merchant_memory::ActiveModel {
            merchant: Set(merchant.to_owned()),
            category_id: Set(category_id),
            hits: Set(1),
            updated_at: Set(Utc::now()),
        })
        .on_conflict(
            OnConflict::column(merchant_memory::Column::Merchant)
                .update_columns([merchant_memory::Column::CategoryId, merchant_memory::Column::UpdatedAt])
                .value(merchant_memory::Column::Hits, Expr::col(merchant_memory::Column::Hits).add(1))
                .to_owned(),
        )
        .exec_without_returning(&self.db)
        .await?;
        Ok(())
    }

    pub async fn categorisation_rows(&self) -> Result<Vec<CategorisationRow>> {
        txn::Entity::find()
            .order_by_asc(txn::Column::BookingDate)
            .order_by_asc(txn::Column::Id)
            .all(&self.db)
            .await?
            .into_iter()
            .map(|t| {
                Ok(CategorisationRow {
                    id: t.id,
                    account_id: t.account_id,
                    booking_date: t.booking_date,
                    amount_minor: t.amount_minor,
                    currency: t.currency,
                    description_raw: t.description_raw,
                    operation_type: t.operation_type,
                    description_norm: t.description_norm,
                    merchant: t.merchant,
                    category_id: t.category_id,
                    category_source: parse_column(&t.category_source)?,
                    rule_id: t.rule_id,
                    transfer_group_id: t.transfer_group_id,
                })
            })
            .collect()
    }

    /// Writes categorisation results in one DB transaction. Category columns
    /// are never written over a manual category, even if a manual edit landed
    /// from another instance since the rows were read. Returns rows changed.
    pub async fn apply_categorisation(&self, updates: &[CategorisationUpdate]) -> Result<u64> {
        let now = Utc::now();
        let db_tx = self.db.begin().await?;
        let mut changed = 0;
        for u in updates {
            let mut update = txn::Entity::update_many()
                .col_expr(txn::Column::DescriptionNorm, Expr::value(u.description_norm.clone()))
                .col_expr(txn::Column::Merchant, Expr::value(u.merchant.clone()))
                .col_expr(txn::Column::UpdatedAt, Expr::value(now))
                .col_expr(txn::Column::Version, Expr::col(txn::Column::Version).add(1))
                .filter(txn::Column::Id.eq(u.id));
            if let Some(a) = &u.category {
                update = update
                    .col_expr(txn::Column::CategoryId, Expr::value(a.category_id))
                    .col_expr(txn::Column::CategorySource, Expr::value(a.source.as_str()))
                    .col_expr(txn::Column::RuleId, Expr::value(a.rule_id))
                    .col_expr(txn::Column::TransferGroupId, Expr::value(a.transfer_group_id))
                    .filter(txn::Column::CategorySource.ne(MANUAL));
            }
            changed += update.exec(&db_tx).await?.rows_affected;
        }
        db_tx.commit().await?;
        Ok(changed)
    }

    /// Sets a category by hand (`Some`), or hands the transaction back to
    /// automatic categorisation (`None`).
    pub async fn set_manual_category(&self, txn_id: Uuid, category_id: Option<Uuid>) -> Result<()> {
        let source = if category_id.is_some() { CategorySource::Manual } else { CategorySource::None };
        let result = txn::Entity::update_many()
            .col_expr(txn::Column::CategoryId, Expr::value(category_id))
            .col_expr(txn::Column::CategorySource, Expr::value(source.as_str()))
            .col_expr(txn::Column::RuleId, Expr::value(Option::<Uuid>::None))
            .col_expr(txn::Column::TransferGroupId, Expr::value(Option::<Uuid>::None))
            .col_expr(txn::Column::UpdatedAt, Expr::value(Utc::now()))
            .col_expr(txn::Column::Version, Expr::col(txn::Column::Version).add(1))
            .filter(txn::Column::Id.eq(txn_id))
            .exec(&self.db)
            .await?;
        if result.rows_affected == 0 {
            return Err(StoreError::Invalid("transaction not found".into()));
        }
        Ok(())
    }

    /// Resolves a transaction id given in full or as its last characters.
    pub async fn resolve_transaction_id(&self, key: &str) -> Result<Uuid> {
        if let Ok(id) = Uuid::parse_str(key.trim()) {
            return Ok(id);
        }
        let ids: Vec<Uuid> = txn::Entity::find().all(&self.db).await?.into_iter().map(|t| t.id).collect();
        resolve_id(key, &ids, "transaction")
    }
}

/// The short form `pf` shows for ids: the last 8 hex digits (the random part
/// of a UUID v7, so unique in practice).
pub fn short_id(id: Uuid) -> String {
    let simple = id.simple().to_string();
    simple[simple.len() - 8..].to_owned()
}

fn resolve_id(key: &str, ids: &[Uuid], what: &str) -> Result<Uuid> {
    let key = key.trim().to_ascii_lowercase().replace('-', "");
    if key.len() < 6 {
        return Err(StoreError::Invalid(format!("give at least 6 characters of the {what} id")));
    }
    let matches: Vec<Uuid> = ids.iter().copied().filter(|id| id.simple().to_string().ends_with(&key)).collect();
    match matches.as_slice() {
        [one] => Ok(*one),
        [] => Err(StoreError::Invalid(format!("no {what} with id ending in '{key}'"))),
        _ => Err(StoreError::Invalid(format!("'{key}' matches several {what}s; give more characters"))),
    }
}

pub(crate) fn valid_category_name(name: &str) -> Result<&str> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.contains(PATH_SEPARATOR.trim()) || trimmed.chars().count() > 80 {
        return Err(StoreError::Invalid(format!("invalid category name '{name}'")));
    }
    Ok(trimmed)
}

pub(crate) fn fold_key(s: &str) -> String {
    pf_domain::fingerprint::description_key(&strip_accents(s))
}

fn strip_accents(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
            'é' | 'ê' | 'É' | 'Ê' => 'e',
            'í' | 'Í' => 'i',
            'ó' | 'ô' | 'õ' | 'Ó' | 'Ô' | 'Õ' => 'o',
            'ú' | 'Ú' => 'u',
            'ç' | 'Ç' => 'c',
            other => other,
        })
        .collect()
}

fn rule_record(m: rule::Model) -> Result<RuleRecord> {
    Ok(RuleRecord {
        id: m.id,
        priority: m.priority,
        name: m.name,
        enabled: m.enabled,
        builtin: m.builtin,
        field: parse_column(&m.match_field)?,
        op: parse_column(&m.match_op)?,
        pattern: m.pattern,
        direction: parse_column(&m.direction)?,
        amount_min: m.amount_min,
        amount_max: m.amount_max,
        account_id: m.account_id,
        category_id: m.category_id,
    })
}
