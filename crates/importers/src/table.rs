//! File readers that produce a plain table of rows and cells.

use std::borrow::Cow;

use chrono::NaiveDate;

use crate::ImportError;

const SPREADSHEET_NS: &str = "urn:schemas-microsoft-com:office:spreadsheet";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    Empty,
    Text(String),
    /// A typed numeric cell, written with `.` as decimal separator.
    Number(String),
    Date(NaiveDate),
}

impl Cell {
    pub fn text(&self) -> Cow<'_, str> {
        match self {
            Cell::Empty => Cow::Borrowed(""),
            Cell::Text(s) | Cell::Number(s) => Cow::Borrowed(s.trim()),
            Cell::Date(d) => Cow::Owned(d.to_string()),
        }
    }

    pub fn is_blank(&self) -> bool {
        self.text().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// 1-based line (CSV) or row (spreadsheet) number, for messages.
    pub number: u64,
    pub cells: Vec<Cell>,
}

impl Row {
    pub fn get(&self, index: usize) -> &Cell {
        self.cells.get(index).unwrap_or(&Cell::Empty)
    }

    pub fn is_blank(&self) -> bool {
        self.cells.iter().all(Cell::is_blank)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Csv,
    SpreadsheetXml,
}

/// Works out what kind of file this is from its content, not its extension:
/// banks happily call XML or HTML files `.xls`.
pub fn sniff(bytes: &[u8]) -> Result<FileKind, ImportError> {
    let bytes = strip_bom(bytes);
    if bytes.starts_with(b"PK\x03\x04") {
        return Err(ImportError::File(
            "this is a modern Excel/OpenDocument file (.xlsx/.ods), which isn't supported yet".into(),
        ));
    }
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err(ImportError::File("this is a legacy binary Excel file (.xls), which isn't supported yet".into()));
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    if head.trim_start().starts_with('<') {
        return if head.contains(SPREADSHEET_NS) {
            Ok(FileKind::SpreadsheetXml)
        } else {
            Err(ImportError::File("this is an XML/HTML file but not an Excel XML spreadsheet".into()))
        };
    }
    Ok(FileKind::Csv)
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

pub fn read_csv(text: &str, delimiter: u8) -> Result<Vec<Row>, ImportError> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());

    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record?;
        rows.push(Row {
            number: record.position().map_or(0, |p| p.line()),
            cells: record.iter().map(|s| if s.is_empty() { Cell::Empty } else { Cell::Text(s.to_owned()) }).collect(),
        });
    }
    Ok(rows)
}

/// Reads one worksheet (the named one, or the first) of an Excel 2003 XML
/// Spreadsheet, honouring the encoding in the XML declaration.
pub fn read_spreadsheet_xml(bytes: &[u8], sheet: Option<&str>) -> Result<Vec<Row>, ImportError> {
    let text = decode_xml(bytes);
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(&text, options)
        .map_err(|e| ImportError::File(format!("invalid XML spreadsheet: {e}")))?;

    let is = |node: &roxmltree::Node, name: &str| {
        node.is_element() && node.tag_name().name() == name && node.tag_name().namespace() == Some(SPREADSHEET_NS)
    };
    let ss_attr =
        |node: &roxmltree::Node<'_, '_>, name: &str| node.attribute((SPREADSHEET_NS, name)).map(str::to_owned);

    let worksheets: Vec<_> = doc.root_element().children().filter(|n| is(n, "Worksheet")).collect();
    let worksheet = match sheet {
        Some(wanted) => worksheets.iter().find(|w| ss_attr(w, "Name").as_deref() == Some(wanted)).ok_or_else(|| {
            let names: Vec<String> = worksheets.iter().filter_map(|w| ss_attr(w, "Name")).collect();
            ImportError::File(format!("worksheet '{wanted}' not found; the file has: {}", names.join(", ")))
        })?,
        None => worksheets.first().ok_or_else(|| ImportError::File("the spreadsheet has no worksheets".into()))?,
    };
    let Some(table) = worksheet.children().find(|n| is(n, "Table")) else {
        return Ok(Vec::new());
    };

    let index_attr = |node: &roxmltree::Node<'_, '_>, name: &str| -> Result<Option<u64>, ImportError> {
        ss_attr(node, name)
            .map(|v| v.parse::<u64>().map_err(|_| ImportError::File(format!("invalid ss:{name} '{v}'"))))
            .transpose()
    };

    let mut rows = Vec::new();
    let mut row_number = 0u64;
    for row_node in table.children().filter(|n| is(n, "Row")) {
        row_number = index_attr(&row_node, "Index")?.unwrap_or(row_number + 1);
        let mut cells: Vec<Cell> = Vec::new();
        for cell_node in row_node.children().filter(|n| is(n, "Cell")) {
            // ss:Index is 1-based and skips over empty cells.
            if let Some(index) = index_attr(&cell_node, "Index")? {
                let index = usize::try_from(index.saturating_sub(1)).unwrap_or(usize::MAX);
                if index > cells.len() {
                    cells.resize(index, Cell::Empty);
                }
            }
            let data = cell_node.children().find(|n| is(n, "Data"));
            cells.push(data.map_or(Cell::Empty, |d| {
                let text: String = d.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
                typed_cell(ss_attr(&d, "Type").as_deref(), text)
            }));
            // A merged cell also occupies the next MergeAcross columns.
            let merged = index_attr(&cell_node, "MergeAcross")?.unwrap_or(0);
            cells.extend((0..merged).map(|_| Cell::Empty));
        }
        rows.push(Row { number: row_number, cells });
    }
    Ok(rows)
}

