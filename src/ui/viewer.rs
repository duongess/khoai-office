use crate::core::{
    self,
    docx::{Block, StyledBlock, StyledParagraph},
    style::{font_family, TextAlign, TextRun, TextStyle},
    xlsx::ExportFormat,
    Document,
};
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

fn column_label(mut index: usize) -> String {
    let mut label = String::new();
    loop {
        label.insert(0, (b'A' + (index % 26) as u8) as char);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    label
}

fn color(value: [u8; 3]) -> egui::Color32 {
    egui::Color32::from_rgb(value[0], value[1], value[2])
}

fn cell_text(text: &str, style: &TextStyle, default_color: egui::Color32) -> egui::RichText {
    let mut result =
        egui::RichText::new(text).color(style.color.map(color).unwrap_or(default_color));
    if let Some(size) = style.size {
        result = result.size(size);
    }
    if style.bold {
        result = result.strong();
    }
    if style.italic {
        result = result.italics();
    }
    if style.underline {
        result = result.underline();
    }
    if style.font_family.is_some() {
        result = result.family(font_family(style));
    }
    result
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
    let height = (ui.available_height() - 44.0).max(120.0);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("sheet_horizontal")
                .show(ui, |ui| {
                    TableBuilder::new(ui)
                        .striped(true)
                        .resizable(true)
                        .max_scroll_height(height)
                        .min_scrolled_height(height)
                        .auto_shrink([false, false])
                        .column(Column::initial(54.0).resizable(false))
                        .columns(Column::initial(160.0).resizable(true), columns)
                        .header(26.0, |mut header| {
                            header.col(|ui| {
                                ui.strong("");
                            });
                            for column in 0..columns {
                                header.col(|ui| {
                                    ui.strong(column_label(column));
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(26.0, row_count, |mut row| {
                                let index = if query.is_empty() {
                                    row.index()
                                } else {
                                    state.filtered_rows[row.index()]
                                };
                                row.col(|ui| {
                                    ui.strong((index + 1).to_string());
                                });
                                for column in 0..columns {
                                    row.col(|ui| {
                                        let style = sheet.styles.get(&(index, column));
                                        if let Some(fill) = style.and_then(|style| style.bg_color) {
                                            ui.painter().rect_filled(
                                                ui.max_rect(),
                                                0.0,
                                                color(fill),
                                            );
                                        }
                                        let text = sheet.rows[index]
                                            .get(column)
                                            .map(String::as_str)
                                            .unwrap_or("");
                                        let default = ui.visuals().text_color();
                                        let rich = style
                                            .map(|style| cell_text(text, style, default))
                                            .unwrap_or_else(|| egui::RichText::new(text));
                                        ui.add(egui::Label::new(rich).selectable(true));
                                    });
                                }
                            });
                        });
                });
        },
    );
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        for (index, sheet) in spreadsheet.sheets.iter().enumerate() {
            ui.selectable_value(&mut state.selected_sheet, index, &sheet.name);
        }
    });
    export
}

fn styled_job(
    runs: &[TextRun],
    align: TextAlign,
    default_size: f32,
    default_color: egui::Color32,
    heading: bool,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.halign = match align {
        TextAlign::Center => egui::Align::Center,
        TextAlign::Right => egui::Align::RIGHT,
        _ => egui::Align::LEFT,
    };
    job.justify = align == TextAlign::Justify;
    for run in runs {
        let foreground = run.style.color.map(color).unwrap_or(default_color);
        let mut style = run.style.clone();
        style.bold |= heading;
        let format = egui::TextFormat {
            font_id: egui::FontId::new(
                style.size.unwrap_or(default_size).clamp(6.0, 96.0),
                font_family(&style),
            ),
            color: foreground,
            background: run
                .style
                .bg_color
                .map(color)
                .unwrap_or(egui::Color32::TRANSPARENT),
            underline: if run.style.underline {
                egui::Stroke::new(1.0_f32, foreground)
            } else {
                egui::Stroke::NONE
            },
            ..Default::default()
        };
        job.append(&run.text, 0.0, format);
    }
    job
}

