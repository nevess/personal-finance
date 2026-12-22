//! Runs the categorisation pipeline over stored transactions:
//! manual (untouched) → transfer pairing → rules → merchant memory.

use std::collections::HashMap;

use anyhow::{Context, Result, anyhow, bail};
use pf_categoriser::engine::validate_rule;
use pf_categoriser::transfers::looks_like_transfer;
use pf_categoriser::{
    Decision, Engine, Example, Facts, RuleSpec, Suggester, TransferCandidate, merchant_of, normalise_description,
    pair_transfers,
};
use pf_domain::defaults::transfer_group_id;
use pf_domain::{CategoryKind, CategorySource, Direction, MatchField, MatchOp};
use pf_storage::{CategorisationRow, CategorisationUpdate, CategoryAssignment, NewRule, RuleRecord, Store, short_id};
use uuid::Uuid;

/// Max days between the two legs of a transfer between my accounts.
pub const TRANSFER_MAX_DAYS: i64 = 3;

/// Priority given to rules the user creates: before every built-in rule.
pub const USER_RULE_PRIORITY: i32 = 100;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CategoriseSummary {
    pub total: usize,
    pub manual: usize,
    pub transfers: usize,
    pub by_rule: usize,
    pub by_merchant: usize,
    pub uncategorised: usize,
    /// Rows whose stored state actually changed.
    pub changed: u64,
}

pub fn rule_spec(r: &RuleRecord) -> RuleSpec {
    RuleSpec {
        id: r.id,
        priority: r.priority,
        field: r.field,
        op: r.op,
        pattern: r.pattern.clone(),
        direction: r.direction,
        amount_min: r.amount_min,
        amount_max: r.amount_max,
        account_id: r.account_id,
        category_id: r.category_id,
    }
}

fn new_rule_spec(r: &NewRule) -> RuleSpec {
    RuleSpec {
        id: Uuid::nil(),
        priority: r.priority,
        field: r.field,
        op: r.op,
        pattern: r.pattern.clone(),
        direction: r.direction,
        amount_min: r.amount_min,
        amount_max: r.amount_max,
        account_id: r.account_id,
        category_id: r.category_id,
    }
}

struct Normalised {
    description: String,
    merchant: Option<String>,
}

fn normalise(row: &CategorisationRow) -> Normalised {
    Normalised {
        description: normalise_description(&row.description_raw),
        merchant: merchant_of(&row.description_raw, row.operation_type.as_deref()),
    }
}

fn facts<'a>(row: &'a CategorisationRow, n: &'a Normalised) -> Facts<'a> {
    Facts {
        account_id: row.account_id,
        amount_minor: row.amount_minor,
        description_norm: &n.description,
        merchant: n.merchant.as_deref(),
        operation_type: row.operation_type.as_deref(),
    }
}