fn typed_cell(kind: Option<&str>, text: String) -> Cell {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Cell::Empty;
    }
    match kind {
        Some("Number") => Cell::Number(trimmed.to_owned()),
        Some("DateTime") => trimmed
            .get(..10)
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            .map_or_else(|| Cell::Text(text.clone()), Cell::Date),
        _ => Cell::Text(text),
    }
}

/// Decodes using the `encoding="…"` of the XML declaration (default UTF-8).
fn decode_xml(bytes: &[u8]) -> String {
    let bytes = strip_bom(bytes);
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]);
    let label = head
        .find("?>")
        .map(|end| &head[..end])
        .and_then(|decl| decl.split("encoding=").nth(1))
        .and_then(|rest| rest.trim_start_matches(['"', '\'']).split(['"', '\'']).next())
        .unwrap_or("utf-8");
    let encoding = encoding_rs::Encoding::for_label(label.trim().as_bytes()).unwrap_or(encoding_rs::UTF_8);
    encoding.decode_without_bom_handling(bytes).0.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<?mso-application progid="Excel.Sheet"?>
<Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet" xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet" xmlns:html="http://www.w3.org/TR/REC-html40">
 <Worksheet ss:Name="first">
  <Table>
   <Row><Cell><Data ss:Type="String">A &amp; B</Data></Cell><Cell ss:Index="3"><Data ss:Type="Number">-22.5</Data></Cell></Row>
   <Row ss:Index="4"><Cell ss:MergeAcross="1"><Data ss:Type="String"></Data></Cell><Cell><Data ss:Type="DateTime">2026-12-20T00:00:00.000</Data></Cell><Cell><ss:Data ss:Type="String"><html:B>bold</html:B> text</ss:Data></Cell></Row>
  </Table>
 </Worksheet>
 <Worksheet ss:Name="second"><Table><Row><Cell><Data ss:Type="String">other</Data></Cell></Row></Table></Worksheet>
</Workbook>"#;

    #[test]
    fn reads_xml_spreadsheet_cells_and_positions() {
        let rows = read_spreadsheet_xml(XML.as_bytes(), None).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].number, 1);
        assert_eq!(rows[0].cells, vec![Cell::Text("A & B".into()), Cell::Empty, Cell::Number("-22.5".into())]);
        assert_eq!(rows[1].number, 4);
        assert_eq!(rows[1].get(2), &Cell::Date(NaiveDate::from_ymd_opt(2026, 12, 20).unwrap()));
        assert_eq!(rows[1].get(3).text(), "bold text");
        assert_eq!(rows[1].get(9), &Cell::Empty);
    }

    #[test]
    fn selects_worksheet_by_name() {
        let rows = read_spreadsheet_xml(XML.as_bytes(), Some("second")).unwrap();
        assert_eq!(rows[0].get(0).text(), "other");
        let err = read_spreadsheet_xml(XML.as_bytes(), Some("nope")).unwrap_err().to_string();
        assert!(err.contains("first, second"), "{err}");
    }

    #[test]
    fn honours_declared_latin1_encoding() {
        let xml = XML.replace("utf-8", "iso-8859-1").replace("A &amp; B", "Descrição");
        let bytes = encoding_rs::WINDOWS_1252.encode(&xml).0;
        assert_eq!(read_spreadsheet_xml(&bytes, None).unwrap()[0].get(0).text(), "Descrição");
    }

    #[test]
    fn sniffs_file_kinds() {
        assert_eq!(sniff(XML.as_bytes()).unwrap(), FileKind::SpreadsheetXml);
        assert_eq!(sniff(b"\xEF\xBB\xBFData;Valor\n").unwrap(), FileKind::Csv);
        assert!(sniff(b"PK\x03\x04rest").unwrap_err().to_string().contains(".xlsx"));
        assert!(sniff(b"<html><table>").is_err());
    }
}
