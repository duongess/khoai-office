use calamine::{open_workbook_auto, Reader};
use std::path::Path;

pub struct Spreadsheet {
    pub sheets: Vec<Sheet>,
}

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub column_count: usize,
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
