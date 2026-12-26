use crate::core::{docx::Block, xlsx::ExportFormat, Document};
use eframe::egui;
use std::path::Path;

pub enum ToolAction {
    ExportSheet(ExportFormat),
    ExtractImages,
    ConvertPdf,
}

pub struct DocumentInfo {
    size: Result<u64, String>,
    format: String,
    details: Details,
}

enum Details {
    Spreadsheet {
        sheets: Vec<(usize, usize)>,
    },
    Text {
        words: usize,
    },
    Presentation {
        slides: usize,
        embedded_files: usize,
    },
}

impl DocumentInfo {
    pub fn from_document(path: &Path, document: &Document) -> Self {
        let size = std::fs::metadata(path)
            .map(|metadata| metadata.len())
            .map_err(|error| error.to_string());
        let format = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("Unknown")
            .to_ascii_uppercase();
        let details = match document {
            Document::Spreadsheet(workbook) => Details::Spreadsheet {
                sheets: workbook
                    .sheets
                    .iter()
                    .map(|sheet| (sheet.rows.len(), sheet.column_count))
                    .collect(),
            },
            Document::Text(document) => Details::Text {
                words: word_count(&document.blocks),
            },
            Document::Presentation(presentation) => Details::Presentation {
                slides: presentation.slides.len(),
                embedded_files: presentation.media.len(),
            },
        };
        Self {
            size,
            format,
            details,
        }
    }
}

fn word_count(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|block| match block {
            Block::Heading { text, .. } | Block::Paragraph(text) => text.split_whitespace().count(),
            Block::Table(rows) => rows
                .iter()
                .flatten()
                .map(|cell| cell.split_whitespace().count())
                .sum(),
        })
        .sum()
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    path: Option<&Path>,
    document: Option<&Document>,
    info: Option<&DocumentInfo>,
    selected_sheet: usize,
    extraction_count: Option<usize>,
    busy: bool,
    loading: bool,
) -> Option<ToolAction> {
    let mut action = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.heading("Tools");
        let Some(path) = path else {
            ui.label("Open an Office document to use these tools.");
            return;
        };
        ui.label(
            path.file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_else(|| path.to_string_lossy()),
        );
        if loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading document...");
            });
        }
        let available = !busy && !loading;
        ui.add_space(8.0);
        ui.group(|ui| {
            ui.heading("Export");
            ui.label("Export the current spreadsheet sheet.");
            let spreadsheet = matches!(document, Some(Document::Spreadsheet(_)));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(available && spreadsheet, egui::Button::new("Export CSV..."))
                    .clicked()
                {
                    action = Some(ToolAction::ExportSheet(ExportFormat::Csv));
                }
                if ui
                    .add_enabled(
                        available && spreadsheet,
                        egui::Button::new("Export JSON..."),
                    )
                    .clicked()
                {
                    action = Some(ToolAction::ExportSheet(ExportFormat::Json));
                }
            });
        });
        ui.add_space(8.0);
        ui.group(|ui| {
            ui.heading("Asset Extraction");
            ui.label("Save embedded images to a selected folder.");
            let extractable = path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    matches!(
                        extension.to_ascii_lowercase().as_str(),
                        "docx" | "pptx" | "xlsx"
                    )
                });
            if ui
                .add_enabled(
                    available && extractable,
                    egui::Button::new("Extract Images..."),
                )
                .clicked()
            {
                action = Some(ToolAction::ExtractImages);
            }
            if let Some(count) = extraction_count {
                ui.label(format!("{count} images extracted"));
            }
        });
        ui.add_space(8.0);
        ui.group(|ui| {
            ui.heading("PDF Conversion");
            ui.label("Convert with LibreOffice to a PDF in a selected folder.");
            if ui
                .add_enabled(available, egui::Button::new("Convert to PDF..."))
                .clicked()
            {
                action = Some(ToolAction::ConvertPdf);
            }
        });
        ui.add_space(8.0);
        ui.group(|ui| {
            ui.heading("Document Info / Stats");
            if let Some(info) = info {
                ui.label(format!("Format: {}", info.format));
                match &info.size {
                    Ok(size) => {
                        ui.label(format!("File size: {size} bytes"));
                    }
                    Err(error) => {
                        ui.label(format!("File size unavailable: {error}"));
                    }
                }
                match &info.details {
                    Details::Spreadsheet { sheets } => {
                        ui.label(format!("Sheets: {}", sheets.len()));
                        if let Some((rows, columns)) = sheets.get(selected_sheet) {
                            ui.label(format!("Current sheet: {rows} rows, {columns} columns"));
                        }
                    }
                    Details::Text { words } => {
                        ui.label(format!("Words: {words}"));
                    }
                    Details::Presentation {
                        slides,
                        embedded_files,
                    } => {
                        ui.label(format!("Slides: {slides}"));
                        ui.label(format!("Embedded files: {embedded_files}"));
                    }
                }
            } else if !loading {
                ui.label("Document details unavailable.");
            }
        });
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_words_in_headings_paragraphs_and_tables() {
        let blocks = vec![
            Block::Heading {
                level: 1,
                text: "Xin chào".into(),
            },
            Block::Paragraph("one  two\nthree".into()),
            Block::Table(vec![vec!["four five".into(), "six".into()]]),
        ];
        assert_eq!(word_count(&blocks), 8);
    }
}
