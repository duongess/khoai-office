use crate::core::{self, Document};
use egui_extras::{Column, TableBuilder};
use std::path::Path;

pub fn show(
    ui: &mut egui::Ui,
    path: Option<&Path>,
    document: Option<&Document>,
    selected_sheet: &mut usize,
    loading: bool,
) {
    let Some(path) = path else {
        ui.heading("Viewer");
        ui.label("Open an Office document to start viewing.");
        return;
    };
    ui.heading(
        path.file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_else(|| path.to_string_lossy()),
    );
    if loading {
        ui.label("Loading document...");
        return;
    }
    match document {
        Some(Document::Spreadsheet(spreadsheet)) => {
            show_spreadsheet(ui, spreadsheet, selected_sheet)
        }
        Some(Document::Text(document)) => {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add(egui::Label::new(&document.text).selectable(true));
            });
        }
        None => {
            ui.label("No preview available. See the status bar for details.");
        }
    }
}

fn show_spreadsheet(
    ui: &mut egui::Ui,
    spreadsheet: &core::xlsx::Spreadsheet,
    selected_sheet: &mut usize,
) {
    if spreadsheet.sheets.is_empty() {
        ui.label("This workbook has no sheets.");
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for (index, sheet) in spreadsheet.sheets.iter().enumerate() {
            ui.selectable_value(selected_sheet, index, &sheet.name);
        }
    });
    ui.separator();
    let sheet = &spreadsheet.sheets[(*selected_sheet).min(spreadsheet.sheets.len() - 1)];
    ui.label(format!(
        "{} rows, {} columns",
        sheet.rows.len(),
        sheet.column_count
    ));
    let columns = sheet.column_count.max(1);
    egui::ScrollArea::horizontal().show(ui, |ui| {
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .columns(Column::initial(160.0).resizable(true), columns)
            .header(24.0, |mut header| {
                for column in 0..columns {
                    header.col(|ui| {
                        ui.strong(format!("Column {}", column + 1));
                    });
                }
            })
            .body(|body| {
                // TableBuilder only creates widgets for rows currently in view.
                body.rows(24.0, sheet.rows.len(), |mut row| {
                    let index = row.index();
                    for column in 0..columns {
                        row.col(|ui| {
                            ui.label(
                                sheet.rows[index]
                                    .get(column)
                                    .map(String::as_str)
                                    .unwrap_or(""),
                            );
                        });
                    }
                });
            });
    });
}
