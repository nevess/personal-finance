//! Automatic bank sync through Enable Banking.
//!
//! Connecting: [`start_connection`] gives the address of the bank's consent
//! page. The bank then sends the browser to the redirect address, and the
//! user gives that full address to [`finish_connection`]. Nothing needs to
//! listen on the redirect address, so any registered one works.
//!
//! Syncing: [`sync`] runs for bank accounts linked to one of ours. Many
//! banks allow only 4 unattended requests a day, so each account is due
//! every [`SYNC_EVERY_HOURS`], and instances sharing a database share that
//! schedule.

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration, Utc};
use pf_domain::ImportSource;
use pf_domain::fingerprint::fingerprints;
pub use pf_openbanking::Client;
use pf_openbanking::{Bank, BankId, DEFAULT_API_URL, SessionAccount, Signer, map_transactions, parse_redirect};
use pf_storage::{AccountRecord, BankAccountRecord, BankConnectionRecord, NewBankAccount, NewImport, Store};
use tracing::{error, info};
use uuid::Uuid;

use crate::categorise::{CategoriseSummary, categorise_all};
use crate::config::{AppConfig, BankSyncConfig, ConfigPaths};
use crate::dedup::drop_other_source_duplicates;

pub const DEFAULT_REDIRECT_URL: &str = "https://localhost/personal-finance";
pub const SYNC_EVERY_HOURS: i64 = 6;
const RETRY_AFTER_HOURS: i64 = 1;
/// Days fetched again on each sync, for transactions the bank books late.
const OVERLAP_DAYS: i64 = 10;
const MAX_CONSENT_DAYS: i64 = 180;

fn client_for(config: &BankSyncConfig) -> Result<Client> {
    let pem = std::fs::read(&config.private_key_file)
        .with_context(|| format!("reading the private key {}", config.private_key_file.display()))?;
    let signer = Signer::new(&config.application_id, &pem)?;
    Ok(Client::new(config.api_url.as_deref().unwrap_or(DEFAULT_API_URL), signer)?)
}

/// The settings and a client for them. Fails if bank sync isn't set up.
pub fn client(config: &AppConfig) -> Result<(&BankSyncConfig, Client)> {
    let settings = config.bank_sync.as_ref().context("bank sync isn't set up yet")?;
    Ok((settings, client_for(settings)?))
}

/// Checks the settings (without contacting the bank) and saves them.
pub fn save_settings(paths: &ConfigPaths, mut settings: BankSyncConfig) -> Result<()> {
    settings.application_id = settings.application_id.trim().to_owned();
    settings.redirect_url = settings.redirect_url.trim().to_owned();
    if settings.application_id.is_empty() {
        bail!("the application id is required");
    }
    if !settings.redirect_url.starts_with("https://") && !settings.redirect_url.starts_with("http://") {
        bail!("the redirect address must start with https:// or http://");
    }
    client_for(&settings)?;
    let mut config = AppConfig::load_or_create(paths)?;
    settings.api_url = config.bank_sync.and_then(|old| old.api_url);
    config.bank_sync = Some(settings);
    config.save(paths)?;
    info!("bank sync settings saved");
    Ok(())
}

/// Banks that can be connected, by name.
pub async fn available_banks(client: &Client, country: &str) -> Result<Vec<Bank>> {
    let mut banks = client.banks(&country.trim().to_uppercase()).await?;
    banks.sort_by_key(|b| b.id.name.to_lowercase());
    Ok(banks)
}

/// Whether the bank still lets us in.
pub fn is_active(connection: &BankConnectionRecord, now: DateTime<Utc>) -> bool {
    connection.session_id.is_some() && connection.valid_until.is_some_and(|until| until > now)
}

/// Connections authorised at least once.
pub async fn connections(store: &Store) -> Result<Vec<BankConnectionRecord>> {
    let mut all = store.list_bank_connections().await?;
    all.retain(|c| c.valid_until.is_some());
    Ok(all)
}

async fn find_connection(store: &Store, id: Uuid) -> Result<BankConnectionRecord> {
    connections(store).await?.into_iter().find(|c| c.id == id).context("bank connection not found")
}

async fn authorise(client: &Client, settings: &BankSyncConfig, bank: &BankId, state: &str) -> Result<String> {
    let known = client.banks(&bank.country).await?;
    let found = known
        .iter()
        .find(|b| b.id.name.to_lowercase() == bank.name.to_lowercase())
        .with_context(|| format!("Enable Banking has no bank named '{}' in {}", bank.name, bank.country))?;
    let longest = Duration::seconds(found.maximum_consent_validity.max(0)).min(Duration::days(MAX_CONSENT_DAYS));
    // A little less, in case our clock is ahead.
    let valid_until = Utc::now() + longest - Duration::minutes(10);
    Ok(client.start_authorisation(&found.id, valid_until, state, &settings.redirect_url).await?)
}

