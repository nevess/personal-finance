//! Bundled bank presets against anonymised fixtures that mirror the real
//! exports' structure (encoding, preamble, cell types). All data is fictional.

use chrono::NaiveDate;
use pf_importers::presets;

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

#[test]
fn novobanco_excel_export() {
    let bytes = include_bytes!("data/novobanco-sample.xls");
    let out = presets::find("novobanco").unwrap().format().parse(bytes).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);

    let t = &out.transactions;
    assert_eq!(t.len(), 6);

    assert_eq!(t[0].booking_date, date(2026, 12, 20));
    assert_eq!(t[0].operation_type.as_deref(), Some("TPA"));
    assert_eq!(t[0].amount_minor, -2_250);
    assert_eq!(t[0].balance_after_minor, Some(102_053));
    assert!(t[0].description.starts_with("COMPRA MB CARTAO"));

    assert_eq!(t[1].operation_type, None, "empty Tipo");
    assert_eq!(t[1].amount_minor, -500);

    assert_eq!(t[2].value_date, Some(date(2026, 12, 15)), "value date differs from booking date");
    assert!(t[2].description.contains("LOJA & CIA"), "XML entities decoded");

    assert_eq!(t[3].operation_type.as_deref(), Some("CRD"));
    assert_eq!(t[3].amount_minor, 30_000, "credit");

    assert_eq!(t[5].operation_type.as_deref(), Some("LEV"));
    assert_eq!(t[5].amount_minor, -10_000);
}

#[test]
fn bancobest_excel_export() {
    let bytes = include_bytes!("data/bancobest-sample.xls");
    let out = presets::find("BancoBest").unwrap().format().parse(bytes).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);

    let t = &out.transactions;
    assert_eq!(t.len(), 3);

    assert_eq!(t[0].booking_date, date(2026, 12, 21), "date taken from 'date|ref|PTG'");
    assert_eq!(t[0].operation_type.as_deref(), Some("CRÉDITOS"));
    assert_eq!(t[0].amount_minor, 148_917);
    assert_eq!(t[0].balance_after_minor, Some(543_556));

    assert_eq!(t[1].operation_type.as_deref(), Some("TRANSFERÊNCIAS"));
    assert_eq!(t[1].amount_minor, -25_000, "D = debit");
    assert_eq!(t[1].description, "TRF IMEDIATA SEPA PARA TITULAR EXEMPLO");
}

#[test]
fn presets_reject_the_other_banks_file() {
    let err = presets::find("novobanco")
        .unwrap()
        .format()
        .parse(include_bytes!("data/bancobest-sample.xls"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("no header row"), "{err}");
}
