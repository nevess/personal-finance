//! Categorisation commands: categories, rules, review, report.

use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use chrono::{Datelike, Local, Months, NaiveDate};
use pf_domain::money::{AmountFormat, format_minor, parse_amount};
use pf_domain::{CategoryKind, Direction, MatchField, MatchOp};
use pf_service::categorise::{USER_RULE_PRIORITY, add_rule, categorise_all, preview_rule};
use pf_service::report::spending_report;
use pf_storage::{NewCategory, NewRule, Store, TxFilter, short_id};
use uuid::Uuid;

use crate::find_account;
use crate::output::{print_summary, print_table, truncate};

#[derive(clap::Subcommand)]
pub enum CategoryCmd {
    /// Show the category tree
    List,
    /// Add a category
    Add {
        name: String,
        /// Parent category (name or path)
        #[arg(long, short)]
        parent: Option<String>,
        /// expense, income, transfer or ignore (default: the parent's)
        #[arg(long)]
        kind: Option<CategoryKind>,
    },
}

#[derive(clap::Subcommand)]
pub enum RuleCmd {
    /// List rules in the order they are applied
    List {
        /// Also list the built-in rules
        #[arg(long)]
        all: bool,
    },
    /// Add a rule, then re-categorise
    Add(RuleAddArgs),
    /// Delete a rule (built-in rules are disabled instead), then re-categorise
    Delete {
        /// Rule id (the last characters shown by `pf rule list`)
        id: String,
    },
}

#[derive(clap::Args)]
pub struct RuleAddArgs {
    /// Text to look for (case- and accent-insensitive)
    pattern: String,
    /// Category to assign (name or path)
    #[arg(long, short)]
    category: String,
    /// description, merchant or type (the bank's operation code)
    #[arg(long, default_value = "description")]
    field: MatchField,
    /// contains, word, equals, starts-with or regex
    #[arg(long, default_value = "contains")]
    op: MatchOp,
    /// Only money out
    #[arg(long, conflicts_with = "credit")]
    debit: bool,
    /// Only money in
    #[arg(long)]
    credit: bool,
    /// Minimum amount, e.g. 10 or 10,50
    #[arg(long)]
    min: Option<String>,
    /// Maximum amount
    #[arg(long)]
    max: Option<String>,
    /// Only this account
    #[arg(long, short)]
    account: Option<String>,
    /// Lower runs first; built-in rules use 900-1000
    #[arg(long, default_value_t = USER_RULE_PRIORITY)]
    priority: i32,
    /// Show what it would match without saving it
    #[arg(long)]
    dry_run: bool,
}

#[derive(clap::Args)]
pub struct ReportArgs {
    /// First month, YYYY-MM (default: so the report ends this month)
    #[arg(long)]
    from: Option<String>,
    /// Number of months
    #[arg(long, short, default_value_t = 3)]
    months: u32,
}

pub async fn category(store: &Store, cmd: CategoryCmd) -> Result<()> {
    match cmd {
        CategoryCmd::List => {
            let categories = store.list_categories().await?;
            print_table(
                &["Category", "Kind", "IRS"],
                &[],
                categories
                    .into_iter()
                    .map(|c| {
                        let kind = if c.parent_id.is_none() { c.kind.to_string() } else { String::new() };
                        vec![format!("{}{}", "  ".repeat(c.depth), c.name), kind, c.irs_category.unwrap_or_default()]
                    })
                    .collect(),
            );
        }
        CategoryCmd::Add { name, parent, kind } => {
            let parent_id = match parent {
                Some(p) => Some(store.find_category(&p).await?.id),
                None => None,
            };
            let c = store.create_category(NewCategory { name, parent_id, kind }).await?;
            println!("Created category '{}' ({}).", c.path, c.kind);
        }
    }
    Ok(())
}

