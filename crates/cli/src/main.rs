mod bank;
mod budget;
mod cats;
mod output;

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use chrono::NaiveDate;
use clap::{Parser, Subcommand};
use pf_domain::AccountType;
use pf_domain::money::format_minor;
use pf_service::AppContext;
use pf_service::config::{open_store, redact_url};
use pf_service::import::{ImportReport, ImportRequest, import_file, load_format};
use pf_service::logging;
use pf_storage::{NewAccount, Store};

use crate::output::{print_summary, print_table, print_warnings, truncate};

#[derive(Parser)]
#[command(name = "pf", version, about = "Personal finance: import and review bank transactions")]
struct Cli {
    /// Database to use: sqlite://C:/path/file.db?mode=rwc or postgres://user:pass@host/db.
    /// Overrides the configured database for this command only.
    #[arg(long, global = true, env = "PF_DATABASE_URL", hide_env_values = true)]
    database_url: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show or change configuration
    #[command(subcommand)]
    Config(ConfigCmd),
    /// Database information
    #[command(subcommand)]
    Db(DbCmd),
    /// Manage accounts
    #[command(subcommand)]
    Account(AccountCmd),
    /// Import a bank export (Excel XML or CSV) into an account
    Import(ImportArgs),
    /// Browse and categorise transactions
    #[command(subcommand)]
    Tx(TxCmd),
    /// List the bundled bank import formats
    Formats,
    /// Manage categories
    #[command(subcommand)]
    Category(cats::CategoryCmd),
    /// Manage categorisation rules
    #[command(subcommand)]
    Rule(cats::RuleCmd),
    /// Re-run automatic categorisation on everything not categorised by hand
    Categorise,
    /// Spending by category per month
    Report(cats::ReportArgs),
    /// Monthly budgets per category
    #[command(subcommand)]
    Budget(budget::BudgetCmd),
    /// Automatic bank sync (Enable Banking)
    #[command(subcommand)]
    Bank(bank::BankCmd),
}

#[derive(Subcommand)]
enum ConfigCmd {
    /// Print the active configuration
    Show,
    /// Set the default database. Use "local" for the built-in SQLite file.
    SetDatabase { url: String },
}

#[derive(Subcommand)]
enum DbCmd {
    /// Connection and schema status (applies pending migrations)
    Status,
    /// Delete every transaction and the import history (asks first).
    /// Categories, rules, budgets and accounts are kept.
    Clear,
}

#[derive(Subcommand)]
enum AccountCmd {
    /// Add an account
    Add {
        /// Unique account name, e.g. "Novo Banco - Ordem"
        name: String,
        #[arg(long)]
        institution: String,
        #[arg(long = "type", default_value = "current")]
        account_type: AccountType,
        #[arg(long, default_value = "EUR")]
        currency: String,
        /// Last digits only, e.g. "…1234"
        #[arg(long)]
        iban_masked: Option<String>,
    },
    /// List accounts
    List,
}

#[derive(clap::Args)]
struct ImportArgs {
    /// File exported from home banking
    file: PathBuf,
    /// Account name or id
    #[arg(long, short)]
    account: String,
    /// Bundled format (see `pf formats`) or a path to a format file (TOML)
    #[arg(long, short)]
    format: String,
    /// Leave out transactions before this day (YYYY-MM-DD). Asked for when not given
    #[arg(long, value_name = "DATE", conflicts_with = "all")]
    from: Option<NaiveDate>,
    /// Import every transaction in the file, without asking for a start date
    #[arg(long)]
    all: bool,
    /// Parse and show the rows without storing anything
    #[arg(long)]
    dry_run: bool,
    /// Import even if this exact file was imported before (duplicates are still skipped)
    #[arg(long)]
    force: bool,
}

