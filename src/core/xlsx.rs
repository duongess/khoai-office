use calamine::{open_workbook_auto, Reader};
use serde::Serialize;
use std::fs::OpenOptions;
use std::io::BufWriter;
use std::path::Path;

#[derive(Clone)]
pub struct Spreadsheet {
    pub sheets: Vec<Sheet>,
}

#[derive(Clone, Serialize)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub column_count: usize,
}

#[derive(Clone, Copy)]
pub enum ExportFormat {
    Csv,
    Json,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }
}

pub fn read(path: &Path) -> Result<Spreadsheet, String> {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"))
    {
        return read_csv(path);
    }

    let mut workbook = open_workbook_auto(path).map_err(|error| error.to_string())?;
    let names = workbook.sheet_names().to_vec();
    let mut sheets = Vec::with_capacity(names.len());
    for name in names {
        let range = workbook
            .worksheet_range(&name)
            .map_err(|error| format!("Could not read sheet {name}: {error}"))?;
        let rows: Vec<Vec<String>> = range
            .rows()
            .map(|row| row.iter().map(ToString::to_string).collect())
            .collect();
        let column_count = rows.iter().map(Vec::len).max().unwrap_or(0);
        sheets.push(Sheet {
            name,
            rows,
            column_count,
        });
    }
    Ok(Spreadsheet { sheets })
}

fn read_csv(path: &Path) -> Result<Spreadsheet, String> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_path(path)
        .map_err(|error| error.to_string())?;
    let rows: Vec<Vec<String>> = reader
        .records()
        .map(|record| {
            record
                .map(|record| record.iter().map(str::to_owned).collect())
                .map_err(|error| error.to_string())
        })
        .collect::<Result<_, _>>()?;
    let column_count = rows.iter().map(Vec::len).max().unwrap_or(0);
    Ok(Spreadsheet {
        sheets: vec![Sheet {
            name: "CSV".into(),
            rows,
            column_count,
        }],
    })
}

/// Creates a new export file. Existing files, including the source document, are never replaced.
pub fn export_sheet(
    sheet: &Sheet,
    input_path: &Path,
    output_path: &Path,
    format: ExportFormat,
) -> Result<(), String> {
    if input_path == output_path {
        return Err("Choose a path different from the source document".into());
    }
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output_path)
        .map_err(|error| format!("Could not create {}: {error}", output_path.display()))?;
    let writer = BufWriter::new(file);
    match format {
        ExportFormat::Csv => {
            let mut csv = csv::WriterBuilder::new()
                .has_headers(false)
                .flexible(true)
                .from_writer(writer);
            for row in &sheet.rows {
                csv.write_record(row).map_err(|error| error.to_string())?;
            }
            csv.flush().map_err(|error| error.to_string())
        }
        ExportFormat::Json => {
            serde_json::to_writer_pretty(writer, &sheet.rows).map_err(|error| error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn test_dir() -> std::path::PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("khoai-xlsx-{}-{suffix}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn csv_reads_variable_width_rows_and_exports_without_replacing_files() {
        let dir = test_dir();
        let input = dir.join("source.csv");
        let output = dir.join("sheet.json");
        let output_csv = dir.join("sheet.csv");
        std::fs::write(&input, "name,note\nLan,\"a,b\"\nMinh\n").unwrap();
        let workbook = read(&input).unwrap();
        let sheet = &workbook.sheets[0];
        assert_eq!(sheet.column_count, 2);
        assert_eq!(sheet.rows[1], ["Lan", "a,b"]);
        assert_eq!(sheet.rows[2], ["Minh"]);
        export_sheet(sheet, &input, &output, ExportFormat::Json).unwrap();
        export_sheet(sheet, &input, &output_csv, ExportFormat::Csv).unwrap();
        let rows: Vec<Vec<String>> =
            serde_json::from_slice(&std::fs::read(&output).unwrap()).unwrap();
        assert_eq!(rows, sheet.rows);
        assert_eq!(read(&output_csv).unwrap().sheets[0].rows, sheet.rows);
        assert!(export_sheet(sheet, &input, &input, ExportFormat::Csv).is_err());
        assert!(export_sheet(sheet, &input, &output, ExportFormat::Json).is_err());
        assert_eq!(
            std::fs::read_to_string(&input).unwrap(),
            "name,note\nLan,\"a,b\"\nMinh\n"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_xlsx_sheet_names_and_cells() {
        let dir = test_dir();
        let input = dir.join("book.xlsx");
        let mut zip = ZipWriter::new(std::fs::File::create(&input).unwrap());
        for (name, content) in [
            (
                "[Content_Types].xml",
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
            ),
            (
                "_rels/.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Xin chào</t></is></c><c r="B1"><v>42</v></c></row></sheetData></worksheet>"#,
            ),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let workbook = read(&input).unwrap();
        assert_eq!(workbook.sheets.len(), 1);
        assert_eq!(workbook.sheets[0].name, "Data");
        assert_eq!(workbook.sheets[0].rows[0], ["Xin chào", "42"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
