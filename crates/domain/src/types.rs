use chrono::NaiveDate;

/// Error returned when parsing one of the string-backed enums below.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind} '{value}' (expected one of: {expected})")]
pub struct UnknownVariant {
    pub kind: &'static str,
    pub value: String,
    pub expected: String,
}

/// Declares an enum that is stored in the database and shown in the CLI as a
/// lowercase string.
macro_rules! string_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident => $s:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        pub enum $name {
            $($(#[$vmeta])* #[serde(rename = $s)] $variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn as_str(&self) -> &'static str {
                match self { $($name::$variant => $s),+ }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = UnknownVariant;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s.trim().to_ascii_lowercase().replace('-', "_").as_str() {
                    $($s => Ok($name::$variant),)+
                    _ => Err(UnknownVariant {
                        kind: stringify!($name),
                        value: s.to_owned(),
                        expected: [$($s),+].join(", "),
                    }),
                }
            }
        }
    };
}

string_enum! {
    AccountType {
        Current => "current",
        Savings => "savings",
        Card => "card",
    }
}

string_enum! {
    /// How a category is used in reports.
    CategoryKind {
        Expense => "expense",
        Income => "income",
        /// Money moving between my own accounts: not spending, not income.
        Transfer => "transfer",
        Ignore => "ignore",
    }
}

string_enum! {
    /// Where a transaction's category came from. `Manual` is never overwritten
    /// by automatic categorisation.
    CategorySource {
        None => "none",
        Rule => "rule",
        Merchant => "merchant",
        /// Paired with the opposite leg of a transfer between my own accounts.
        Transfer => "transfer",
        Ml => "ml",
        Manual => "manual",
    }
}

string_enum! {
    /// Which transaction field a rule looks at.
    MatchField {
        /// The normalised description (uppercase, no accents).
        Description => "description",
        /// The merchant/counterparty extracted from the description.
        Merchant => "merchant",
        /// The bank's operation code (TPA, SDD, LEV, ...).
        OperationType => "type",
    }
}

string_enum! {
    /// How a rule compares its pattern. Matching is case- and accent-insensitive.
    MatchOp {
        Contains => "contains",
        /// Contains the pattern as whole word(s): `MEO` matches `MEO SA`, not `ROMEO`.
        Word => "word",
        Equals => "equals",
        StartsWith => "starts_with",
        /// Regular expression, applied to the uppercase, accent-free text.
        Regex => "regex",
    }
}

string_enum! {
    Direction {
        Any => "any",
        /// Money out.
        Debit => "debit",
        /// Money in.
        Credit => "credit",
    }
}

string_enum! {
    ImportSource {
        File => "file",
        Api => "api",
    }
}

/// A transaction as read from a bank export or API, before it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawTransaction {
    pub booking_date: NaiveDate,
    pub value_date: Option<NaiveDate>,
    /// Signed amount in minor units (cents): negative = money out.
    pub amount_minor: i64,
    /// Description exactly as the bank gave it.
    pub description: String,
    /// The bank's own operation code or label, e.g. `TPA`, `SDD`, `CRÉDITOS`.
    pub operation_type: Option<String>,
    pub counterparty_iban: Option<String>,
    /// Account balance after this transaction, when the export has it.
    pub balance_after_minor: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_enums_round_trip() {
        for t in AccountType::ALL {
            assert_eq!(t.as_str().parse::<AccountType>().unwrap(), *t);
        }
        assert_eq!(" Savings ".parse::<AccountType>().unwrap(), AccountType::Savings);
        let err = "loan".parse::<AccountType>().unwrap_err();
        assert!(err.to_string().contains("current, savings, card"));
    }
}
