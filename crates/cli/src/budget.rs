//! `pf budget …`: monthly budgets per category.

use anyhow::{Context, Result};
use chrono::{Datelike, Local, NaiveDate};
use pf_domain::money::{AmountFormat, format_minor, parse_amount};
use pf_service::budgets::{self, BudgetStatus};
use pf_storage::Store;

use crate::output::print_table;

#[derive(clap::Subcommand)]
pub enum BudgetCmd {
    /// Budgets and spending for a month
    List {
        /// YYYY-MM (default: this month)
        #[arg(long, short)]
        month: Option<String>,
    },
    /// Set a category's monthly budget, from a month on
    Set {
        /// Category name or path
        category: String,
        /// Monthly amount, e.g. 300 or 250,50
        amount: String,
        /// First month it applies to, YYYY-MM (default: this month)
        #[arg(long)]
        from: Option<String>,
    },
    /// Stop budgeting a category, from a month on (earlier months keep theirs)
    Remove {
        category: String,
        /// YYYY-MM (default: this month)
        #[arg(long)]
        from: Option<String>,
    },
}

fn month(arg: Option<&str>) -> Result<NaiveDate> {
    match arg {
        Some(m) => {
            NaiveDate::parse_from_str(&format!("{m}-01"), "%Y-%m-%d").with_context(|| format!("'{m}' is not YYYY-MM"))
        }
        None => Local::now().date_naive().with_day(1).context("invalid date"),
    }
}

pub async fn run(store: &Store, cmd: BudgetCmd) -> Result<()> {
    match cmd {
        BudgetCmd::List { month: m } => {
            let today = Local::now().date_naive();
            let r = budgets::budget_report(store, month(m.as_deref())?, today).await?;
            let label = r.month.format("%Y-%m");
            if r.lines.is_empty() {
                println!("No budgets in {label}. Add one with: pf budget set <CATEGORY> <AMOUNT>");
            } else {
                print_table(
                    &["Category", "Budget", "Spent", "Left", "Used", "Status", "Usual"],
                    &[1, 2, 3, 4, 6],
                    r.lines
                        .iter()
                        .map(|l| {
                            vec![
                                format!("{}{}", "  ".repeat(l.depth), l.path.rsplit(" > ").next().unwrap_or(&l.path)),
                                format_minor(l.budget_minor),
                                format_minor(l.spent_minor),
                                format_minor(l.budget_minor - l.spent_minor),
                                format!("{:.0}%", l.spent_minor as f64 / l.budget_minor as f64 * 100.0),
                                match l.status {
                                    BudgetStatus::Ok => "ok",
                                    BudgetStatus::Warning => "! near limit / ahead of pace",
                                    BudgetStatus::Over => "!! over",
                                }
                                .to_owned(),
                                format_minor(l.average_minor),
                            ]
                        })
                        .collect(),
                );
                println!(
                    "\n{label}: {} of {} budgeted{}.",
                    format_minor(r.total_spent_minor),
                    format_minor(r.total_budget_minor),
                    r.elapsed.map(|e| format!(", {:.0}% of the month gone", e * 100.0)).unwrap_or_default()
                );
            }
            if !r.unbudgeted.is_empty() {
                println!("\nWithout a budget:");
                print_table(
                    &["Category", "Spent", "Usual"],
                    &[1, 2],
                    r.unbudgeted
                        .iter()
                        .map(|u| vec![u.path.clone(), format_minor(u.spent_minor), format_minor(u.average_minor)])
                        .collect(),
                );
            }
            if r.uncategorised_spent_minor > 0 {
                println!("Uncategorised spending: {}", format_minor(r.uncategorised_spent_minor));
            }
            println!("\n\"Usual\" is the average of the previous {} months.", budgets::AVERAGE_MONTHS);
        }
        BudgetCmd::Set { category, amount, from } => {
            let c = store.find_category(&category).await?;
            let amount = parse_amount(&amount, AmountFormat::PT)?.abs();
            let from = month(from.as_deref())?;
            budgets::set_budget(store, c.id, from, amount).await?;
            println!("Budget for '{}': {} a month from {}.", c.path, format_minor(amount), from.format("%Y-%m"));
        }
        BudgetCmd::Remove { category, from } => {
            let c = store.find_category(&category).await?;
            let from = month(from.as_deref())?;
            budgets::set_budget(store, c.id, from, 0).await?;
            println!("No budget for '{}' from {} on.", c.path, from.format("%Y-%m"));
        }
    }
    Ok(())
}
