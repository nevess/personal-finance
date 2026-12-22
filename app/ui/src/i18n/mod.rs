//! UI translations.
//!
//! Every user-facing text is a field of [`Strings`]; each language is one
//! `Strings` value in its own file (`en.rs`, `pt.rs`). A language that misses
//! a field doesn't compile. Texts with values use `{name}` placeholders, filled
//! with [`fill`]; a test checks every language uses the same placeholders.
//!
//! To add a language: add a file with a `Strings` value, a [`Lang`] variant,
//! and its entry in `Lang::ALL` / `Lang::strings`.
//!
//! Data stays as stored (category names, bank descriptions), and error
//! messages from the backend are in English.

mod en;
mod errors;
mod pt;

use std::fmt::Display;

const STORAGE_KEY: &str = "pf.lang";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Pt,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Pt];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Pt => "pt",
        }
    }

    /// The language's own name, for the picker.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Pt => "Português",
        }
    }

    pub fn strings(self) -> &'static Strings {
        match self {
            Lang::En => &en::STRINGS,
            Lang::Pt => &pt::STRINGS,
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        let primary = code.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
        Lang::ALL.into_iter().find(|l| l.code() == primary)
    }

    /// The saved choice, else the system language, else English.
    pub fn detect() -> Lang {
        let window = web_sys::window();
        let saved = window
            .as_ref()
            .and_then(|w| w.local_storage().ok().flatten())
            .and_then(|s| s.get_item(STORAGE_KEY).ok().flatten())
            .and_then(|c| Lang::from_code(&c));
        let system = || window.as_ref().and_then(|w| w.navigator().language()).and_then(|c| Lang::from_code(&c));
        saved.or_else(system).unwrap_or(Lang::En)
    }

    /// A backend error message, in this language where it is a known one.
    pub fn error(self, message: &str) -> String {
        match self {
            Lang::Pt => errors::portuguese(message),
            Lang::En => message.to_owned(),
        }
    }

    /// Remembers the choice and sets `<html lang>`.
    pub fn apply(self) {
        let Some(window) = web_sys::window() else { return };
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(STORAGE_KEY, self.code());
        }
        if let Some(root) = window.document().and_then(|d| d.document_element()) {
            let _ = root.set_attribute("lang", self.code());
        }
    }
}

/// How a language writes numbers, money and dates.
pub struct Format {
    pub decimal: char,
    pub group: char,
    /// `€12.50` rather than `12,50 €`.
    pub currency_before: bool,
    /// chrono format for dates in tables.
    pub date: &'static str,
    pub months_short: [&'static str; 12],
}

/// Replaces `{name}` placeholders: `fill("{n} rows", &[("n", &3)])`.
pub fn fill(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = template.to_owned();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), &value.to_string());
    }
    out
}

