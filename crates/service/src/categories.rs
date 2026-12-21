//! Category tree editing. Changes that affect automatic categorisation
//! (kind, archive/restore, delete) re-run it, so transactions follow.

use anyhow::Result;
use pf_storage::{CategoryRecord, CategoryUpdate, NewCategory, Store};
use uuid::Uuid;

use crate::categorise::{CategoriseSummary, categorise_all};

pub async fn create_category(store: &Store, new: NewCategory) -> Result<CategoryRecord> {
    Ok(store.create_category(new).await?)
}

/// Renames, moves or changes the kind of a category. Returns the summary
/// of the re-categorisation when the kind changed (it decides what counts
/// as a transfer).
pub async fn update_category(
    store: &Store,
    update: CategoryUpdate,
) -> Result<(CategoryRecord, Option<CategoriseSummary>)> {
    let before = store.list_categories().await?.into_iter().find(|c| c.id == update.id).map(|c| c.kind);
    let updated = store.update_category(update).await?;
    let summary = if before != Some(updated.kind) { Some(categorise_all(store).await?) } else { None };
    Ok((updated, summary))
}

pub async fn set_archived(store: &Store, id: Uuid, archived: bool) -> Result<CategoriseSummary> {
    store.set_category_archived(id, archived).await?;
    categorise_all(store).await
}

pub async fn delete_category(store: &Store, id: Uuid, reassign_to: Option<Uuid>) -> Result<CategoriseSummary> {
    store.delete_category(id, reassign_to).await?;
    categorise_all(store).await
}
