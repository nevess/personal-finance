//! The log file: what the app and the CLI did, to diagnose problems.
//!
//! It is meant to be safe to share. Only our own crates write to it (other
//! libraries could log addresses or SQL), our messages never include
//! descriptions or amounts, and as a second barrier every line goes through
//! [`scrub`], which masks IBANs, card numbers and other long numbers.

use std::io::{self, Write};
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use pf_importers::ImportError;
use regex::Regex;
use tracing::{Subscriber, error, info};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::time::ChronoLocal;
use tracing_subscriber::layer::SubscriberExt;

/// One file per day; older ones are deleted.
const KEEP_DAYS: usize = 14;

const OUR_CRATES: [&str; 5] = ["pf_service", "pf_storage", "pf_openbanking", "pf_desktop", "pf"];

/// Starts logging to `dir`, including panics. Call once, at startup.
/// `program` says who is writing: the app and the CLI share the file.
pub fn init(dir: &Path, program: &str, version: &str) -> Result<()> {
    tracing::subscriber::set_global_default(subscriber(dir)?).context("starting the log")?;
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        // Not the message: it can quote the data being handled.
        let place = panic.location().map(ToString::to_string).unwrap_or_default();
        error!("crash at {place}");
        previous(panic);
    }));
    info!("{program} {version} started");
    Ok(())
}

/// The log as a `tracing` subscriber.
pub fn subscriber(dir: &Path) -> Result<impl Subscriber + Send + Sync + use<>> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("personal-finance")
        .filename_suffix("log")
        .max_log_files(KEEP_DAYS)
        .build(dir)
        .context("creating the log file")?;
    let format = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_timer(ChronoLocal::new("%Y-%m-%d %H:%M:%S%.3f".into()))
        .with_writer(ScrubbedFile(file));
    let ours = Targets::new().with_targets(OUR_CRATES.map(|c| (c, LevelFilter::INFO)));
    Ok(tracing_subscriber::registry().with(ours).with(format))
}

/// Logs an error shown to the user.
pub fn log_error(e: &anyhow::Error) {
    match e.downcast_ref::<ImportError>() {
        // These quote what is in the bank's file.
        Some(ImportError::Row { row, .. }) => error!("import failed: row {row} can't be read"),
        Some(ImportError::Encoding(encoding)) => error!("import failed: the file isn't {encoding}"),
        Some(_) => error!("import failed: the file doesn't have the expected format"),
        None => error!("{e:#}"),
    }
}

/// Masks IBANs, card numbers and any run of 8 or more digits.
fn scrub(text: &str) -> String {
    static SECRETS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\b[A-Z]{2}\d{2}(?: ?[0-9A-Z]{4}){3,}(?: ?[0-9A-Z]{1,3}\b)?|\d{4,}\*+\d+|\d{4}(?:[ -]\d{4}){2,}|\d{8,}",
        )
        .expect("valid pattern")
    });
    SECRETS.replace_all(text, "[hidden]").into_owned()
}

struct ScrubbedFile(RollingFileAppender);

struct ScrubbedWriter<W>(W);

impl<'a> MakeWriter<'a> for ScrubbedFile {
    type Writer = ScrubbedWriter<<RollingFileAppender as MakeWriter<'a>>::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        ScrubbedWriter(self.0.make_writer())
    }
}

/// The formatter writes each line with one call, so nothing is split.
impl<W: Write> Write for ScrubbedWriter<W> {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        self.0.write_all(scrub(&String::from_utf8_lossy(line)).as_bytes())?;
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_account_and_card_numbers() {
        for secret in [
            "PT50000000000000000001234",
            "PT50 0000 0000 0000 0000 0123 4",
            "403500******7060",
            "4035 0000 0000 7060",
            "00012345678",
        ] {
            assert_eq!(scrub(&format!("file {secret}.xls")), "file [hidden].xls");
        }
        let normal = "2026-12-21 22:27:07.830  INFO pf_service::bank: 352 new, 10 pages (ASPSP_ERROR)";
        assert_eq!(scrub(normal), normal);
    }
}
