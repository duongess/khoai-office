use crate::core::style::{rgb, TextStyle};
use calamine::{open_workbook_auto, Data, DataType, Reader};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader as XmlReader;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Read};
use std::path::Path;
use zip::ZipArchive;

#[derive(Clone)]
pub struct Spreadsheet {
    pub sheets: Vec<Sheet>,
}

#[derive(Clone, Serialize)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub column_count: usize,
    #[serde(skip)]
    pub styles: HashMap<(usize, usize), TextStyle>,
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
    let mut origins = Vec::with_capacity(names.len());
    let is_xlsx = path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("xlsx"));
    for name in names {
        let range = workbook
            .worksheet_range(&name)
            .map_err(|error| format!("Could not read sheet {name}: {error}"))?;
        let origin = range.start().unwrap_or((0, 0));
        let rows: Vec<Vec<String>> = range
            .rows()
            .map(|row| row.iter().map(display_cell).collect())
            .collect();
        let column_count = rows.iter().map(Vec::len).max().unwrap_or(0);
        sheets.push(Sheet {
            name,
            rows,
            column_count,
            styles: HashMap::new(),
        });
        origins.push(origin);
    }
    if is_xlsx {
        if let Ok(file) = File::open(path) {
            if let Ok(mut archive) = ZipArchive::new(file) {
                apply_xlsx_styles(&mut archive, &mut sheets, &origins);
            }
        }
    }
    Ok(Spreadsheet { sheets })
}

fn display_cell(cell: &Data) -> String {
    match cell {
        Data::DateTime(value) if value.is_datetime() => cell
            .as_date()
            .map(|date| date.format("%d/%m/%Y").to_string())
            .unwrap_or_else(|| cell.to_string()),
        Data::DateTimeIso(_) => cell
            .as_date()
            .map(|date| date.format("%d/%m/%Y").to_string())
            .unwrap_or_else(|| cell.to_string()),
        _ => cell.to_string(),
    }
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
            styles: HashMap::new(),
        }],
    })
}

fn local_name(name: &[u8]) -> &[u8] {
    name.rsplit(|byte| *byte == b':').next().unwrap_or(name)
}

fn attr(element: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    element.attributes().flatten().find_map(|attribute| {
        (local_name(attribute.key.as_ref()) == key)
            .then(|| {
                attribute
                    .unescape_value()
                    .ok()
                    .map(|value| value.into_owned())
            })
            .flatten()
    })
}

fn read_xml(archive: &mut ZipArchive<File>, path: &str) -> Option<String> {
    let mut xml = String::new();
    archive.by_name(path).ok()?.read_to_string(&mut xml).ok()?;
    Some(xml)
}