/// Returns the address of the consent page, for the user to open.
pub async fn start_connection(
    store: &Store,
    client: &Client,
    settings: &BankSyncConfig,
    bank: &BankId,
) -> Result<String> {
    let state = Uuid::now_v7().simple().to_string();
    let url = authorise(client, settings, bank, &state).await?;
    store.start_bank_connection(&bank.name, &bank.country, &state).await?;
    info!("connecting {}: waiting for the authorisation", bank.name);
    Ok(url)
}

/// Like [`start_connection`], to renew the consent of an existing connection.
/// Account links are kept.
pub async fn renew_connection(store: &Store, client: &Client, settings: &BankSyncConfig, id: Uuid) -> Result<String> {
    let connection = find_connection(store, id).await?;
    let bank = BankId { name: connection.bank_name, country: connection.bank_country };
    let state = Uuid::now_v7().simple().to_string();
    let url = authorise(client, settings, &bank, &state).await?;
    store.restart_bank_connection(id, &state).await?;
    info!("renewing {}: waiting for the authorisation", bank.name);
    Ok(url)
}

/// `address` is where the browser ended up after the bank's page.
pub async fn finish_connection(store: &Store, client: &Client, address: &str) -> Result<BankConnectionRecord> {
    let redirect = parse_redirect(address).context(
        "that isn't the address the bank sent you to: copy the whole address, including everything after the '?'",
    )?;
    let id = store
        .find_bank_connection_by_state(&redirect.state)
        .await?
        .context("this address is from another or an already finished attempt; start connecting again")?;
    let code = redirect.outcome.map_err(|reason| anyhow::anyhow!("the bank didn't give access: {reason}"))?;
    let session = client.create_session(&code).await?;
    let accounts = session.accounts.into_iter().map(new_bank_account).collect();
    store.complete_bank_connection(id, &session.session_id, session.access.valid_until, accounts).await?;
    let connection = find_connection(store, id).await?;
    info!(
        "connected {}: {} accounts, access until {}",
        connection.bank_name,
        connection.accounts.iter().filter(|a| a.uid.is_some()).count(),
        session.access.valid_until.date_naive()
    );
    Ok(connection)
}

fn new_bank_account(a: SessionAccount) -> NewBankAccount {
    let text = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let is_card = a.is_card();
    let number = if is_card { a.card_number().or(a.iban()) } else { a.iban() };
    NewBankAccount {
        iban_masked: number.and_then(mask_number),
        is_card,
        name: text(a.product).or(text(a.details)).or(text(a.name)).unwrap_or_else(|| a.currency.clone()),
        identification_hash: a.identification_hash,
        uid: a.uid,
        currency: a.currency,
    }
}

/// `…1234`: only this is stored.
fn mask_number(number: &str) -> Option<String> {
    let chars: Vec<char> = number.chars().filter(|c| !c.is_whitespace()).collect();
    (chars.len() > 4).then(|| format!("…{}", chars[chars.len() - 4..].iter().collect::<String>()))
}

