use chrono::NaiveDate;
use pf_domain::RawTransaction;
use pf_domain::money::{AmountError, AmountFormat, parse_amount};
use serde::{Deserialize, Serialize};

use crate::table::{Cell, FileKind, Row, read_csv, read_spreadsheet_xml, sniff};
use crate::{ImportError, ParseOutput};

/// Describes the layout of a bank export, loaded from TOML. See
/// `crates/importers/presets/` and `samples/formats/` for examples.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportFormat {
    /// Free-text label, e.g. "Novo Banco - Saldos e Movimentos".
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub file_type: FileType,
    /// Worksheet name for spreadsheets (default: the first one).
    #[serde(default)]
    pub sheet: Option<String>,
    /// CSV only.
    #[serde(default = "default_delimiter")]
    pub delimiter: char,
    /// CSV only; spreadsheets declare their own encoding.
    #[serde(default)]
    pub encoding: TextEncoding,
    /// Ignore the first N lines/rows. Usually unnecessary: the header row is
    /// found automatically as the first row containing every named column.
    #[serde(default)]
    pub skip_lines: usize,
    #[serde(default = "default_true")]
    pub has_header: bool,

    /// Booking date. Typed date cells are read as-is; text cells use
    /// `date_format` and may carry trailing text (e.g. `21-12-2026|ref`).
    pub date_column: ColumnRef,
    /// chrono format string for text dates, e.g. `%d-%m-%Y`.
    pub date_format: String,
    #[serde(default)]
    pub value_date_column: Option<ColumnRef>,
    /// The bank's own operation code/label (e.g. TPA, SDD, LEV).
    #[serde(default)]
    pub operation_type_column: Option<ColumnRef>,
    /// One or more columns, joined with a space.
    pub description_columns: Vec<ColumnRef>,
    pub amount: AmountColumns,
    #[serde(default)]
    pub balance_column: Option<ColumnRef>,
    #[serde(default)]
    pub counterparty_iban_column: Option<ColumnRef>,

    /// For amounts in text cells; numeric spreadsheet cells don't need it.
    #[serde(default = "default_decimal_separator")]
    pub decimal_separator: char,
    #[serde(default)]
    pub thousands_separator: Option<char>,
    /// Flip the sign of every amount (for exports where spending is positive).
    #[serde(default)]
    pub invert_sign: bool,
    /// Skip rows that do not parse (e.g. a totals footer) instead of failing.
    #[serde(default)]
    pub skip_invalid_rows: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileType {
    /// Detect from the content.
    #[default]
    Auto,
    Csv,
    /// Excel 2003 XML Spreadsheet (what many banks export as `.xls`).
    SpreadsheetXml,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextEncoding {
    /// UTF-8 if the file is valid UTF-8, otherwise Windows-1252.
    #[default]
    Auto,
    Utf8,
    Windows1252,
}

/// A column by header name (case-insensitive) or by 0-based index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ColumnRef {
    Index(usize),
    Name(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AmountColumns {
    /// One signed amount column.
    Single { column: ColumnRef },
    /// Separate debit and credit columns; the sign comes from the column.
    /// Empty cells and a lone `-` count as empty.
    DebitCredit { debit: ColumnRef, credit: ColumnRef },
    /// An unsigned amount plus a column saying which way it went.
    WithDirection {
        column: ColumnRef,
        direction: ColumnRef,
        #[serde(default = "default_debit_marker")]
        debit_marker: String,
        #[serde(default = "default_credit_marker")]
        credit_marker: String,
    },
}

fn default_delimiter() -> char {
    ';'
}
fn default_decimal_separator() -> char {
    ','
}
fn default_true() -> bool {
    true
}
fn default_debit_marker() -> String {
    "D".into()
}
fn default_credit_marker() -> String {
    "C".into()
}

impl ImportFormat {
    pub fn from_toml(text: &str) -> Result<Self, ImportError> {
        let format: Self = toml::from_str(text).map_err(|e| ImportError::Format(e.to_string()))?;
        format.validate()?;
        Ok(format)
    }

    pub fn validate(&self) -> Result<(), ImportError> {
        let err = |m: &str| Err(ImportError::Format(m.to_owned()));
        if !self.delimiter.is_ascii() {
            return err("delimiter must be a single ASCII character");
        }
        if self.thousands_separator == Some(self.decimal_separator) {
            return err("decimal_separator and thousands_separator must differ");
        }
        if self.description_columns.is_empty() {
            return err("description_columns must list at least one column");
        }
        if self.date_format.trim().is_empty() {
            return err("date_format is empty");
        }
        if !self.has_header && self.column_refs().any(|c| matches!(c, ColumnRef::Name(_))) {
            return err("columns must be referenced by index when has_header = false");
        }
        Ok(())
    }

    fn column_refs(&self) -> impl Iterator<Item = &ColumnRef> {
        let amount: Vec<&ColumnRef> = match &self.amount {
            AmountColumns::Single { column } => vec![column],
            AmountColumns::DebitCredit { debit, credit } => vec![debit, credit],
            AmountColumns::WithDirection { column, direction, .. } => vec![column, direction],
        };
        std::iter::once(&self.date_column)
            .chain(self.value_date_column.iter())
            .chain(self.operation_type_column.iter())
            .chain(self.description_columns.iter())
            .chain(amount)
            .chain(self.balance_column.iter())
            .chain(self.counterparty_iban_column.iter())
    }

    fn amount_format(&self) -> AmountFormat {
        AmountFormat { decimal_separator: self.decimal_separator, thousands_separator: self.thousands_separator }
    }

    pub fn parse(&self, bytes: &[u8]) -> Result<ParseOutput, ImportError> {
        self.validate()?;
        let kind = match self.file_type {
            FileType::Auto => sniff(bytes)?,
            FileType::Csv => FileKind::Csv,
            FileType::SpreadsheetXml => FileKind::SpreadsheetXml,
        };
        let rows = match kind {
            FileKind::Csv => read_csv(&decode_text(bytes, self.encoding)?, self.delimiter as u8)?,
            FileKind::SpreadsheetXml => read_spreadsheet_xml(bytes, self.sheet.as_deref())?,
        };
        let rows: Vec<Row> = rows.into_iter().filter(|r| r.number > self.skip_lines as u64).collect();

        let (columns, first_data_row) = if self.has_header {
            let header_index = self.find_header(&rows)?;
            let headers: Vec<String> = rows[header_index].cells.iter().map(|c| c.text().into_owned()).collect();
            (Columns::resolve(self, &headers)?, header_index + 1)
        } else {
            (Columns::resolve(self, &[])?, 0)
        };

        let mut out = ParseOutput::default();
        for row in rows[first_data_row..].iter().filter(|r| !r.is_blank()) {
            match columns.read(row, self) {
                Ok(tx) => out.transactions.push(tx),
                Err(message) if self.skip_invalid_rows => {
                    out.warnings.push(format!("row {}: {message} (skipped)", row.number))
                }
                Err(message) => return Err(ImportError::Row { row: row.number, message }),
            }
        }
        Ok(out)
    }

    /// The first row that contains every column referenced by name (or the
    /// first non-blank row if all columns are referenced by index).
    fn find_header(&self, rows: &[Row]) -> Result<usize, ImportError> {
        let names: Vec<String> = self
            .column_refs()
            .filter_map(|c| match c {
                ColumnRef::Name(n) => Some(header_key(n)),
                ColumnRef::Index(_) => None,
            })
            .collect();
        rows.iter()
            .position(|row| {
                let cells: Vec<String> = row.cells.iter().map(|c| header_key(&c.text())).collect();
                !row.is_blank() && names.iter().all(|n| cells.contains(n))
            })
            .ok_or_else(|| {
                ImportError::Format(format!(
                    "no header row with all of these columns: {}",
                    self.column_refs()
                        .filter_map(|c| match c {
                            ColumnRef::Name(n) => Some(format!("'{n}'")),
                            ColumnRef::Index(_) => None,
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })
    }
}

fn header_key(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn decode_text(bytes: &[u8], encoding: TextEncoding) -> Result<String, ImportError> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let cp1252 = |b: &[u8]| encoding_rs::WINDOWS_1252.decode_without_bom_handling(b).0.into_owned();
    match encoding {
        TextEncoding::Utf8 => String::from_utf8(bytes.to_vec()).map_err(|_| ImportError::Encoding("UTF-8")),
        TextEncoding::Windows1252 => Ok(cp1252(bytes)),
        TextEncoding::Auto => Ok(std::str::from_utf8(bytes).map(str::to_owned).unwrap_or_else(|_| cp1252(bytes))),
    }
}

enum AmountIdx {
    Single(usize),
    DebitCredit { debit: usize, credit: usize },
    WithDirection { column: usize, direction: usize, debit_marker: String, credit_marker: String },
}

/// Column references resolved to indexes against the header row.
struct Columns {
    date: usize,
    value_date: Option<usize>,
    operation_type: Option<usize>,
    description: Vec<usize>,
    amount: AmountIdx,
    balance: Option<usize>,
    counterparty_iban: Option<usize>,
}

impl Columns {
    fn resolve(format: &ImportFormat, headers: &[String]) -> Result<Self, ImportError> {
        let find = |c: &ColumnRef| -> Result<usize, ImportError> {
            match c {
                ColumnRef::Index(i) => Ok(*i),
                ColumnRef::Name(name) => {
                    let wanted = header_key(name);
                    headers.iter().position(|h| header_key(h) == wanted).ok_or_else(|| {
                        ImportError::Format(format!("column '{name}' not found; the file has: {}", headers.join(" | ")))
                    })
                }
            }
        };
        let find_opt = |c: &Option<ColumnRef>| c.as_ref().map(find).transpose();

        Ok(Self {
            date: find(&format.date_column)?,
            value_date: find_opt(&format.value_date_column)?,
            operation_type: find_opt(&format.operation_type_column)?,
            description: format.description_columns.iter().map(find).collect::<Result<_, _>>()?,
            amount: match &format.amount {
                AmountColumns::Single { column } => AmountIdx::Single(find(column)?),
                AmountColumns::DebitCredit { debit, credit } => {
                    AmountIdx::DebitCredit { debit: find(debit)?, credit: find(credit)? }
                }
                AmountColumns::WithDirection { column, direction, debit_marker, credit_marker } => {
                    AmountIdx::WithDirection {
                        column: find(column)?,
                        direction: find(direction)?,
                        debit_marker: debit_marker.trim().to_lowercase(),
                        credit_marker: credit_marker.trim().to_lowercase(),
                    }
                }
            },
            balance: find_opt(&format.balance_column)?,
            counterparty_iban: find_opt(&format.counterparty_iban_column)?,
        })
    }

    fn read(&self, row: &Row, format: &ImportFormat) -> Result<RawTransaction, String> {
        let text = |i: usize| row.get(i).text().into_owned();
        let date = |i: usize| read_date(row.get(i), &format.date_format);
        let amount = |i: usize| read_amount(row.get(i), format.amount_format());
        let required = |i: usize| amount(i)?.ok_or_else(|| "missing amount".to_owned());
        let optional_text = |i: Option<usize>| i.map(text).filter(|s| !s.is_empty());

        let booking_date = date(self.date)?;
        let value_date = match self.value_date {
            Some(i) if !row.get(i).is_blank() => Some(date(i)?),
            _ => None,
        };

        let description = self.description.iter().map(|&i| text(i)).filter(|s| !s.is_empty()).collect::<Vec<_>>();
        if description.is_empty() {
            return Err("empty description".to_owned());
        }

        let mut amount_minor = match &self.amount {
            AmountIdx::Single(i) => required(*i)?,
            AmountIdx::DebitCredit { debit, credit } => match (amount(*debit)?, amount(*credit)?) {
                (None, None) => return Err("no debit or credit amount".to_owned()),
                (d, c) => c.unwrap_or(0).abs() - d.unwrap_or(0).abs(),
            },
            AmountIdx::WithDirection { column, direction, debit_marker, credit_marker } => {
                let value = required(*column)?.abs();
                match text(*direction).to_lowercase() {
                    d if d == *debit_marker => -value,
                    d if d == *credit_marker => value,
                    d => {
                        return Err(format!(
                            "unknown direction '{d}' (expected '{debit_marker}' or '{credit_marker}')"
                        ));
                    }
                }
            }
        };
        if format.invert_sign {
            amount_minor = -amount_minor;
        }

        Ok(RawTransaction {
            booking_date,
            value_date,
            amount_minor,
            description: description.join(" "),
            operation_type: optional_text(self.operation_type),
            counterparty_iban: optional_text(self.counterparty_iban),
            balance_after_minor: match self.balance {
                Some(i) => amount(i)?,
                None => None,
            },
        })
    }
}

fn read_date(cell: &Cell, format: &str) -> Result<NaiveDate, String> {
    if let Cell::Date(d) = cell {
        return Ok(*d);
    }
    let text = cell.text();
    match NaiveDate::parse_and_remainder(&text, format) {
        // Allow trailing non-digit text, e.g. Banco Best's `21-12-2026|ref|PTG`.
        Ok((date, rest)) if !rest.starts_with(|c: char| c.is_ascii_digit()) => Ok(date),
        _ => Err(format!("invalid date '{text}' (expected {format})")),
    }
}

/// `None` for an empty cell or a lone `-`.
fn read_amount(cell: &Cell, text_format: AmountFormat) -> Result<Option<i64>, String> {
    match cell {
        Cell::Number(n) => match parse_amount(n, AmountFormat::PLAIN) {
            Ok(v) => Ok(Some(v)),
            // Binary floating-point noise such as 12.3000000001: round to cents.
            Err(AmountError::TooPrecise(_)) => {
                n.parse::<f64>().map(|f| Some((f * 100.0).round() as i64)).map_err(|_| format!("invalid amount '{n}'"))
            }
            Err(e) => Err(e.to_string()),
        },
        other => {
            let text = other.text();
            if text.is_empty() || text == "-" {
                Ok(None)
            } else {
                parse_amount(&text, text_format).map(Some).map_err(|e| e.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PT_FORMAT: &str = r#"
        name = "test"
        date_column = "Data Mov."
        value_date_column = "Data Valor"
        date_format = "%d-%m-%Y"
        description_columns = ["Descrição"]
        balance_column = "Saldo"
        thousands_separator = "."
        skip_invalid_rows = true

        [amount]
        kind = "debit_credit"
        debit = "Débito"
        credit = "Crédito"
    "#;

    const PT_CSV: &str = "Extrato de conta\n\
        Conta: 0000 0000 0000\n\
        Data Mov.;Data Valor;Descrição;Débito;Crédito;Saldo\n\
        18-12-2026;18-12-2026;COMPRA CONTINENTE LISBOA;45,30;-;1.954,70\n\
        \n\
        19-12-2026;20-12-2026;TRF SALÁRIO;;2.000,00;3.954,70\n\
        Total;;;45,30;2.000,00;\n";

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    #[test]
    fn parses_portuguese_debit_credit_csv_in_windows_1252() {
        let format = ImportFormat::from_toml(PT_FORMAT).unwrap();
        let bytes = encoding_rs::WINDOWS_1252.encode(PT_CSV).0;
        let out = format.parse(&bytes).unwrap();

        assert_eq!(out.transactions.len(), 2);
        let first = &out.transactions[0];
        assert_eq!(first.booking_date, date(18));
        assert_eq!(first.amount_minor, -4_530);
        assert_eq!(first.description, "COMPRA CONTINENTE LISBOA");
        assert_eq!(first.balance_after_minor, Some(195_470));

        let second = &out.transactions[1];
        assert_eq!(second.value_date, Some(date(20)));
        assert_eq!(second.amount_minor, 200_000);
        assert_eq!(second.description, "TRF SALÁRIO");

        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(out.warnings[0].starts_with("row 7:") && out.warnings[0].contains("Total"));
    }

    #[test]
    fn fails_on_bad_row_unless_skipping() {
        let mut format = ImportFormat::from_toml(PT_FORMAT).unwrap();
        format.skip_invalid_rows = false;
        let err = format.parse(PT_CSV.as_bytes()).unwrap_err();
        assert!(matches!(err, ImportError::Row { row: 7, .. }), "{err}");
    }

    #[test]
    fn single_amount_by_index_without_header() {
        let format = ImportFormat::from_toml(
            r#"
            delimiter = ","
            has_header = false
            date_column = 0
            date_format = "%Y-%m-%d"
            description_columns = [1, 2]
            decimal_separator = "."
            amount = { kind = "single", column = 3 }
            "#,
        )
        .unwrap();
        let out = format.parse(b"2026-12-01,MB WAY,Joao,-12.5\n").unwrap();
        assert_eq!(out.transactions[0].description, "MB WAY Joao");
        assert_eq!(out.transactions[0].amount_minor, -1_250);
    }

    #[test]
    fn amount_with_direction_and_date_with_trailing_reference() {
        let format = ImportFormat::from_toml(
            r#"
            date_column = "Data"
            date_format = "%d-%m-%Y"
            description_columns = ["Desc."]
            amount = { kind = "with_direction", column = "Valor", direction = "Tipo" }
            "#,
        )
        .unwrap();
        let csv = "Data;Desc.;Tipo;Valor\n21-12-2026|000736321230|PTG;Salário;C;1489,17\n20-12-2026;Renda;d;500\n";
        let out = format.parse(csv.as_bytes()).unwrap();
        assert_eq!(out.transactions[0].booking_date, date(21));
        assert_eq!(out.transactions[0].amount_minor, 148_917);
        assert_eq!(out.transactions[1].amount_minor, -50_000);

        let bad = format.parse(b"Data;Desc.;Tipo;Valor\n21-12-2026;X;Z;1\n").unwrap_err().to_string();
        assert!(bad.contains("unknown direction 'z'"), "{bad}");
        let bad_date = format.parse(b"Data;Desc.;Tipo;Valor\n21-12-20261;X;C;1\n").unwrap_err().to_string();
        assert!(bad_date.contains("invalid date"), "{bad_date}");
    }

    #[test]
    fn reports_missing_header_columns() {
        let mut format = ImportFormat::from_toml(PT_FORMAT).unwrap();
        format.description_columns = vec![ColumnRef::Name("Descritivo".into())];
        let err = format.parse(PT_CSV.as_bytes()).unwrap_err().to_string();
        assert!(err.contains("no header row") && err.contains("'Descritivo'"), "{err}");
    }

    #[test]
    fn rounds_float_noise_in_numeric_cells() {
        assert_eq!(read_amount(&Cell::Number("12.3000000001".into()), AmountFormat::PT), Ok(Some(1_230)));
        assert_eq!(read_amount(&Cell::Number("-22.5".into()), AmountFormat::PT), Ok(Some(-2_250)));
        assert_eq!(read_amount(&Cell::Text(" - ".into()), AmountFormat::PT), Ok(None));
    }

    #[test]
    fn rejects_invalid_configs() {
        assert!(ImportFormat::from_toml("date_column = 0").is_err());
        let bad = PT_FORMAT.replace("thousands_separator = \".\"", "thousands_separator = \",\"");
        assert!(ImportFormat::from_toml(&bad).unwrap_err().to_string().contains("must differ"));
    }
}
