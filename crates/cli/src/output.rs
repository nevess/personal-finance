//! Plain-text output helpers.

use pf_service::categorise::CategoriseSummary;

pub(crate) fn print_warnings(warnings: &[String]) {
    for w in warnings {
        eprintln!("warning: {w}");
    }
}

pub(crate) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_owned() } else { format!("{}…", s.chars().take(max - 1).collect::<String>()) }
}

pub(crate) fn print_table(headers: &[&str], right_aligned: &[usize], rows: Vec<Vec<String>>) {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for row in &rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }
    let line = |cells: Vec<String>| {
        let parts: Vec<String> = cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let pad = " ".repeat(widths[i] - c.chars().count());
                if right_aligned.contains(&i) { format!("{pad}{c}") } else { format!("{c}{pad}") }
            })
            .collect();
        println!("{}", parts.join("  ").trim_end());
    };
    line(headers.iter().map(|h| (*h).to_owned()).collect());
    line(widths.iter().map(|w| "-".repeat(*w)).collect());
    for row in rows {
        line(row);
    }
}

pub(crate) fn print_summary(s: &CategoriseSummary) {
    println!(
        "Categorised {} transactions: {} by rule, {} by merchant memory, {} transfers, {} set by hand, {} uncategorised ({} changed).",
        s.total, s.by_rule, s.by_merchant, s.transfers, s.manual, s.uncategorised, s.changed
    );
    if s.uncategorised > 0 {
        println!("Review them with: pf tx list --uncategorised");
    }
}