/// Re-categorises every transaction that wasn't categorised by hand.
/// Deterministic, so running it twice changes nothing the second time.
pub async fn categorise_all(store: &Store) -> Result<CategoriseSummary> {
    let rows = store.categorisation_rows().await?;
    // Archived categories are no longer assigned automatically: their rules
    // and merchant memories are skipped (manual choices stay).
    let categories = store.list_categories().await?;
    let archived: std::collections::HashSet<Uuid> = categories.iter().filter(|c| c.archived).map(|c| c.id).collect();
    let rules: Vec<RuleSpec> = store
        .list_rules()
        .await?
        .iter()
        .filter(|r| r.enabled && !archived.contains(&r.category_id))
        .map(rule_spec)
        .collect();
    let mut memory = store.merchant_memory().await?;
    memory.retain(|_, category| !archived.contains(category));
    let engine = Engine::new(rules, memory).map_err(|(id, e)| anyhow!("rule {} is invalid: {e}", short_id(id)))?;
    let transfer_category = categories
        .iter()
        .find(|c| c.kind == CategoryKind::Transfer && c.parent_id.is_none() && !c.archived)
        .map(|c| c.id);

    let normalised: Vec<Normalised> = rows.iter().map(normalise).collect();

    let mut transfer_groups: HashMap<Uuid, Uuid> = HashMap::new();
    if transfer_category.is_some() {
        let candidates: Vec<TransferCandidate> = rows
            .iter()
            .zip(&normalised)
            .filter(|(r, _)| r.category_source != CategorySource::Manual)
            .map(|(r, n)| TransferCandidate {
                id: r.id,
                account_id: r.account_id,
                date: r.booking_date,
                amount_minor: r.amount_minor,
                currency: r.currency.clone(),
                looks_like_transfer: looks_like_transfer(&n.description),
            })
            .collect();
        for (debit, credit) in pair_transfers(&candidates, TRANSFER_MAX_DAYS) {
            let group = transfer_group_id(debit, credit);
            transfer_groups.insert(debit, group);
            transfer_groups.insert(credit, group);
        }
    }

    let mut summary = CategoriseSummary::default();
    let mut updates = Vec::new();
    for (row, n) in rows.iter().zip(normalised) {
        summary.total += 1;
        let category = if row.category_source == CategorySource::Manual {
            summary.manual += 1;
            None
        } else if let Some(group) = transfer_groups.get(&row.id) {
            summary.transfers += 1;
            Some(CategoryAssignment {
                category_id: transfer_category,
                source: CategorySource::Transfer,
                rule_id: None,
                transfer_group_id: Some(*group),
            })
        } else {
            Some(match engine.decide(&facts(row, &n)) {
                Decision::Rule { rule_id, category_id } => {
                    summary.by_rule += 1;
                    CategoryAssignment {
                        category_id: Some(category_id),
                        source: CategorySource::Rule,
                        rule_id: Some(rule_id),
                        transfer_group_id: None,
                    }
                }
                Decision::Merchant { category_id } => {
                    summary.by_merchant += 1;
                    CategoryAssignment {
                        category_id: Some(category_id),
                        source: CategorySource::Merchant,
                        rule_id: None,
                        transfer_group_id: None,
                    }
                }
                Decision::Uncategorised => {
                    summary.uncategorised += 1;
                    CategoryAssignment {
                        category_id: None,
                        source: CategorySource::None,
                        rule_id: None,
                        transfer_group_id: None,
                    }
                }
            })
        };

        let text_changed =
            row.description_norm.as_deref() != Some(n.description.as_str()) || row.merchant != n.merchant;
        let category_changed = category.as_ref().is_some_and(|a| {
            a.category_id != row.category_id
                || a.source != row.category_source
                || a.rule_id != row.rule_id
                || a.transfer_group_id != row.transfer_group_id
        });
        if text_changed || category_changed {
            updates.push(CategorisationUpdate {
                id: row.id,
                description_norm: n.description,
                merchant: n.merchant,
                category,
            });
        }
    }
    summary.changed = store.apply_categorisation(&updates).await?;
    Ok(summary)
}

#[derive(Debug)]
pub struct ManualOutcome {
    pub txn_id: Uuid,
    pub merchant: Option<String>,
    pub rule: Option<RuleRecord>,
    pub summary: CategoriseSummary,
}

/// Categorises one transaction by hand, remembers the merchant's category,
/// optionally creates a rule from it, then re-categorises the rest so
/// similar transactions follow. `category = None` hands it back to the
/// automatic categorisation.
pub async fn set_category(
    store: &Store,
    txn_key: &str,
    category: Option<&str>,
    create_rule: bool,
) -> Result<ManualOutcome> {
    let txn_id = store.resolve_transaction_id(txn_key).await?;
    let row =
        store.categorisation_rows().await?.into_iter().find(|r| r.id == txn_id).context("transaction not found")?;
    let n = normalise(&row);

    let category_id = match category {
        Some(key) => Some(store.find_category(key).await?.id),
        None => None,
    };
    if create_rule && category_id.is_none() {
        bail!("a rule needs a category");
    }

    store.set_manual_category(txn_id, category_id).await?;
    if let Some(merchant) = &n.merchant {
        store.remember_merchant(merchant, category_id).await?;
    }

    let rule = match (create_rule, category_id) {
        (true, Some(category_id)) => {
            let (field, op, pattern) = match &n.merchant {
                Some(m) => (MatchField::Merchant, MatchOp::Equals, m.clone()),
                None => (MatchField::Description, MatchOp::Contains, n.description.clone()),
            };
            Some(
                add_rule(
                    store,
                    NewRule {
                        priority: USER_RULE_PRIORITY,
                        name: None,
                        field,
                        op,
                        pattern,
                        direction: if row.amount_minor < 0 { Direction::Debit } else { Direction::Credit },
                        amount_min: None,
                        amount_max: None,
                        account_id: None,
                        category_id,
                        created_from_txn_id: Some(txn_id),
                    },
                )
                .await?,
            )
        }
        _ => None,
    };

    let summary = categorise_all(store).await?;
    Ok(ManualOutcome { txn_id, merchant: n.merchant, rule, summary })
}

