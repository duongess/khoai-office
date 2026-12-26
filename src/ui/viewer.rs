use crate::core::{self, docx::Block, xlsx::ExportFormat, Document};
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use std::path::Path;

#[derive(Default)]
pub struct ViewerState {
    pub selected_sheet: usize,
    selected_slide: usize,
    search: String,
    filtered_sheet: Option<usize>,
    filtered_query: String,
    filtered_rows: Vec<usize>,
}

pub enum ViewerAction {
    ExportSheet(ExportFormat),
    SaveMedia(usize),
}

pub fn show(
    ui: &mut egui::Ui,
    path: Option<&Path>,
    document: Option<&Document>,
    state: &mut ViewerState,
    loading: bool,
) -> Option<ViewerAction> {
    let Some(path) = path else {
        ui.heading("Viewer");
        ui.label("Open an Office document to start viewing.");
        return None;
    };
    ui.heading(
        path.file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_else(|| path.to_string_lossy()),
    );
    if loading {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Loading document...");
        });
        return None;
    }
    match document {
        Some(Document::Spreadsheet(spreadsheet)) => show_spreadsheet(ui, spreadsheet, state),
        Some(Document::Text(document)) => {
            show_document(ui, document, state);
            None
        }
        Some(Document::Presentation(presentation)) => show_presentation(ui, presentation, state),
        None => {
            ui.label("No preview available. See the status bar for details.");
            None
        }
    }
}

fn search_bar(ui: &mut egui::Ui, search: &mut String) {
    let id = ui.make_persistent_id("viewer_search");
    if ui.input(|input| input.modifiers.ctrl && input.key_pressed(egui::Key::F)) {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    ui.horizontal(|ui| {
        ui.label("Search:");
        ui.add(
            egui::TextEdit::singleline(search)
                .id(id)
                .hint_text("Keyword (Ctrl+F)"),
        );
        if !search.is_empty() && ui.button("Clear").clicked() {
            search.clear();
        }
    });
}

fn show_spreadsheet(
    ui: &mut egui::Ui,
    spreadsheet: &core::xlsx::Spreadsheet,
    state: &mut ViewerState,
) -> Option<ViewerAction> {
    if spreadsheet.sheets.is_empty() {
        ui.label("This workbook has no sheets.");
        return None;
    }
    ui.horizontal_wrapped(|ui| {
        for (index, sheet) in spreadsheet.sheets.iter().enumerate() {
            ui.selectable_value(&mut state.selected_sheet, index, &sheet.name);
        }
    });
    ui.separator();
    search_bar(ui, &mut state.search);
    let sheet_index = state.selected_sheet.min(spreadsheet.sheets.len() - 1);
    let sheet = &spreadsheet.sheets[sheet_index];
    let query = state.search.trim().to_lowercase();
    if !query.is_empty()
        && (state.filtered_sheet != Some(sheet_index) || state.filtered_query != query)
    {
        state.filtered_rows = sheet
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.iter().any(|cell| cell.to_lowercase().contains(&query)))
            .map(|(index, _)| index)
            .collect();
        state.filtered_sheet = Some(sheet_index);
        state.filtered_query = query.clone();
    }
    let row_count = if query.is_empty() {
        sheet.rows.len()
    } else {
        state.filtered_rows.len()
    };
    let mut export = None;
    ui.horizontal(|ui| {
        ui.label(format!(
            "{row_count} of {} rows, {} columns",
            sheet.rows.len(),
            sheet.column_count
        ));
        ui.separator();
        if ui.button("Export CSV").clicked() {
            export = Some(ViewerAction::ExportSheet(ExportFormat::Csv));
        }
        if ui.button("Export JSON").clicked() {
            export = Some(ViewerAction::ExportSheet(ExportFormat::Json));
        }
    });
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
                body.rows(24.0, row_count, |mut row| {
                    let index = if query.is_empty() {
                        row.index()
                    } else {
                        state.filtered_rows[row.index()]
                    };
                    for column in 0..columns {
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    sheet.rows[index]
                                        .get(column)
                                        .map(String::as_str)
                                        .unwrap_or(""),
                                )
                                .selectable(true),
                            );
                        });
                    }
                });
            });
    });
    export
}

