use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pf_storage::Store;
use serde::{Deserialize, Serialize};
use tracing::info;
use uuid::Uuid;

/// Per-installation settings, stored as TOML in the user's config folder
/// (or in `PF_HOME` when that variable is set).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// Identifies this app installation in shared-database audit columns.
    pub instance_id: Uuid,
    /// `None` = the local SQLite file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_url: Option<String>,
    /// Automatic bank sync; `None` until it is set up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bank_sync: Option<BankSyncConfig>,
}

/// The Enable Banking application this installation uses. The private key
/// itself stays in its own file and is never copied into the config or the
/// database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankSyncConfig {
    pub application_id: String,
    pub private_key_file: PathBuf,
    /// Must be one of the application's registered redirect addresses.
    pub redirect_url: String,
    /// Only to point at another server, e.g. in tests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ConfigPaths {
    pub config_file: PathBuf,
    pub default_db_file: PathBuf,
    pub log_dir: PathBuf,
}

impl ConfigPaths {
    pub fn resolve() -> Result<Self> {
        if let Some(home) = std::env::var_os("PF_HOME") {
            let home = PathBuf::from(home);
            return Ok(Self {
                config_file: home.join("config.toml"),
                default_db_file: home.join("personal-finance.db"),
                log_dir: home.join("logs"),
            });
        }
        let dirs = directories::ProjectDirs::from("", "", "personal-finance")
            .context("could not determine the user's config directory")?;
        // Windows: next to `data`, in %LOCALAPPDATA%\personal-finance.
        let data = dirs.data_local_dir();
        let log_dir = if cfg!(windows) { data.with_file_name("logs") } else { data.join("logs") };
        Ok(Self {
            log_dir,
            config_file: dirs.config_dir().join("config.toml"),
            default_db_file: dirs.data_local_dir().join("personal-finance.db"),
        })
    }
}

impl AppConfig {
    pub fn load_or_create(paths: &ConfigPaths) -> Result<Self> {
        if paths.config_file.exists() {
            let text = std::fs::read_to_string(&paths.config_file)
                .with_context(|| format!("reading {}", paths.config_file.display()))?;
            return toml::from_str(&text).with_context(|| format!("parsing {}", paths.config_file.display()));
        }
        let config = Self { instance_id: Uuid::now_v7(), database_url: None, bank_sync: None };
        config.save(paths)?;
        Ok(config)
    }

    pub fn save(&self, paths: &ConfigPaths) -> Result<()> {
        if let Some(dir) = paths.config_file.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        std::fs::write(&paths.config_file, toml::to_string_pretty(self)?)
            .with_context(|| format!("writing {}", paths.config_file.display()))
    }
}

/// Configuration plus the database URL actually in use.
pub struct AppContext {
    pub paths: ConfigPaths,
    pub config: AppConfig,
    pub database_url: String,
}

impl AppContext {
    /// `url_override` (CLI flag / `PF_DATABASE_URL`) wins over the config file,
    /// which wins over the default local SQLite file.
    pub fn load(url_override: Option<String>) -> Result<Self> {
        let paths = ConfigPaths::resolve()?;
        let config = AppConfig::load_or_create(&paths)?;
        let database_url =
            url_override.or_else(|| config.database_url.clone()).unwrap_or_else(|| sqlite_url(&paths.default_db_file));
        Ok(Self { paths, config, database_url })
    }

    /// Connects and brings the schema up to date.
    pub async fn open_store(&self) -> Result<Store> {
        open_store(&self.database_url).await
    }
}

pub async fn open_store(url: &str) -> Result<Store> {
    if let Some(path) = sqlite_file(url)
        && let Some(dir) = Path::new(&path).parent().filter(|d| !d.as_os_str().is_empty())
    {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let store = Store::connect(url).await.with_context(|| format!("connecting to {}", redact_url(url)))?;
    let pending = store.schema_status().await?.pending;
    store.migrate().await?;
    if !pending.is_empty() {
        // Without the date in front, which the log would mask as a long number.
        let names: Vec<&str> = pending.iter().map(|m| m.split_once('_').map_or(m.as_str(), |(_, name)| name)).collect();
        info!("database upgraded: {}", names.join(", "));
    }
    // Default categories and built-in rules (a new database gets them all,
    // an existing one any new built-ins); re-categorise if anything changed.
    if store.sync_defaults().await? > 0 {
        crate::categorise::categorise_all(&store).await?;
    }
    Ok(store)
}

pub fn sqlite_url(path: &Path) -> String {
    format!("sqlite://{}?mode=rwc", path.to_string_lossy().replace('\\', "/"))
}

/// The file path of a `sqlite:` URL, unless it is an in-memory database.
fn sqlite_file(url: &str) -> Option<String> {
    let rest = url.strip_prefix("sqlite://").or_else(|| url.strip_prefix("sqlite:"))?;
    let path = rest.split('?').next().unwrap_or_default();
    (!path.is_empty() && path != ":memory:").then(|| path.to_owned())
}

/// Hides the password in `postgres://user:secret@host/db`.
pub fn redact_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else { return url.to_owned() };
    let rest = &url[scheme_end + 3..];
    let Some(at) = rest.rfind('@') else { return url.to_owned() };
    let credentials = &rest[..at];
    match credentials.find(':') {
        Some(colon) => format!("{}://{}:****@{}", &url[..scheme_end], &credentials[..colon], &rest[at + 1..]),
        None => url.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_passwords() {
        assert_eq!(redact_url("postgres://pf:s3cr@t@db.lan:5432/pf"), "postgres://pf:****@db.lan:5432/pf");
        assert_eq!(redact_url("postgres://pf@db.lan/pf"), "postgres://pf@db.lan/pf");
        assert_eq!(redact_url("sqlite://C:/x.db?mode=rwc"), "sqlite://C:/x.db?mode=rwc");
    }

    #[test]
    fn extracts_sqlite_paths() {
        assert_eq!(sqlite_file("sqlite://C:/data/pf.db?mode=rwc").as_deref(), Some("C:/data/pf.db"));
        assert_eq!(sqlite_file("sqlite::memory:"), None);
        assert_eq!(sqlite_file("postgres://x"), None);
        assert_eq!(sqlite_url(Path::new(r"C:\data\pf.db")), "sqlite://C:/data/pf.db?mode=rwc");
    }
}