fn show_paragraph(
    ui: &mut egui::Ui,
    paragraph: &StyledParagraph,
    size: f32,
    text_color: egui::Color32,
    heading: bool,
) {
    let job = styled_job(&paragraph.runs, paragraph.align, size, text_color, heading);
    ui.add(egui::Label::new(job).selectable(true).wrap());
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
        ui.vertical_centered(|ui| {
            let width = ui.available_width().min(780.0);
            egui::Frame::new()
                .fill(egui::Color32::WHITE)
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_gray(210)))
                .inner_margin(egui::Margin::same(28))
                .show(ui, |ui| {
                    ui.set_width((width - 56.0).max(120.0));
                    ui.set_min_height(1000.0);
                    for (block, styled) in document.blocks.iter().zip(&document.styled_blocks) {
                        if !block_matches(block, &query) {
                            continue;
                        }
                        match styled {
                            StyledBlock::Heading { level, paragraph } => {
                                let level = match block {
                                    Block::Heading { level, .. } => *level,
                                    _ => *level,
                                };
                                let size = (25.0 - 2.0 * (level as f32 - 1.0)).max(16.0);
                                show_paragraph(ui, paragraph, size, egui::Color32::BLACK, true);
                                ui.add_space(8.0);
                            }
                            StyledBlock::Paragraph(paragraph) => {
                                show_paragraph(ui, paragraph, 12.0, egui::Color32::BLACK, false);
                                ui.add_space(10.0);
                            }
                            StyledBlock::List(paragraph) => {
                                ui.indent(ui.next_auto_id(), |ui| {
                                    show_paragraph(
                                        ui,
                                        paragraph,
                                        12.0,
                                        egui::Color32::BLACK,
                                        false,
                                    );
                                });
                                ui.add_space(8.0);
                            }
                            StyledBlock::Table(rows) => {
                                egui::Grid::new(ui.next_auto_id())
                                    .striped(true)
                                    .show(ui, |ui| {
                                        for row in rows {
                                            for cell in row {
                                                show_paragraph(
                                                    ui,
                                                    cell,
                                                    12.0,
                                                    egui::Color32::BLACK,
                                                    false,
                                                );
                                            }
                                            ui.end_row();
                                        }
                                    });
                                ui.add_space(10.0);
                            }
                        }
                    }
                });
        });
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
    if !query.is_empty() {
        ui.label(format!("{} matching slides", matches.len()));
        if !matches.contains(&state.selected_slide) {
            if let Some(&first) = matches.first() {
                state.selected_slide = first;
            }
        }
    }
    if matches.is_empty() {
        ui.label("No matching slides.");
        return None;
    }
    state.selected_slide = state.selected_slide.min(presentation.slides.len() - 1);
    let mut action = None;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(142.0);
            ui.strong("Slides");
            egui::ScrollArea::vertical()
                .id_salt("slide_sidebar")
                .show(ui, |ui| {
                    for (index, slide) in presentation.slides.iter().enumerate() {
                        ui.selectable_value(
                            &mut state.selected_slide,
                            index,
                            format!("Slide {}", slide.number),
                        );
                    }
                });
        });
        ui.separator();
        egui::ScrollArea::both()
            .id_salt("slide_canvas")
            .show(ui, |ui| {
                let slide = &presentation.slides[state.selected_slide];
                let width = ui.available_width().min(960.0).max(360.0);
                let height = width * 9.0 / 16.0;
                egui::Frame::new()
                    .fill(egui::Color32::WHITE)
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_gray(180)))
                    .inner_margin(egui::Margin::same(24))
                    .show(ui, |ui| {
                        ui.set_min_size(egui::vec2(width - 48.0, height - 48.0));
                        ui.set_max_width(width - 48.0);
                        for runs in &slide.styled_paragraphs {
                            let job = styled_job(
                                runs,
                                TextAlign::Left,
                                24.0,
                                egui::Color32::BLACK,
                                false,
                            );
                            ui.add(egui::Label::new(job).selectable(true).wrap());
                            ui.add_space(10.0);
                        }
                        for path in &slide.media_paths {
                            if let Some(media) =
                                presentation.media.iter().find(|media| &media.path == path)
                            {
                                ui.label(path.rsplit('/').next().unwrap_or(path));
                                if is_previewable_image(path) {
                                    ui.add(
                                        egui::Image::from_bytes(
                                            media.preview_uri.clone(),
                                            media.bytes.clone(),
                                        )
                                        .max_width((width - 48.0).min(640.0)),
                                    );
                                }
                            }
                        }
                    });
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spreadsheet_headers_follow_excel_letters() {
        assert_eq!(column_label(0), "A");
        assert_eq!(column_label(25), "Z");
        assert_eq!(column_label(26), "AA");
        assert_eq!(column_label(701), "ZZ");
    }
}