fn show_document(ui: &mut egui::Ui, document: &core::docx::TextDocument, state: &mut ViewerState) {
    search_bar(ui, &mut state.search);
    let query = state.search.trim().to_lowercase();
    let visible = document
        .blocks
        .iter()
        .filter(|block| block_matches(block, &query))
        .count();
    if !query.is_empty() {
        ui.label(format!("{visible} matching blocks"));
    }
    egui::ScrollArea::vertical().show(ui, |ui| {
        for block in document
            .blocks
            .iter()
            .filter(|block| block_matches(block, &query))
        {
            match block {
                Block::Heading { level, text } => {
                    let size = (25.0 - 2.0 * (*level as f32 - 1.0)).max(16.0);
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).size(size).strong())
                            .selectable(true),
                    );
                    ui.add_space(6.0);
                }
                Block::Paragraph(text) => {
                    ui.add(egui::Label::new(text).selectable(true).wrap());
                    ui.add_space(8.0);
                }
                Block::Table(rows) => {
                    egui::Grid::new(ui.next_auto_id())
                        .striped(true)
                        .show(ui, |ui| {
                            for row in rows {
                                for cell in row {
                                    ui.add(egui::Label::new(cell).selectable(true));
                                }
                                ui.end_row();
                            }
                        });
                    ui.add_space(8.0);
                }
            }
        }
    });
}

fn block_matches(block: &Block, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    match block {
        Block::Heading { text, .. } | Block::Paragraph(text) => text.to_lowercase().contains(query),
        Block::Table(rows) => rows
            .iter()
            .flatten()
            .any(|cell| cell.to_lowercase().contains(query)),
    }
}

fn show_presentation(
    ui: &mut egui::Ui,
    presentation: &core::pptx::Presentation,
    state: &mut ViewerState,
) -> Option<ViewerAction> {
    if presentation.slides.is_empty() {
        ui.label("This presentation has no slides.");
        return None;
    }
    search_bar(ui, &mut state.search);
    let query = state.search.trim().to_lowercase();
    let matches: Vec<_> = presentation
        .slides
        .iter()
        .enumerate()
        .filter(|(_, slide)| {
            query.is_empty()
                || slide
                    .paragraphs
                    .iter()
                    .any(|text| text.to_lowercase().contains(&query))
        })
        .map(|(index, _)| index)
        .collect();
    ui.horizontal(|ui| {
        ui.label("Slide:");
        egui::ComboBox::from_id_salt("slide_selector")
            .selected_text(format!(
                "{} of {}",
                presentation.slides[state.selected_slide.min(presentation.slides.len() - 1)].number,
                presentation.slides.len()
            ))
            .show_ui(ui, |ui| {
                for (index, slide) in presentation.slides.iter().enumerate() {
                    ui.selectable_value(
                        &mut state.selected_slide,
                        index,
                        format!("Slide {}", slide.number),
                    );
                }
            });
        if ui
            .add_enabled(state.selected_slide > 0, egui::Button::new("Previous"))
            .clicked()
        {
            state.selected_slide -= 1;
        }
        if ui
            .add_enabled(
                state.selected_slide + 1 < presentation.slides.len(),
                egui::Button::new("Next"),
            )
            .clicked()
        {
            state.selected_slide += 1;
        }
        if !query.is_empty() {
            ui.label(format!("{} matching slides", matches.len()));
        }
    });
    if !query.is_empty() && !matches.contains(&state.selected_slide) {
        if let Some(&first) = matches.first() {
            state.selected_slide = first;
        }
    }
    if matches.is_empty() {
        ui.label("No matching slides.");
        return None;
    }
    let slide = &presentation.slides[state.selected_slide];
    let mut action = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.heading(format!("Slide {}", slide.number));
        for paragraph in &slide.paragraphs {
            ui.add(egui::Label::new(paragraph).selectable(true).wrap());
            ui.add_space(6.0);
        }
        for path in &slide.media_paths {
            if let Some(media) = presentation.media.iter().find(|media| &media.path == path) {
                ui.label(path.rsplit('/').next().unwrap_or(path));
                if is_previewable_image(path) {
                    ui.add(
                        egui::Image::from_bytes(media.preview_uri.clone(), media.bytes.clone())
                            .max_width(ui.available_width().min(640.0)),
                    );
                }
            }
        }
        ui.separator();
        ui.collapsing(
            format!("Embedded media ({})", presentation.media.len()),
            |ui| {
                for (index, media) in presentation.media.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(media.path.rsplit('/').next().unwrap_or(&media.path));
                        if ui.button("Save as...").clicked() {
                            action = Some(ViewerAction::SaveMedia(index));
                        }
                    });
                }
            },
        );
    });
    action
}

fn is_previewable_image(path: &str) -> bool {
    let extension = path.rsplit('.').next().unwrap_or("");
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
    )
}