#[derive(Subcommand)]
enum TxCmd {
    /// List transactions, newest first
    List {
        /// Account name or id
        #[arg(long, short)]
        account: Option<String>,
        /// From date (YYYY-MM-DD), inclusive
        #[arg(long)]
        from: Option<NaiveDate>,
        /// To date (YYYY-MM-DD), inclusive
        #[arg(long)]
        to: Option<NaiveDate>,
        /// Only this category (and its sub-categories)
        #[arg(long, short)]
        category: Option<String>,
        /// Only transactions without a category
        #[arg(long, short)]
        uncategorised: bool,
        #[arg(long, default_value_t = 50)]
        limit: u64,
    },
    /// Set a transaction's category by hand (remembered for its merchant)
    SetCategory {
        /// Transaction id (the last characters shown by `pf tx list` are enough)
        id: String,
        /// Category name or path, or "none" to hand it back to automatic categorisation
        category: String,
        /// Also create a rule so the same merchant is always categorised like this
        #[arg(long)]
        rule: bool,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            logging::log_error(&err);
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<()> {
    let mut ctx = AppContext::load(cli.database_url)?;
    // A log that can't be written is no reason not to work.
    if let Err(e) = logging::init(&ctx.paths.log_dir, "pf", env!("CARGO_PKG_VERSION")) {
        eprintln!("warning: no log: {e:#}");
    }
    match cli.command {
        Command::Config(ConfigCmd::Show) => {
            println!("config file:  {}", ctx.paths.config_file.display());
            println!("instance id:  {}", ctx.config.instance_id);
            println!("logs:         {}", ctx.paths.log_dir.display());
            println!("database:     {}", redact_url(&ctx.database_url));
            if ctx.config.database_url.is_none() {
                println!("              (local default: {})", ctx.paths.default_db_file.display());
            }
        }
        Command::Config(ConfigCmd::SetDatabase { url }) => {
            let new_url = (!url.eq_ignore_ascii_case("local")).then_some(url);
            if let Some(url) = &new_url {
                // Fail before saving if it can't be reached or is too new for us.
                let store = open_store(url).await?;
                println!("Connected to {} at {}.", store.backend_name(), redact_url(url));
            }
            ctx.config.database_url = new_url;
            ctx.config.save(&ctx.paths)?;
            println!("Default database saved in {}.", ctx.paths.config_file.display());
        }
        Command::Db(DbCmd::Status) => {
            let store = ctx.open_store().await?;
            let status = store.schema_status().await?;
            println!("backend:      {}", store.backend_name());
            println!("database:     {}", redact_url(&ctx.database_url));
            println!("migrations:   {} applied, {} pending", status.applied.len(), status.pending.len());
            if let Some(last) = status.applied.last() {
                println!("latest:       {last}");
            }
        }
        Command::Db(DbCmd::Clear) => clear(&ctx).await?,
        Command::Account(cmd) => account(&ctx.open_store().await?, cmd).await?,
        Command::Import(args) => import(&ctx, args).await?,
        Command::Formats => {
            print_table(
                &["Format", "Description"],
                &[],
                pf_importers::presets::all().iter().map(|p| vec![p.id.to_owned(), p.description()]).collect(),
            );
            println!("\nOr pass a path to your own format file (see samples/formats/).");
        }
        Command::Tx(TxCmd::List { account, from, to, category, uncategorised, limit }) => {
            let store = ctx.open_store().await?;
            let account_id = match account {
                Some(key) => Some(find_account(&store, &key).await?.id),
                None => None,
            };
            cats::tx_list(&store, account_id, from, to, category, uncategorised, limit).await?;
        }
        Command::Tx(TxCmd::SetCategory { id, category, rule }) => {
            cats::set_category(&ctx.open_store().await?, &id, &category, rule).await?
        }
        Command::Category(cmd) => cats::category(&ctx.open_store().await?, cmd).await?,
        Command::Rule(cmd) => cats::rule(&ctx.open_store().await?, cmd).await?,
        Command::Categorise => print_summary(&pf_service::categorise::categorise_all(&ctx.open_store().await?).await?),
        Command::Report(args) => cats::report(&ctx.open_store().await?, args).await?,
        Command::Bank(cmd) => bank::run(&ctx, cmd).await?,
        Command::Budget(cmd) => budget::run(&ctx.open_store().await?, cmd).await?,
    }
    Ok(())
}

async fn clear(ctx: &AppContext) -> Result<()> {
    const WORD: &str = "clear";
    let store = ctx.open_store().await?;
    let data = store.imported_data().await?;
    if data.transactions == 0 && data.imports == 0 {
        println!("There is no imported data to clear.");
        return Ok(());
    }
    println!("Database: {}\n", redact_url(&ctx.database_url));
    println!("This permanently deletes, for everyone who uses this database:");
    println!("  - {} transactions, from files and bank sync, with their notes", data.transactions);
    println!("  - the category chosen by hand on {} of them", data.manual);
    println!("  - the history of {} imports", data.imports);
    println!("Kept: accounts, categories, rules, remembered merchants, budgets and bank connections.");
    if data.linked_accounts > 0 {
        println!(
            "{} accounts are linked to a bank: the next sync downloads what the bank still has, often only 90 days.",
            data.linked_accounts
        );
    }
    println!("\nIt can't be undone: back up the database first. Type '{WORD}' to go ahead:");
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    if answer.trim() != WORD {
        bail!("nothing was deleted");
    }
    println!("Deleted {} transactions.", store.clear_imported_data().await?);
    Ok(())
}

async fn account(store: &Store, cmd: AccountCmd) -> Result<()> {
    match cmd {
        AccountCmd::Add { name, institution, account_type, currency, iban_masked } => {
            let a = store.create_account(NewAccount { name, institution, account_type, currency, iban_masked }).await?;
            println!(
                "Created account '{}' ({}, {}, {}) id {}",
                a.name, a.institution, a.account_type, a.currency, a.id
            );
        }
        AccountCmd::List => {
            let accounts = store.list_accounts().await?;
            if accounts.is_empty() {
                println!("No accounts yet. Add one with: pf account add <NAME> --institution <BANK>");
                return Ok(());
            }
            print_table(
                &["Name", "Institution", "Type", "Currency", "IBAN", "Id"],
                &[],
                accounts
                    .into_iter()
                    .map(|a| {
                        vec![
                            a.name,
                            a.institution,
                            a.account_type.to_string(),
                            a.currency,
                            a.iban_masked.unwrap_or_default(),
                            a.id.to_string(),
                        ]
                    })
                    .collect(),
            );
        }
    }
    Ok(())
}

async fn import(ctx: &AppContext, args: ImportArgs) -> Result<()> {
    let format = load_format(&args.format)?;
    let store = ctx.open_store().await?;
    let account = find_account(&store, &args.account).await?;
    let start_date = start_date(args.from, args.all, "everything in the file")?;

    let report = import_file(
        &store,
        ctx.config.instance_id,
        ImportRequest {
            account: &account,
            file: &args.file,
            format: &format,
            start_date,
            dry_run: args.dry_run,
            force: args.force,
        },
    )
    .await?;

    match report {
        ImportReport::DryRun { transactions, before_start, warnings } => {
            print_warnings(&warnings);
            print_table(
                &["Date", "Value date", "Type", "Amount", "Balance", "Description"],
                &[3, 4],
                transactions
                    .iter()
                    .map(|t| {
                        vec![
                            t.booking_date.to_string(),
                            t.value_date.map(|d| d.to_string()).unwrap_or_default(),
                            t.operation_type.clone().unwrap_or_default(),
                            format_minor(t.amount_minor),
                            t.balance_after_minor.map(format_minor).unwrap_or_default(),
                            truncate(&t.description, 60),
                        ]
                    })
                    .collect(),
            );
            println!("\nDry run: {} transactions parsed, nothing stored.", transactions.len());
            print_before_start(before_start);
        }
        ImportReport::AlreadyImported(batch) => {
            bail!(
                "this file was already imported into '{}' on {} ({} new transactions then). Use --force to import it again; duplicates are skipped either way.",
                account.name,
                batch.imported_at.format("%Y-%m-%d %H:%M UTC"),
                batch.inserted_count
            );
        }
        ImportReport::Imported { outcome, before_start, warnings, categorised } => {
            print_warnings(&warnings);
            println!(
                "Imported {} new transactions into '{}' ({} already present).",
                outcome.inserted,
                account.name,
                outcome.duplicates()
            );
            print_before_start(before_start);
            if let Some(summary) = categorised {
                print_summary(&summary);
            }
        }
    }
    Ok(())
}

fn print_before_start(count: usize) {
    if count > 0 {
        println!("{count} transactions before the start date were left out.");
    }
}

/// The day to bring transactions from: as given, or else asked for. `None` is
/// everything. Scripts have no one to ask, and get everything.
pub(crate) fn start_date(from: Option<NaiveDate>, all: bool, everything: &str) -> Result<Option<NaiveDate>> {
    if from.is_some() || all || !std::io::stdin().is_terminal() {
        return Ok(from);
    }
    loop {
        eprint!("Bring transactions from which day on? (YYYY-MM-DD, or Enter for {everything}): ");
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 || line.trim().is_empty() {
            return Ok(None);
        }
        match line.trim().parse() {
            Ok(date) => return Ok(Some(date)),
            Err(_) => eprintln!("That isn't a date like 2026-01-31."),
        }
    }
}

pub(crate) async fn find_account(store: &Store, key: &str) -> Result<pf_storage::AccountRecord> {
    store.find_account(key).await?.with_context(|| format!("no account named '{key}'. See: pf account list"))
}