pub async fn rule(store: &Store, cmd: RuleCmd) -> Result<()> {
    match cmd {
        RuleCmd::List { all } => {
            let paths = category_paths(store).await?;
            let rules: Vec<_> = store.list_rules().await?.into_iter().filter(|r| all || !r.builtin).collect();
            if rules.is_empty() {
                println!("No rules of your own yet (add --all to see the built-in ones).");
                return Ok(());
            }
            print_table(
                &["Id", "Prio", "Field", "Op", "Pattern", "Dir", "Amount", "Category", ""],
                &[1],
                rules
                    .into_iter()
                    .map(|r| {
                        let amount = match (r.amount_min, r.amount_max) {
                            (None, None) => String::new(),
                            (min, max) => format!(
                                "{}..{}",
                                min.map(format_minor).unwrap_or_default(),
                                max.map(format_minor).unwrap_or_default()
                            ),
                        };
                        vec![
                            short_id(r.id),
                            r.priority.to_string(),
                            r.field.to_string(),
                            r.op.to_string(),
                            r.pattern,
                            r.direction.to_string(),
                            amount,
                            paths.get(&r.category_id).cloned().unwrap_or_default(),
                            [(r.builtin, "built-in"), (!r.enabled, "disabled")]
                                .iter()
                                .filter(|(on, _)| *on)
                                .map(|(_, label)| *label)
                                .collect::<Vec<_>>()
                                .join(", "),
                        ]
                    })
                    .collect(),
            );
        }
        RuleCmd::Add(args) => {
            let category = store.find_category(&args.category).await?;
            let account_id = match &args.account {
                Some(a) => Some(find_account(store, a).await?.id),
                None => None,
            };
            let amount = |s: &Option<String>| -> Result<Option<i64>> {
                s.as_deref().map(|v| parse_amount(v, AmountFormat::PT).map(i64::abs)).transpose().map_err(Into::into)
            };
            let rule = NewRule {
                priority: args.priority,
                name: None,
                field: args.field,
                op: args.op,
                pattern: args.pattern,
                direction: if args.debit {
                    Direction::Debit
                } else if args.credit {
                    Direction::Credit
                } else {
                    Direction::Any
                },
                amount_min: amount(&args.min)?,
                amount_max: amount(&args.max)?,
                account_id,
                category_id: category.id,
                created_from_txn_id: None,
            };

            let matches = preview_rule(store, &rule).await?;
            let manual = matches.iter().filter(|m| m.manual).count();
            println!(
                "Matches {} transactions{}.",
                matches.len(),
                if manual > 0 { format!(" ({manual} set by hand stay as they are)") } else { String::new() }
            );
            print_table(
                &["Date", "Amount", "Description"],
                &[1],
                matches
                    .iter()
                    .take(10)
                    .map(|m| {
                        vec![
                            m.row.booking_date.to_string(),
                            format_minor(m.row.amount_minor),
                            truncate(&m.row.description_raw, 70),
                        ]
                    })
                    .collect(),
            );
            if matches.len() > 10 {
                println!("… and {} more", matches.len() - 10);
            }
            if args.dry_run {
                println!("\nDry run: rule not saved.");
                return Ok(());
            }
            let saved = add_rule(store, rule).await?;
            println!("\nSaved rule {} → {}.", short_id(saved.id), category.path);
            print_summary(&categorise_all(store).await?);
        }
        RuleCmd::Delete { id } => {
            let rule = store.find_rule(&id).await?;
            if rule.builtin {
                store.set_rule_enabled(rule.id, false).await?;
                println!(
                    "Disabled built-in rule {} ({} {} '{}').",
                    short_id(rule.id),
                    rule.field,
                    rule.op,
                    rule.pattern
                );
            } else {
                store.delete_rule(rule.id).await?;
                println!("Deleted rule {} ({} {} '{}').", short_id(rule.id), rule.field, rule.op, rule.pattern);
            }
            print_summary(&categorise_all(store).await?);
        }
    }
    Ok(())
}

async fn category_paths(store: &Store) -> Result<HashMap<Uuid, String>> {
    Ok(store.list_categories().await?.into_iter().map(|c| (c.id, c.path)).collect())
}