macro_rules! strings {
    ($($(#[$doc:meta])* $field:ident),+ $(,)?) => {
        pub struct Strings {
            pub format: Format,
            $($(#[$doc])* pub $field: &'static str,)+
        }

        impl Strings {
            /// (field name, text) for every text, for tests.
            #[cfg_attr(not(test), allow(dead_code))]
            pub fn entries(&self) -> Vec<(&'static str, &'static str)> {
                vec![$((stringify!($field), self.$field)),+]
            }
        }
    };
}

strings! {
    // Shell
    nav_review, nav_transactions, nav_import, nav_rules, nav_report, nav_accounts,
    /// {bank}
    sync_renew,
    /// {n}
    sync_problems,
    /// {when}
    sync_last,
    nav_overview,
    /// {month}
    overview_sub,
    overview_first_run, overview_spent, overview_income, overview_left, overview_review, overview_review_note,
    /// {change} {month}
    overview_versus,
    overview_budgets, overview_no_budgets,
    /// {over} {near} {ok}
    overview_budget_counts,
    overview_top, overview_recent,
    language, db_error, nav_group_insights, nav_group_setup, settings_title, settings_sub,
    // Shared
    loading, save, saving, none_option, choose_option, all_accounts, all_categories, any_account,
    /// {rule} {merchant} {transfers} {uncategorised}
    summary,
    col_date, col_account, col_amount, col_description, col_category, col_type, col_balance, col_total,
    col_priority, col_when, col_text, col_direction, col_name, col_institution, col_currency,
    source_rule, source_merchant, source_transfer, source_manual, source_ml,
    select_all, select_row, bulk_choose, clear_selection,
    /// {n}
    selected_n,
    /// {n} {category}
    bulk_done,
    /// {category} {like}
    suggestion_title,
    /// {n}
    accept_suggestions,
    /// {n}
    suggestions_done,
    rule_toggle, rule_toggle_title, saved, see_transactions, undo, undone, no_category_match, category_cleared,
    /// {category}
    categorised_as,
    /// {n}
    similar_followed,
    /// {rule}
    rule_created,
    // Review
    review_title, review_sub, rerun,
    /// {summary}
    rerun_done,
    caught_up_title, caught_up_text, first_run_title, first_run_text, first_run_import,
    /// {n} {out}
    review_count,
    // Transactions
    tx_title, tx_sub, search_placeholder, uncategorised_only, from, to,
    /// {n}
    show_more,
    clear, no_match,
    /// {n} {in} {out}
    tx_count,
    // Import
    import_title, import_sub, field_account, field_format, field_file, choose_file, drop_hint, preview, import_button, past_imports, no_imports, col_source,
    /// {inserted} {rows}
    import_counts,
    start_date, import_start_hint,
    /// {n}
    before_start,
    date_placeholder, pick_date, month, year,
    working, need_account, need_file,
    /// {inserted} {duplicates}
    imported_toast,
    preview_title,
    /// {n} {in} {out}
    preview_count,
    /// {when} {n}
    already_imported,
    already_safe, import_anyway,
    /// {n}
    imported_title,
    /// {n}
    skipped,
    /// {summary}
    categorised,
    // Rules
    rules_title, rules_sub, new_rule, field_when, field_comparison, field_text, text_placeholder,
    field_direction, field_amount_from, field_amount_to, no_limit, field_category, field_priority,
    preview_matches, save_rule, choose_category,
    /// {value}
    not_amount,
    /// {summary}
    rule_saved,
    builtin_disabled, rule_deleted, edit_rule, enable, rule_enabled,
    /// {n}
    matches,
    /// {n}
    manual_stay,
    your_rules, builtin_rules_hint, see_rule, rule_unused, rule_unused_title, remove_filter,
    /// {n} {total}
    only_rules_in_use,
    /// {rule}
    filter_rule,
    /// {n}
    builtin_rules,
    no_rules, tag_builtin, tag_disabled, disable, delete,
    match_description, match_merchant, match_type,
    op_contains, op_word, op_equals, op_starts_with, op_regex,
    dir_any, dir_debit, dir_credit,
    // Report
    report_title, report_sub,
    /// {n}
    months_n,
    tile_spent, tile_income, tile_uncategorised,
    /// {n}
    n_transactions,
    no_spending, other_categories,
    /// {n}
    uncategorised_n,
    total_spending, income, chart_label,
    /// {pct}
    pct_of_month,
    // Accounts
    accounts_title, accounts_sub, no_accounts, new_account, type_current, type_savings, type_card,
    add_account,
    /// {name}
    account_created,
    account_saved, account_delete_confirm,
    /// {n} {name}
    account_delete_warning,
    /// {name}
    account_deleted,
    database, db_backend, db_location, db_installation, db_version, db_postgres_hint, log_hint, log_open,
    // Categories
    nav_categories,
    categories_title,
    categories_sub,
    new_category,
    show_archived,
    select_category_hint,
    edit_category,
    field_name,
    field_parent,
    top_level,
    field_kind,
    kind_expense,
    kind_income,
    kind_transfer,
    kind_ignore,
    kind_inherited,
    save_changes,
    create,
    cancel,
    category_created,
    category_saved,
    usage,
    archive_title,
    archive_text,
    restore_text,
    archive,
    restore,
    archived_toast,
    restored_toast,
    delete_title,
    delete_text,
    move_to,
    leave_uncategorised,
    confirm_delete,
    deleted_toast,
    builtin_no_delete,
    has_children,
    tag_archived,
    // Budgets
    nav_budgets,
    budgets_title,
    budgets_sub,
    this_month,
    prev_month,
    next_month,
    tile_budgeted,
    tile_budget_spent,
    tile_left,
    month_elapsed,
    no_budgets,
    spent_of,
    left_amount,
    over_amount,
    status_ok,
    status_warning,
    status_ahead,
    status_over,
    expected_by_today,
    usual_amount,
    since_month,
    edit,
    remove,
    budget_saved,
    budget_removed,
    add_budget,
    monthly_amount,
    applies_from,
    without_budget,
    without_budget_sub,
    uncategorised_spent,
    budget_this,
    col_spent,
    col_usual,
    // Bank sync
    nav_bank,
    bank_sub,
    bank_sync_now,
    bank_syncing,
    bank_synced,
    bank_nothing_new,
    bank_failed,
    bank_skipped,
    bank_valid_until,
    bank_access_ended,
    bank_renew,
    bank_disconnect,
    bank_disconnect_text,
    bank_disconnected,
    bank_not_revoked,
    bank_no_accounts,
    bank_col_account,
    bank_col_link,
    bank_col_last,
    bank_card_hint,
    bank_never,
    bank_not_linked,
    bank_start_hint, bank_start_confirm, bank_start_change, bank_since_all,
    /// {date}
    bank_since,
    bank_not_shared,
    bank_finish_title,
    bank_finish_text,
    bank_finish_url, bank_open_again, copy_link, link_copied, bank_error_ended,
    bank_finish_field,
    bank_finish,
    bank_connected,
    bank_connect_title,
    bank_connect_text,
    bank_connect,
    bank_field_bank,
    bank_setup_title,
    bank_setup_intro,
    bank_setup_1,
    bank_setup_2,
    bank_setup_3,
    bank_app_id,
    bank_redirect,
    bank_key,
    // Clear imported data
    clear_title,
    clear_intro,
    clear_open,
    clear_empty,
    clear_warning,
    clear_transactions,
    clear_manual,
    clear_imports,
    clear_kept,
    clear_linked,
    clear_backup,
    clear_type,
    clear_word,
    clear_confirm,
    clear_done,
}

impl Strings {
    /// `1.234,56` / `1,234.56`; negative with a leading minus.
    pub fn number(&self, minor: i64) -> String {
        let abs = minor.unsigned_abs();
        let text = format!("{}{}{:02}", self.group_digits(abs / 100), self.format.decimal, abs % 100);
        if minor < 0 { format!("-{text}") } else { text }
    }

    fn group_digits(&self, value: u64) -> String {
        let digits = value.to_string();
        let mut out = String::with_capacity(digits.len() + digits.len() / 3);
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(self.format.group);
            }
            out.push(c);
        }
        out
    }

    fn with_currency(&self, number: String) -> String {
        match (self.format.currency_before, number.strip_prefix('-')) {
            (true, Some(rest)) => format!("-€{rest}"),
            (true, None) => format!("€{number}"),
            (false, _) => format!("{number} €"),
        }
    }

    /// Money with cents: `1.234,56 €` / `€1,234.56`.
    pub fn money(&self, minor: i64) -> String {
        self.with_currency(self.number(minor))
    }

    /// Whole euros, for chart axes and labels: `1.235 €` / `€1,235`.
    pub fn money_whole(&self, minor: i64) -> String {
        let euros = (minor as f64 / 100.0).round() as i64;
        let grouped = self.group_digits(euros.unsigned_abs());
        self.with_currency(if euros < 0 { format!("-{grouped}") } else { grouped })
    }

    /// "Dez 26" / "Dec 26" from "2026-12".
    pub fn month_label(&self, year_month: &str) -> String {
        let (y, m) = year_month.split_once('-').unwrap_or((year_month, "1"));
        let m: usize = m.parse().unwrap_or(1);
        format!("{} {}", self.format.months_short[m.clamp(1, 12) - 1], y.get(2..).unwrap_or(y))
    }

    pub fn field_label(&self, code: &str) -> &'static str {
        match code {
            "merchant" => self.match_merchant,
            "type" => self.match_type,
            _ => self.match_description,
        }
    }

    pub fn op_label(&self, code: &str) -> &'static str {
        match code {
            "word" => self.op_word,
            "equals" => self.op_equals,
            "starts_with" => self.op_starts_with,
            "regex" => self.op_regex,
            _ => self.op_contains,
        }
    }

    pub fn direction_label(&self, code: &str) -> &'static str {
        match code {
            "debit" => self.dir_debit,
            "credit" => self.dir_credit,
            _ => self.dir_any,
        }
    }

    pub fn source_label(&self, code: &str) -> &'static str {
        match code {
            "rule" => self.source_rule,
            "merchant" => self.source_merchant,
            "transfer" => self.source_transfer,
            "manual" => self.source_manual,
            "ml" => self.source_ml,
            _ => "",
        }
    }

    pub fn kind_label(&self, code: &str) -> &'static str {
        match code {
            "income" => self.kind_income,
            "transfer" => self.kind_transfer,
            "ignore" => self.kind_ignore,
            _ => self.kind_expense,
        }
    }

    pub fn account_type_label(&self, code: &str) -> &'static str {
        match code {
            "savings" => self.type_savings,
            "card" => self.type_card,
            _ => self.type_current,
        }
    }

    pub fn summary_text(&self, s: &pf_api::CategoriseSummary) -> String {
        fill(
            self.summary,
            &[
                ("rule", &s.by_rule),
                ("merchant", &s.by_merchant),
                ("transfers", &s.transfers),
                ("uncategorised", &s.uncategorised),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn placeholders(text: &str) -> BTreeSet<String> {
        text.split('{').skip(1).filter_map(|s| s.split_once('}').map(|(name, _)| name.to_owned())).collect()
    }

    #[test]
    fn every_language_uses_the_same_placeholders() {
        let reference = Lang::En.strings().entries();
        for lang in Lang::ALL {
            for ((key, en), (_, text)) in reference.iter().zip(lang.strings().entries()) {
                assert!(!text.trim().is_empty() || en.trim().is_empty(), "{lang:?}.{key} is empty");
                assert_eq!(placeholders(en), placeholders(text), "{lang:?}.{key} placeholders differ");
            }
        }
    }

    #[test]
    fn numbers_and_money_per_language() {
        let (en, pt) = (Lang::En.strings(), Lang::Pt.strings());
        assert_eq!(pt.number(-123_456), "-1.234,56");
        assert_eq!(en.number(-123_456), "-1,234.56");
        assert_eq!(pt.money(1_250), "12,50 €");
        assert_eq!(en.money(-1_250), "-€12.50");
        assert_eq!(pt.money_whole(123_456), "1.235 €");
        assert_eq!(en.money_whole(100_000_000), "€1,000,000");
        assert_eq!(pt.month_label("2026-12"), "Dez 26");
        assert_eq!(en.month_label("2026-02"), "Feb 26");
    }

    #[test]
    fn language_codes() {
        assert_eq!(Lang::from_code("pt-PT"), Some(Lang::Pt));
        assert_eq!(Lang::from_code("en_GB"), Some(Lang::En));
        assert_eq!(Lang::from_code("fr"), None);
        assert_eq!(fill("{n} of {n}", &[("n", &2)]), "2 of 2");
    }
}
