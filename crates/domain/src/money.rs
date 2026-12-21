//! Money is always an `i64` number of minor units (cents) plus the account's
//! currency. Never floats.

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AmountError {
    #[error("empty amount")]
    Empty,
    #[error("invalid amount '{0}'")]
    Invalid(String),
    #[error("amount '{0}' has more than 2 decimal places")]
    TooPrecise(String),
    #[error("amount '{0}' is out of range")]
    Overflow(String),
}

/// How numbers are written in a file, e.g. Portuguese `1.234,56`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmountFormat {
    pub decimal_separator: char,
    /// `None` means no grouping is allowed.
    pub thousands_separator: Option<char>,
}

impl AmountFormat {
    /// `1.234,56`
    pub const PT: Self = Self { decimal_separator: ',', thousands_separator: Some('.') };
    /// `1234.56`
    pub const PLAIN: Self = Self { decimal_separator: '.', thousands_separator: None };
}

/// Parses an amount like `-1.234,56`, `1 234,56 €`, `(12,30)` or `45,00-`
/// into minor units (2 decimal places).
pub fn parse_amount(input: &str, fmt: AmountFormat) -> Result<i64, AmountError> {
    let invalid = || AmountError::Invalid(input.trim().to_owned());

    // Drop whitespace (incl. non-breaking spaces) and currency markers.
    let mut s: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    for marker in ["EUR", "eur", "€"] {
        s = s.replace(marker, "");
    }
    if s.is_empty() {
        return Err(AmountError::Empty);
    }

    let mut negative = false;
    if s.len() >= 2 && s.starts_with('(') && s.ends_with(')') {
        negative = true;
        s = s[1..s.len() - 1].to_owned();
    }
    if let Some(rest) = s.strip_prefix('-') {
        negative = !negative;
        s = rest.to_owned();
    } else if let Some(rest) = s.strip_prefix('+') {
        s = rest.to_owned();
    } else if let Some(rest) = s.strip_suffix('-') {
        negative = !negative;
        s = rest.to_owned();
    }

    if let Some(t) = fmt.thousands_separator {
        s = s.replace(t, "");
    }

    let (int_part, frac_part) = s.split_once(fmt.decimal_separator).unwrap_or((s.as_str(), ""));
    let all_digits = |p: &str| p.chars().all(|c| c.is_ascii_digit());
    if (int_part.is_empty() && frac_part.is_empty()) || !all_digits(int_part) || !all_digits(frac_part) {
        return Err(invalid());
    }

    // Allow `12,500` style trailing zeros, reject real sub-cent precision.
    let frac = if frac_part.len() > 2 {
        if frac_part[2..].chars().all(|c| c == '0') {
            &frac_part[..2]
        } else {
            return Err(AmountError::TooPrecise(input.trim().to_owned()));
        }
    } else {
        frac_part
    };

    let overflow = || AmountError::Overflow(input.trim().to_owned());
    let int_val: i64 = if int_part.is_empty() { 0 } else { int_part.parse().map_err(|_| overflow())? };
    let frac_val: i64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().map_err(|_| invalid())? * 10,
        _ => frac.parse::<i64>().map_err(|_| invalid())?,
    };
    let total = int_val.checked_mul(100).and_then(|v| v.checked_add(frac_val)).ok_or_else(overflow)?;
    Ok(if negative { -total } else { total })
}

/// Formats minor units the Portuguese way: `-1.234,56`.
pub fn format_minor(minor: i64) -> String {
    let abs = minor.unsigned_abs();
    let int = (abs / 100).to_string();
    let cents = abs % 100;

    let mut grouped = String::with_capacity(int.len() + int.len() / 3);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(c);
    }
    let sign = if minor < 0 { "-" } else { "" };
    format!("{sign}{grouped},{cents:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_portuguese_amounts() {
        let pt = AmountFormat::PT;
        assert_eq!(parse_amount("1.234,56", pt), Ok(123_456));
        assert_eq!(parse_amount("-45,3", pt), Ok(-4_530));
        assert_eq!(parse_amount(" 12 € ", pt), Ok(1_200));
        assert_eq!(parse_amount("1\u{a0}234,56 EUR", pt), Ok(123_456));
        assert_eq!(parse_amount("(12,30)", pt), Ok(-1_230));
        assert_eq!(parse_amount("45,00-", pt), Ok(-4_500));
        assert_eq!(parse_amount("+0,05", pt), Ok(5));
        assert_eq!(parse_amount(",50", pt), Ok(50));
        assert_eq!(parse_amount("12,500", pt), Ok(1_250));
    }

    #[test]
    fn parses_plain_amounts() {
        assert_eq!(parse_amount("-1234.56", AmountFormat::PLAIN), Ok(-123_456));
        // A grouping separator when none is configured is a format mistake.
        assert!(matches!(parse_amount("1,234.56", AmountFormat::PLAIN), Err(AmountError::Invalid(_))));
    }

    #[test]
    fn rejects_bad_amounts() {
        let pt = AmountFormat::PT;
        assert_eq!(parse_amount("", pt), Err(AmountError::Empty));
        assert_eq!(parse_amount(" € ", pt), Err(AmountError::Empty));
        assert!(matches!(parse_amount("12,345", pt), Err(AmountError::TooPrecise(_))));
        assert!(matches!(parse_amount("abc", pt), Err(AmountError::Invalid(_))));
        assert!(matches!(parse_amount("1,2,3", pt), Err(AmountError::Invalid(_))));
        assert!(matches!(parse_amount("99999999999999999999", pt), Err(AmountError::Overflow(_))));
    }

    #[test]
    fn formats_minor_units() {
        assert_eq!(format_minor(0), "0,00");
        assert_eq!(format_minor(5), "0,05");
        assert_eq!(format_minor(-4_530), "-45,30");
        assert_eq!(format_minor(123_456), "1.234,56");
        assert_eq!(format_minor(100_000_000), "1.000.000,00");
        assert!(format_minor(i64::MIN).starts_with('-'));
    }
}