#[allow(clippy::too_many_arguments)]
pub async fn tx_list(
    store: &Store,
    account_id: Option<Uuid>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    category: Option<String>,
    uncategorised: bool,
    limit: u64,
) -> Result<()> {
    let category_ids = match category {
        Some(key) => {
            let root = store.find_category(&key).await?;
            let prefix = format!("{}{}", root.path, pf_domain::defaults::PATH_SEPARATOR);
            let all = store.list_categories().await?;
            Some(all.into_iter().filter(|c| c.id == root.id || c.path.starts_with(&prefix)).map(|c| c.id).collect())
        }
        None => None,
    };
    let rows = store
        .list_transactions(&TxFilter {
            account_id,
            from,
            to,
            category_ids,
            uncategorised,
            rule_id: None,
            limit: Some(limit),
        })
        .await?;
    if rows.is_empty() {
        println!("No transactions.");
        return Ok(());
    }
    print_table(
        &["Id", "Date", "Account", "Amount", "Description", "Category", "Via"],
        &[3],
        rows.into_iter()
            .map(|t| {
                vec![
                    short_id(t.id),
                    t.booking_date.to_string(),
                    truncate(&t.account_name, 18),
                    format!("{} {}", format_minor(t.amount_minor), t.currency),
                    truncate(&t.description, 48),
                    t.category.unwrap_or_else(|| "—".into()),
                    t.category_source.to_string(),
                ]
            })
            .collect(),
    );
    Ok(())
}

pub async fn set_category(store: &Store, id: &str, category: &str, rule: bool) -> Result<()> {
    let category = (!category.eq_ignore_ascii_case("none")).then_some(category);
    let outcome = pf_service::categorise::set_category(store, id, category, rule).await?;
    match category {
        Some(c) => println!("Transaction {} set to '{}' by hand.", short_id(outcome.txn_id), c),
        None => println!("Transaction {} handed back to automatic categorisation.", short_id(outcome.txn_id)),
    }
    if let Some(m) = &outcome.merchant {
        println!("Merchant '{m}' remembered for next time.");
    }
    if let Some(r) = &outcome.rule {
        println!("Created rule {}: {} {} '{}'.", short_id(r.id), r.field, r.op, r.pattern);
    }
    print_summary(&outcome.summary);
    Ok(())
}

pub async fn report(store: &Store, args: ReportArgs) -> Result<()> {
    let from = match &args.from {
        Some(m) => NaiveDate::parse_from_str(&format!("{m}-01"), "%Y-%m-%d")
            .with_context(|| format!("'{m}' is not YYYY-MM"))?,
        None => {
            let today = Local::now().date_naive().with_day(1).context("invalid date")?;
            today.checked_sub_months(Months::new(args.months.saturating_sub(1))).context("date out of range")?
        }
    };
    if args.months == 0 || args.months > 36 {
        bail!("--months must be between 1 and 36");
    }
    let r = spending_report(store, from, args.months).await?;

    let money = |v: i64| if v == 0 { "·".to_owned() } else { format_minor(v) };
    let mut headers: Vec<String> = vec!["Category".into()];
    headers.extend(r.months.iter().map(|m| m.format("%Y-%m").to_string()));
    headers.push("Total".into());
    let right: Vec<usize> = (1..headers.len()).collect();

    let line = |label: &str, values: &[i64]| {
        let mut row = vec![label.to_owned()];
        row.extend(values.iter().map(|v| money(*v)));
        row.push(money(values.iter().sum()));
        row
    };
    let mut rows: Vec<Vec<String>> = r.rows.iter().map(|row| line(&row.category, &row.per_month)).collect();
    if r.uncategorised.iter().any(|v| *v != 0) {
        rows.push(line(&format!("Uncategorised ({})", r.uncategorised_count), &r.uncategorised));
    }
    rows.push(vec![String::new(); headers.len()]);
    rows.push(line("Total spending", &r.total_spending));
    rows.push(line("Income", &r.income));

    let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
    print_table(&header_refs, &right, rows);
    println!("\nAmounts in EUR. Transfers between your accounts are left out.");
    Ok(())
}
