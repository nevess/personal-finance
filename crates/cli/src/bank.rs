//! `pf bank …`: automatic bank sync.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use chrono::{Local, NaiveDate, Utc};
use pf_openbanking::BankId;
use pf_service::AppContext;
use pf_service::bank;
use pf_service::config::BankSyncConfig;
use pf_storage::{BankConnectionRecord, Store, short_id};
use uuid::Uuid;

use crate::output::{print_summary, print_table};

#[derive(clap::Subcommand)]
pub enum BankCmd {
    /// Set the Enable Banking application to use
    Setup {
        #[arg(long)]
        application_id: String,
        /// The application's private key (.pem). Only its path is saved: keep the file.
        #[arg(long)]
        private_key: PathBuf,
        /// One of the application's registered redirect addresses
        #[arg(long, default_value = bank::DEFAULT_REDIRECT_URL)]
        redirect_url: String,
    },
    /// Banks that can be connected
    Available {
        #[arg(long, default_value = "PT")]
        country: String,
    },
    /// Connect a bank (asks for your authorisation on the bank's page)
    Connect {
        /// Name as shown by `pf bank available`
        bank: String,
        #[arg(long, default_value = "PT")]
        country: String,
    },
    /// Authorise a connected bank again, when its consent ends
    Renew {
        /// Connection id, from `pf bank list`
        connection: String,
    },
    /// Connected banks and their accounts
    List,
    /// Choose the account that receives a bank account's transactions
    Link {
        /// Bank account id, from `pf bank list`
        bank_account: String,
        /// Account name or id, or "none" to stop syncing it
        account: String,
        /// Fetch transactions from this day on (YYYY-MM-DD). Asked for when not given
        #[arg(long, value_name = "DATE", conflicts_with = "all")]
        from: Option<NaiveDate>,
        /// Fetch everything the bank has, without asking for a start date
        #[arg(long)]
        all: bool,
    },
    /// Fetch new transactions
    Sync {
        /// Only accounts not synced in the last hours, e.g. for a scheduled task
        #[arg(long)]
        due: bool,
    },
    /// End a bank's consent and forget it (transactions stay)
    Disconnect {
        /// Connection id, from `pf bank list`
        connection: String,
    },
}

pub async fn run(ctx: &AppContext, cmd: BankCmd) -> Result<()> {
    match cmd {
        BankCmd::Setup { application_id, private_key, redirect_url } => {
            let private_key_file = std::path::absolute(&private_key)?;
            bank::save_settings(
                &ctx.paths,
                BankSyncConfig { application_id, private_key_file, redirect_url, api_url: None },
            )?;
            println!("Saved in {}. Next: pf bank available", ctx.paths.config_file.display());
        }
        BankCmd::Available { country } => {
            let (_, client) = bank::client(&ctx.config)?;
            let banks = bank::available_banks(&client, &country).await?;
            print_table(
                &["Bank", "Consent (days)"],
                &[1],
                banks.into_iter().map(|b| vec![b.id.name, (b.maximum_consent_validity / 86_400).to_string()]).collect(),
            );
        }
        BankCmd::Connect { bank, country } => {
            let (settings, client) = bank::client(&ctx.config)?;
            let store = ctx.open_store().await?;
            let bank = BankId { name: bank, country: country.trim().to_uppercase() };
            let url = bank::start_connection(&store, &client, settings, &bank).await?;
            authorise(&store, &client, &url).await?;
        }
        BankCmd::Renew { connection } => {
            let (settings, client) = bank::client(&ctx.config)?;
            let store = ctx.open_store().await?;
            let id = find_connection(&store, &connection).await?.id;
            let url = bank::renew_connection(&store, &client, settings, id).await?;
            authorise(&store, &client, &url).await?;
        }
        BankCmd::List => list(&ctx.open_store().await?).await?,
        BankCmd::Link { bank_account, account, from, all } => {
            let store = ctx.open_store().await?;
            let accounts = bank::connections(&store).await?.into_iter().flat_map(|c| c.accounts);
            let id = resolve(&bank_account, accounts.map(|a| a.id), "bank account")?;
            if account.eq_ignore_ascii_case("none") {
                store.link_bank_account(id, None, None).await?;
                println!("Unlinked; it won't be synced any more.");
            } else {
                let account = crate::find_account(&store, &account).await?;
                let start_date = crate::start_date(from, all, "everything the bank has")?;
                store.link_bank_account(id, Some(account.id), start_date).await?;
                let since = start_date.map(|d| format!(", from {d} on")).unwrap_or_default();
                println!("Linked to '{}'{since}. Next: pf bank sync", account.name);
            }
        }
        BankCmd::Sync { due } => {
            let (_, client) = bank::client(&ctx.config)?;
            let store = ctx.open_store().await?;
            let report = bank::sync(&store, &client, ctx.config.instance_id, !due).await?;
            if report.accounts.is_empty() {
                println!("Nothing to sync{}.", if due { " yet" } else { ": see pf bank list" });
            }
            let mut failed = 0;
            for a in &report.accounts {
                match &a.result {
                    Ok(s) => {
                        println!("{}: {} new", a.account_name, s.inserted);
                        if s.skipped > 0 {
                            eprintln!(
                                "warning: {} transactions of '{}' were left out (other currency or incomplete)",
                                s.skipped, a.account_name
                            );
                        }
                    }
                    Err(e) => {
                        failed += 1;
                        eprintln!("{}: {e}", a.account_name);
                    }
                }
            }
            if let Some(summary) = &report.categorised {
                print_summary(summary);
            }
            if failed > 0 {
                bail!("{failed} of {} accounts couldn't be synced", report.accounts.len());
            }
        }
        BankCmd::Disconnect { connection } => {
            let store = ctx.open_store().await?;
            let connection = find_connection(&store, &connection).await?;
            let client = bank::client(&ctx.config).ok().map(|(_, client)| client);
            if bank::disconnect(&store, client.as_ref(), connection.id).await? {
                println!("Disconnected {}.", connection.bank_name);
            } else {
                println!(
                    "Forgot {}, but its consent couldn't be ended. End it in your home banking, or let it expire.",
                    connection.bank_name
                );
            }
        }
    }
    Ok(())
}

