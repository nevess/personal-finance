use std::path::Path;

use anyhow::{Context, Result, bail};
use chrono::NaiveDate;
use pf_domain::fingerprint::{fingerprints, sha256_hex};
use pf_domain::{ImportSource, RawTransaction};
use pf_importers::{ImportFormat, presets};
use pf_storage::{AccountRecord, ImportBatchRecord, ImportOutcome, NewImport, Store};
use tracing::info;
use uuid::Uuid;

use crate::categorise::{CategoriseSummary, categorise_all};
use crate::dedup::drop_other_source_duplicates;

pub struct ImportRequest<'a> {
    pub account: &'a AccountRecord,
    pub file: &'a Path,
    pub format: &'a ImportFormat,
    /// Leave out transactions booked before this day; `None` = take all.
    pub start_date: Option<NaiveDate>,
    /// Parse only; store nothing.
    pub dry_run: bool,
    /// Import even if this exact file was imported before (dedup still applies).
    pub force: bool,
}

#[derive(Debug)]
pub enum ImportReport {
    DryRun {
        transactions: Vec<RawTransaction>,
        /// How many were left out for being before the start date.
        before_start: usize,
        warnings: Vec<String>,
    },
    AlreadyImported(ImportBatchRecord),
    Imported {
        outcome: ImportOutcome,
        before_start: usize,
        warnings: Vec<String>,
        categorised: Option<CategoriseSummary>,
    },
}

/// `spec` is a bundled preset id (e.g. `novobanco`) or a path to a TOML file.
pub fn load_format(spec: &str) -> Result<ImportFormat> {
    let path = Path::new(spec);
    if path.is_file() {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        return ImportFormat::from_toml(&text).with_context(|| format!("in {}", path.display()));
    }
    match presets::find(spec) {
        Some(preset) => Ok(preset.format()),
        None => {
            let ids: Vec<&str> = presets::all().iter().map(|p| p.id).collect();
            bail!("'{spec}' is neither a format file nor a bundled format ({})", ids.join(", "))
        }
    }
}

pub async fn import_file(store: &Store, instance_id: Uuid, req: ImportRequest<'_>) -> Result<ImportReport> {
    let bytes = std::fs::read(req.file).with_context(|| format!("reading {}", req.file.display()))?;
    let mut parsed = req.format.parse(&bytes).with_context(|| format!("parsing {}", req.file.display()))?;

    let in_file = parsed.transactions.len();
    parsed.transactions.retain(|t| req.start_date.is_none_or(|start| t.booking_date >= start));
    let before_start = in_file - parsed.transactions.len();

    if req.dry_run {
        return Ok(ImportReport::DryRun { transactions: parsed.transactions, before_start, warnings: parsed.warnings });
    }

    let file_hash = sha256_hex(&bytes);
    if !req.force
        && let Some(previous) = store.find_batch_by_hash(req.account.id, &file_hash, req.start_date).await?
    {
        return Ok(ImportReport::AlreadyImported(previous));
    }

    let fps = fingerprints(req.account.id, &parsed.transactions);
    let total = parsed.transactions.len();
    let rows = parsed.transactions.into_iter().zip(fps).collect();
    let rows = drop_other_source_duplicates(store, req.account.id, ImportSource::File, rows).await?.rows;
    let mut outcome = store
        .record_import(NewImport {
            account_id: req.account.id,
            source: ImportSource::File,
            file_name: req.file.file_name().map(|n| n.to_string_lossy().into_owned()),
            file_hash: Some(file_hash),
            instance_id,
            currency: req.account.currency.clone(),
            start_date: req.start_date,
            rows,
        })
        .await?;
    outcome.total = total;
    info!(
        "imported {} into '{}': {} new, {} already present, {before_start} before the start date, {} rows skipped",
        req.file.file_name().unwrap_or_default().to_string_lossy(),
        req.account.name,
        outcome.inserted,
        outcome.duplicates(),
        parsed.warnings.len()
    );
    // New transactions get categorised straight away.
    let categorised = if outcome.inserted > 0 { Some(categorise_all(store).await?) } else { None };
    Ok(ImportReport::Imported { outcome, before_start, warnings: parsed.warnings, categorised })
}
