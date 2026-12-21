//! Bank export parsers. Every importer turns file bytes into
//! [`RawTransaction`](pf_domain::RawTransaction)s; storage and dedup happen
//! elsewhere.
//!
//! A file is first read into a [`table`] of rows and cells (CSV, or the
//! Excel 2003 "XML Spreadsheet" format that Portuguese home banking calls
//! `.xls`). An [`ImportFormat`] then maps the columns to transaction
//! fields. Bundled formats for specific banks are in [`presets`].

mod format;
pub mod presets;
pub mod table;

pub use format::{AmountColumns, ColumnRef, FileType, ImportFormat, TextEncoding};

use pf_domain::RawTransaction;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("invalid import format: {0}")]
    Format(String),
    #[error("{0}")]
    File(String),
    #[error("could not decode the file as {0}")]
    Encoding(&'static str),
    #[error("CSV error: {0}")]
    Csv(#[from] csv::Error),
    #[error("row {row}: {message}")]
    Row { row: u64, message: String },
}

#[derive(Debug, Default)]
pub struct ParseOutput {
    pub transactions: Vec<RawTransaction>,
    /// Rows that were skipped (only with `skip_invalid_rows = true`).
    pub warnings: Vec<String>,
}