async fn authorise(store: &Store, client: &bank::Client, url: &str) -> Result<()> {
    println!("1. Open this address and authorise access at your bank:\n\n{url}\n");
    println!("2. The browser then goes to a page that may fail to load: that's expected.");
    println!("   Copy its whole address from the address bar and paste it here:");
    let address = tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map(|_| line)
    })
    .await??;
    let connection = bank::finish_connection(store, client, &address).await?;
    println!("\nConnected {}.\n", connection.bank_name);
    list(store).await
}

async fn list(store: &Store) -> Result<()> {
    let connections = bank::connections(store).await?;
    if connections.is_empty() {
        println!("No banks connected. Connect one with: pf bank connect <BANK>");
        return Ok(());
    }
    let ours = store.list_accounts().await?;
    for c in connections {
        let status = match c.valid_until.filter(|_| bank::is_active(&c, Utc::now())) {
            Some(until) => format!("access until {}", until.with_timezone(&Local).format("%Y-%m-%d")),
            None => format!("access ended: pf bank renew {}", short_id(c.id)),
        };
        println!("{} [{}] {status}", c.bank_name, short_id(c.id));
        print_table(
            &["Id", "Bank account", "Type", "Number", "Linked to", "From", "Last sync", "Problem"],
            &[],
            c.accounts
                .into_iter()
                .map(|a| {
                    vec![
                        short_id(a.id),
                        a.name,
                        if a.is_card { "card" } else { "account" }.into(),
                        a.iban_masked.unwrap_or_default(),
                        ours.iter().find(|o| Some(o.id) == a.account_id).map(|o| o.name.clone()).unwrap_or_default(),
                        a.start_date.map(|d| d.to_string()).unwrap_or_default(),
                        a.last_synced_at
                            .map(|t| t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
                            .unwrap_or_default(),
                        a.last_error.unwrap_or_default(),
                    ]
                })
                .collect(),
        );
        println!();
    }
    Ok(())
}

async fn find_connection(store: &Store, key: &str) -> Result<BankConnectionRecord> {
    let connections = bank::connections(store).await?;
    let id = resolve(key, connections.iter().map(|c| c.id), "bank connection")?;
    connections.into_iter().find(|c| c.id == id).context("bank connection not found")
}

/// Finds an id by its last characters.
fn resolve(key: &str, ids: impl Iterator<Item = Uuid>, what: &str) -> Result<Uuid> {
    let key = key.trim().to_ascii_lowercase().replace('-', "");
    let found: Vec<Uuid> = ids.filter(|id| !key.is_empty() && id.simple().to_string().ends_with(&key)).collect();
    match found[..] {
        [id] => Ok(id),
        [] => bail!("no {what} with id '{key}'. See: pf bank list"),
        _ => bail!("several {what}s end in '{key}': give more characters"),
    }
}