fn theme_colors(xml: &str) -> Vec<Option<[u8; 3]>> {
    let mut reader = XmlReader::from_str(xml);
    let mut colors = std::collections::HashMap::new();
    let mut current = String::new();
    let mut in_scheme = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let name = element.name();
                let name = local_name(name.as_ref());
                if name == b"clrScheme" {
                    in_scheme = true;
                } else if in_scheme && name != b"srgbClr" && name != b"sysClr" {
                    current = String::from_utf8_lossy(name).into_owned();
                } else if in_scheme {
                    if let Some(value) =
                        attr(&element, b"lastClr").or_else(|| attr(&element, b"val"))
                    {
                        colors.insert(current.clone(), rgb(&value));
                    }
                }
            }
            Ok(Event::Empty(element)) if in_scheme => {
                let name = element.name();
                if matches!(local_name(name.as_ref()), b"srgbClr" | b"sysClr") {
                    if let Some(value) =
                        attr(&element, b"lastClr").or_else(|| attr(&element, b"val"))
                    {
                        colors.insert(current.clone(), rgb(&value));
                    }
                }
            }
            Ok(Event::End(element)) if local_name(element.name().as_ref()) == b"clrScheme" => {
                in_scheme = false
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    [
        "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ]
    .iter()
    .map(|name| colors.get(*name).copied().flatten())
    .collect()
}

fn xml_color(element: &BytesStart<'_>, theme: &[Option<[u8; 3]>]) -> Option<[u8; 3]> {
    attr(element, b"rgb")
        .as_deref()
        .and_then(|value| value.get(value.len().saturating_sub(6)..))
        .and_then(rgb)
        .or_else(|| {
            attr(element, b"theme")
                .and_then(|value| value.parse::<usize>().ok())
                .and_then(|index| theme.get(index).copied().flatten())
        })
}

fn parse_styles(xml: &str, theme: &[Option<[u8; 3]>]) -> Vec<TextStyle> {
    let mut reader = XmlReader::from_str(xml);
    let mut fonts: Vec<TextStyle> = Vec::new();
    let mut fills: Vec<Option<[u8; 3]>> = Vec::new();
    let mut xfs: Vec<TextStyle> = Vec::new();
    let mut font = None;
    let mut fill = None;
    let mut in_xfs = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let name = element.name();
                match local_name(name.as_ref()) {
                    b"font" => font = Some(TextStyle::default()),
                    b"fill" => fill = Some(None),
                    b"cellXfs" => in_xfs = true,
                    b"xf" if in_xfs => {
                        let mut style = attr(&element, b"fontId")
                            .and_then(|value| value.parse::<usize>().ok())
                            .and_then(|index| fonts.get(index).cloned())
                            .unwrap_or_default();
                        style.bg_color = attr(&element, b"fillId")
                            .and_then(|value| value.parse::<usize>().ok())
                            .and_then(|index| fills.get(index).copied().flatten());
                        xfs.push(style);
                    }
                    _ => apply_style_element(&element, font.as_mut(), fill.as_mut(), theme),
                }
            }
            Ok(Event::Empty(element)) => {
                let name = element.name();
                if local_name(name.as_ref()) == b"font" {
                    fonts.push(TextStyle::default());
                } else if local_name(name.as_ref()) == b"fill" {
                    fills.push(None);
                } else if local_name(name.as_ref()) == b"xf" && in_xfs {
                    let mut style = attr(&element, b"fontId")
                        .and_then(|value| value.parse::<usize>().ok())
                        .and_then(|index| fonts.get(index).cloned())
                        .unwrap_or_default();
                    style.bg_color = attr(&element, b"fillId")
                        .and_then(|value| value.parse::<usize>().ok())
                        .and_then(|index| fills.get(index).copied().flatten());
                    xfs.push(style);
                } else {
                    apply_style_element(&element, font.as_mut(), fill.as_mut(), theme);
                }
            }
            Ok(Event::End(element)) => match local_name(element.name().as_ref()) {
                b"font" => {
                    if let Some(style) = font.take() {
                        fonts.push(style);
                    }
                }
                b"fill" => {
                    if let Some(color) = fill.take() {
                        fills.push(color);
                    }
                }
                b"cellXfs" => in_xfs = false,
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    xfs
}

fn apply_style_element(
    element: &BytesStart<'_>,
    font: Option<&mut TextStyle>,
    fill: Option<&mut Option<[u8; 3]>>,
    theme: &[Option<[u8; 3]>],
) {
    let name = element.name();
    let name = local_name(name.as_ref());
    if let Some(font) = font {
        match name {
            b"b" => font.bold = attr(element, b"val").as_deref() != Some("0"),
            b"i" => font.italic = attr(element, b"val").as_deref() != Some("0"),
            b"u" => font.underline = attr(element, b"val").as_deref() != Some("none"),
            b"sz" => font.size = attr(element, b"val").and_then(|value| value.parse().ok()),
            b"name" => font.font_family = attr(element, b"val"),
            b"color" => font.color = xml_color(element, theme),
            _ => {}
        }
    }
    if let Some(fill) = fill {
        if name == b"fgColor" || (name == b"bgColor" && fill.is_none()) {
            *fill = xml_color(element, theme);
        }
    }
}

fn sheet_paths(archive: &mut ZipArchive<File>, count: usize) -> Vec<String> {
    let mut result: Vec<String> = (1..=count)
        .map(|index| format!("xl/worksheets/sheet{index}.xml"))
        .collect();
    let (Some(workbook), Some(rels)) = (
        read_xml(archive, "xl/workbook.xml"),
        read_xml(archive, "xl/_rels/workbook.xml.rels"),
    ) else {
        return result;
    };
    let mut ids = Vec::new();
    let mut reader = XmlReader::from_str(&workbook);
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) | Ok(Event::Empty(element))
                if local_name(element.name().as_ref()) == b"sheet" =>
            {
                ids.push(attr(&element, b"id"))
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let mut paths = std::collections::HashMap::new();
    let mut reader = XmlReader::from_str(&rels);
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) | Ok(Event::Empty(element))
                if local_name(element.name().as_ref()) == b"Relationship" =>
            {
                if let (Some(id), Some(target)) = (attr(&element, b"Id"), attr(&element, b"Target"))
                {
                    let target = target.trim_start_matches('/');
                    let path = if target.starts_with("xl/") {
                        target.to_owned()
                    } else {
                        format!("xl/{}", target.trim_start_matches("../"))
                    };
                    paths.insert(id, path);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    for (index, id) in ids.into_iter().enumerate().take(count) {
        if let Some(path) = id.and_then(|id| paths.get(&id).cloned()) {
            result[index] = path;
        }
    }
    result
}

fn cell_position(reference: &str) -> Option<(usize, usize)> {
    let mut column = 0usize;
    let mut digits = reference;
    for (index, character) in reference.char_indices() {
        if character.is_ascii_alphabetic() {
            column = column
                .checked_mul(26)?
                .checked_add((character.to_ascii_uppercase() as u8 - b'A' + 1) as usize)?;
            digits = &reference[index + character.len_utf8()..];
        } else {
            break;
        }
    }
    let row = digits.parse::<usize>().ok()?.checked_sub(1)?;
    Some((row, column.checked_sub(1)?))
}

fn apply_sheet_styles(xml: &str, sheet: &mut Sheet, origin: (u32, u32), xfs: &[TextStyle]) {
    let mut reader = XmlReader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) | Ok(Event::Empty(element))
                if local_name(element.name().as_ref()) == b"c" =>
            {
                let Some((row, column)) = attr(&element, b"r").as_deref().and_then(cell_position)
                else {
                    continue;
                };
                let Some(index) =
                    attr(&element, b"s").and_then(|value| value.parse::<usize>().ok())
                else {
                    continue;
                };
                let Some(row) = row.checked_sub(origin.0 as usize) else {
                    continue;
                };
                let Some(column) = column.checked_sub(origin.1 as usize) else {
                    continue;
                };
                if let Some(style) = xfs.get(index) {
                    if row < sheet.rows.len() && column < sheet.column_count {
                        sheet.styles.insert((row, column), style.clone());
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
}

fn apply_xlsx_styles(archive: &mut ZipArchive<File>, sheets: &mut [Sheet], origins: &[(u32, u32)]) {
    let theme = read_xml(archive, "xl/theme/theme1.xml")
        .map(|xml| theme_colors(&xml))
        .unwrap_or_default();
    let Some(xml) = read_xml(archive, "xl/styles.xml") else {
        return;
    };
    let xfs = parse_styles(&xml, &theme);
    for (index, path) in sheet_paths(archive, sheets.len()).into_iter().enumerate() {
        if let Some(xml) = read_xml(archive, &path) {
            apply_sheet_styles(&xml, &mut sheets[index], origins[index], &xfs);
        }
    }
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
    use calamine::{ExcelDateTime, ExcelDateTimeType};
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    #[test]
    fn formats_date_cells_but_keeps_plain_numbers() {
        let serial = Data::DateTime(ExcelDateTime::new(
            38_581.0,
            ExcelDateTimeType::DateTime,
            false,
        ));
        assert_eq!(display_cell(&serial), "17/08/2005");
        assert_eq!(
            display_cell(&Data::DateTimeIso("2005-08-17T12:00:00".into())),
            "17/08/2005"
        );
        assert_eq!(display_cell(&Data::Int(38_581)), "38581");
    }

    #[test]
    fn parses_xlsx_font_fill_theme_and_cell_coordinates() {
        let theme = theme_colors(
            r#"<a:theme><a:clrScheme><a:accent1><a:srgbClr val="112233"/></a:accent1></a:clrScheme></a:theme>"#,
        );
        let styles = parse_styles(
            r#"<styleSheet><fonts count="1"><font><b/><i/><sz val="14"/><name val="Calibri"/><color theme="4"/></font></fonts><fills count="1"><fill><patternFill patternType="solid"><fgColor rgb="FFFFEE00"/></patternFill></fill></fills><cellXfs count="1"><xf fontId="0" fillId="0"/></cellXfs></styleSheet>"#,
            &theme,
        );
        assert_eq!(styles[0].color, Some([17, 34, 51]));
        assert_eq!(styles[0].bg_color, Some([255, 238, 0]));
        assert_eq!(styles[0].size, Some(14.0));
        assert!(styles[0].bold && styles[0].italic);
        assert_eq!(styles[0].font_family.as_deref(), Some("Calibri"));
        assert_eq!(cell_position("AB12"), Some((11, 27)));
        let mut sheet = Sheet {
            name: "Data".into(),
            rows: vec![vec!["x".into()]],
            column_count: 1,
            styles: HashMap::new(),
        };
        apply_sheet_styles(
            r#"<worksheet><sheetData><row r="12"><c r="AB12" s="0"/></row></sheetData></worksheet>"#,
            &mut sheet,
            (11, 27),
            &styles,
        );
        assert_eq!(sheet.styles[&(0, 0)].color, Some([17, 34, 51]));
    }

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
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" s="1" t="inlineStr"><is><t>Xin chào</t></is></c><c r="B1"><v>42</v></c></row></sheetData></worksheet>"#,
            ),
            (
                "xl/styles.xml",
                r#"<styleSheet><fonts count="2"><font/><font><b/><color rgb="FF336699"/><sz val="13"/></font></fonts><fills count="1"><fill><patternFill patternType="solid"><fgColor rgb="FFFFEECC"/></patternFill></fill></fills><cellXfs count="2"><xf fontId="0" fillId="0"/><xf fontId="1" fillId="0"/></cellXfs></styleSheet>"#,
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
        let style = &workbook.sheets[0].styles[&(0, 0)];
        assert!(style.bold);
        assert_eq!(style.color, Some([51, 102, 153]));
        assert_eq!(style.bg_color, Some([255, 238, 204]));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