/// Categorises several transactions by hand in one go (`None` hands one
/// back to the automatic categorisation), remembering each merchant, then
/// re-categorises the rest once.
pub async fn set_categories(store: &Store, changes: &[(Uuid, Option<Uuid>)]) -> Result<CategoriseSummary> {
    let known: std::collections::HashSet<Uuid> = store.list_categories().await?.into_iter().map(|c| c.id).collect();
    let rows: HashMap<Uuid, CategorisationRow> =
        store.categorisation_rows().await?.into_iter().map(|r| (r.id, r)).collect();
    // Nothing is changed unless all of it can be.
    for (txn_id, category_id) in changes {
        if !rows.contains_key(txn_id) {
            bail!("transaction not found");
        }
        if category_id.is_some_and(|id| !known.contains(&id)) {
            bail!("category not found");
        }
    }
    for (txn_id, category_id) in changes {
        store.set_manual_category(*txn_id, *category_id).await?;
        if let Some(merchant) = normalise(&rows[txn_id]).merchant {
            store.remember_merchant(&merchant, *category_id).await?;
        }
    }
    categorise_all(store).await
}

/// A category offered for a transaction that has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggested {
    pub category_id: Uuid,
    /// The merchant or description of the transaction it resembles.
    pub like: String,
}

/// Suggestions for the uncategorised transactions, from the categorised
/// ones they resemble. Never applied: they are for the person to confirm.
pub async fn suggest_categories(store: &Store) -> Result<HashMap<Uuid, Suggested>> {
    let rows = store.categorisation_rows().await?;
    let archived: std::collections::HashSet<Uuid> =
        store.list_categories().await?.into_iter().filter(|c| c.archived).map(|c| c.id).collect();
    // Transfers are paired by amount and date, not by what they say.
    let learn_from: Vec<(&CategorisationRow, Uuid)> = rows
        .iter()
        .filter(|r| r.category_source != CategorySource::Transfer)
        .filter_map(|r| r.category_id.filter(|id| !archived.contains(id)).map(|id| (r, id)))
        .collect();
    let examples: Vec<Example<'_>> = learn_from
        .iter()
        .map(|(r, category_id)| Example {
            text: &r.description_raw,
            debit: r.amount_minor < 0,
            category_id: *category_id,
        })
        .collect();
    let suggester = Suggester::new(&examples);
    Ok(rows
        .iter()
        .filter(|r| r.category_id.is_none())
        .filter_map(|r| {
            let suggestion = suggester.suggest(&r.description_raw, r.amount_minor < 0)?;
            let example = learn_from[suggestion.example].0;
            let like = merchant_of(&example.description_raw, example.operation_type.as_deref())
                .unwrap_or_else(|| normalise_description(&example.description_raw));
            Some((r.id, Suggested { category_id: suggestion.category_id, like }))
        })
        .collect())
}

/// Validates and stores a rule. Call [`categorise_all`] afterwards to apply it.
pub async fn add_rule(store: &Store, rule: NewRule) -> Result<RuleRecord> {
    validate_rule(&new_rule_spec(&rule))?;
    Ok(store.create_rule(rule).await?)
}

/// Validates and stores the new version of one of the user's rules. Call
/// [`categorise_all`] afterwards to apply it.
pub async fn update_rule(store: &Store, id: Uuid, rule: NewRule) -> Result<RuleRecord> {
    validate_rule(&new_rule_spec(&rule))?;
    Ok(store.update_rule(id, rule).await?)
}

/// A transaction a rule would match.
#[derive(Debug, Clone)]
pub struct RuleMatch {
    pub row: CategorisationRow,
    pub merchant: Option<String>,
    /// Categorised by hand, so the rule won't change it.
    pub manual: bool,
}

/// What a rule would match if it were added (newest first).
pub async fn preview_rule(store: &Store, rule: &NewRule) -> Result<Vec<RuleMatch>> {
    let spec = new_rule_spec(rule);
    validate_rule(&spec)?;
    let mut matches = Vec::new();
    for row in store.categorisation_rows().await? {
        let n = normalise(&row);
        if Engine::rule_matches(&spec, &facts(&row, &n))? {
            matches.push(RuleMatch {
                manual: row.category_source == CategorySource::Manual,
                merchant: n.merchant,
                row,
            });
        }
    }
    matches.reverse();
    Ok(matches)
}