/// Ends the consent and forgets the connection; its transactions stay.
/// `false` if the consent couldn't be ended at the bank: it then lasts until
/// it expires.
pub async fn disconnect(store: &Store, client: Option<&Client>, id: Uuid) -> Result<bool> {
    let connection = find_connection(store, id).await?;
    let revoked = match (&connection.session_id, client) {
        _ if !is_active(&connection, Utc::now()) => true,
        (Some(session), Some(client)) => match client.delete_session(session).await {
            Ok(()) => true,
            Err(e) => e.needs_consent(),
        },
        _ => false,
    };
    store.delete_bank_connection(id).await?;
    info!("disconnected {}, authorisation ended at the bank: {revoked}", connection.bank_name);
    Ok(revoked)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Synced {
    pub inserted: usize,
    /// Booked transactions that can't be stored, e.g. in another currency.
    pub skipped: usize,
}

#[derive(Debug)]
pub struct AccountSync {
    pub account_name: String,
    /// The error is already recorded on the bank account.
    pub result: std::result::Result<Synced, String>,
}

#[derive(Debug, Default)]
pub struct SyncReport {
    /// Only the accounts that were due.
    pub accounts: Vec<AccountSync>,
    /// Set when there were new transactions.
    pub categorised: Option<CategoriseSummary>,
}

impl SyncReport {
    pub fn inserted(&self) -> usize {
        self.accounts.iter().filter_map(|a| a.result.as_ref().ok()).map(|s| s.inserted).sum()
    }
}

/// Fetches new transactions for every linked account that is due, or for all
/// of them with `force`. One account failing doesn't stop the others.
pub async fn sync(store: &Store, client: &Client, instance_id: Uuid, force: bool) -> Result<SyncReport> {
    let ours = store.list_accounts().await?;
    let mut report = SyncReport::default();
    for connection in connections(store).await? {
        let Some(session_id) = connection.session_id.clone().filter(|_| is_active(&connection, Utc::now())) else {
            continue;
        };
        for bank_account in &connection.accounts {
            let Some(uid) = &bank_account.uid else { continue };
            let Some(account) = ours.iter().find(|a| Some(a.id) == bank_account.account_id) else { continue };
            let now = Utc::now();
            if !store.claim_bank_sync(bank_account.id, now + Duration::hours(SYNC_EVERY_HOURS), force).await? {
                continue;
            }
            let how = if force { "asked by the user" } else { "scheduled" };
            info!("syncing '{}' from {} ({how})", account.name, connection.bank_name);
            let (result, consent_over) = match sync_account(store, client, instance_id, bank_account, uid, account)
                .await
            {
                Ok(synced) => {
                    info!(
                        "synced '{}': {} new, {} skipped, {} s",
                        account.name,
                        synced.inserted,
                        synced.skipped,
                        (Utc::now() - now).num_seconds()
                    );
                    store.bank_sync_succeeded(bank_account.id, account.id, bank_account.start_date, now).await?;
                    (Ok(synced), false)
                }
                Err(e) => {
                    let api = e.downcast_ref::<pf_openbanking::Error>();
                    let consent_over = api.is_some_and(|e| e.needs_consent());
                    let wait = if api.is_some_and(|e| e.rate_limited()) { SYNC_EVERY_HOURS } else { RETRY_AFTER_HOURS };
                    let message = format!("{e:#}");
                    error!("sync of '{}' failed, next try in {wait} h: {message}", account.name);
                    store.bank_sync_failed(bank_account.id, &message, now + Duration::hours(wait)).await?;
                    if consent_over {
                        store.end_bank_session(connection.id, &session_id).await?;
                    }
                    (Err(message), consent_over)
                }
            };
            report.accounts.push(AccountSync { account_name: account.name.clone(), result });
            if consent_over {
                break; // its other accounts would fail the same way
            }
        }
    }
    if report.inserted() > 0 {
        report.categorised = Some(categorise_all(store).await?);
    }
    Ok(report)
}

async fn sync_account(
    store: &Store,
    client: &Client,
    instance_id: Uuid,
    bank_account: &BankAccountRecord,
    uid: &str,
    account: &AccountRecord,
) -> Result<Synced> {
    // `None` sorts first: the later of the two, or whichever there is.
    let start = bank_account.start_date;
    let from = bank_account.last_synced_at.map(|at| at.date_naive() - Duration::days(OVERLAP_DAYS)).max(start);
    let mut mapped = map_transactions(client.transactions(uid, from).await?, &account.currency);
    // The bank may answer with more than was asked for.
    mapped.transactions.retain(|t| start.is_none_or(|start| t.booking_date >= start));
    let fps = fingerprints(account.id, &mapped.transactions);
    let rows = mapped.transactions.into_iter().zip(fps).collect();
    let deduplicated = drop_other_source_duplicates(store, account.id, ImportSource::Api, rows).await?;
    // Most syncs find nothing: don't leave an empty batch behind each time.
    let inserted = if deduplicated.new == 0 {
        0
    } else {
        store
            .record_import(NewImport {
                account_id: account.id,
                source: ImportSource::Api,
                file_name: None,
                file_hash: None,
                instance_id,
                currency: account.currency.clone(),
                start_date: start,
                rows: deduplicated.rows,
            })
            .await?
            .inserted
    };
    Ok(Synced { inserted, skipped: mapped.skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_cards() {
        let account = |json: serde_json::Value| new_bank_account(serde_json::from_value(json).unwrap());
        let card = account(serde_json::json!({ "identification_hash": "a", "currency": "EUR", "name": "TITULAR",
            "cash_account_type": "CARD",
            "account_id": { "iban": null, "other": { "identification": "403500******7060", "scheme_name": "CPAN" } } }));
        assert_eq!((card.is_card, card.iban_masked.as_deref()), (true, Some("…7060")));
        let current = account(serde_json::json!({ "identification_hash": "b", "currency": "EUR",
            "cash_account_type": "CACC", "account_id": { "iban": "PT50000000000000000001234" },
            "all_account_ids": [{ "identification": "403500******7060", "scheme_name": "CPAN" }] }));
        assert_eq!((current.is_card, current.iban_masked.as_deref()), (false, Some("…1234")));
    }

    #[test]
    fn masks_numbers() {
        assert_eq!(mask_number("PT50 0000 0000 0000 0000 0123 4").as_deref(), Some("…1234"));
        assert_eq!(mask_number("1234"), None);
    }
}
