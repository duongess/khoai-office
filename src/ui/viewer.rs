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

const OFFICE_BASE_SCALE: f32 = 1.4;

pub struct ViewerState {
    pub selected_sheet: usize,
    pub zoom: f32,
    pub presenting: bool,
    selected_slide: usize,
    search: String,
    filtered_sheet: Option<usize>,
    filtered_query: String,
    filtered_rows: Vec<usize>,
}

impl Default for ViewerState {
    fn default() -> Self {
        Self {
            selected_sheet: 0,
            zoom: 1.0,
            presenting: false,
            selected_slide: 0,
            search: String::new(),
            filtered_sheet: None,
            filtered_query: String::new(),
            filtered_rows: Vec::new(),
        }
    }
}

impl ViewerState {
    pub fn adjust_zoom(&mut self, delta: f32) {
        self.zoom = (self.zoom + delta).clamp(0.5, 2.5);
    }

    pub fn presentation_key(&mut self, key: egui::Key, slide_count: usize) {
        match key {
            egui::Key::ArrowRight | egui::Key::Space => {
                self.selected_slide = (self.selected_slide + 1).min(slide_count.saturating_sub(1));
            }
            egui::Key::ArrowLeft => self.selected_slide = self.selected_slide.saturating_sub(1),
            egui::Key::Escape => self.presenting = false,
            _ => {}
        }
    }
}

pub enum ViewerAction {
    ExportSheet(ExportFormat),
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
    if !state.presenting {
        ui.horizontal(|ui| {
            ui.heading(
                path.file_name()
                    .map(|name| name.to_string_lossy())
                    .unwrap_or_else(|| path.to_string_lossy()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if matches!(document, Some(Document::Presentation(_)))
                    && ui.button("Present").clicked()
                {
                    state.presenting = true;
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                }
                if ui.small_button("+").clicked() {
                    state.adjust_zoom(0.1);
                }
                if ui
                    .small_button(format!("{}%", (state.zoom * 100.0).round()))
                    .clicked()
                {
                    state.zoom = 1.0;
                }
                if ui.small_button("-").clicked() {
                    state.adjust_zoom(-0.1);
                }
            });
        });
    }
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

fn cell_text(
    text: &str,
    style: &TextStyle,
    default_color: egui::Color32,
    zoom: f32,
) -> egui::RichText {
    let mut result =
        egui::RichText::new(text).color(style.color.map(color).unwrap_or(default_color));
    result = result.size(style.size.unwrap_or(14.0) * zoom);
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
    let mut overlay_widths = Vec::new();
    let mut overlay_heights = Vec::new();
    let mut vertical_offset = 0.0;
    ui.scope(|ui| {
        *ui.visuals_mut() = egui::Visuals::light();
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let header_height = 26.0 * state.zoom;
        let table_height = (height - header_height - 20.0).max(40.0);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), height),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.painter()
                    .rect_filled(ui.max_rect(), 0.0, egui::Color32::WHITE);
                let horizontal = egui::ScrollArea::horizontal()
                    .id_salt("sheet_horizontal")
                    .show(ui, |ui| {
                        let body_output = TableBuilder::new(ui)
                            .id_salt((sheet_index, (state.zoom * 10.0).round() as i32))
                            .striped(false)
                            .resizable(true)
                            .max_scroll_height(table_height)
                            .min_scrolled_height(table_height)
                            .auto_shrink([false, false])
                            .column(Column::initial(54.0 * state.zoom).resizable(false))
                            .columns(Column::initial(160.0 * state.zoom).resizable(true), columns)
                            .header(header_height, |mut header| {
                                header.col(|ui| {
                                    sheet_grid_fill(ui, sheet_header_fill());
                                    sheet_grid_border(ui, true, true);
                                    ui.strong("");
                                });
                                for column in 0..columns {
                                    header.col(|ui| {
                                        sheet_grid_fill(ui, sheet_header_fill());
                                        sheet_grid_border(ui, true, false);
                                        sheet_cell_label(
                                            ui,
                                            egui::RichText::new(column_label(column))
                                                .size(14.0 * state.zoom)
                                                .strong(),
                                            state.zoom,
                                        );
                                    });
                                }
                            })
                            .body(|body| {
                                let widths = body.widths().to_vec();
                                overlay_widths = widths.clone();
                                overlay_heights = (0..row_count)
                                    .map(|visible_index| {
                                        let index = if query.is_empty() {
                                            visible_index
                                        } else {
                                            state.filtered_rows[visible_index]
                                        };
                                        sheet_row_height(sheet, index, &widths, state.zoom)
                                    })
                                    .collect();
                                body.heterogeneous_rows(
                                    overlay_heights.iter().copied(),
                                    |mut row| {
                                        let index = if query.is_empty() {
                                            row.index()
                                        } else {
                                            state.filtered_rows[row.index()]
                                        };
                                        row.col(|ui| {
                                            sheet_grid_fill(ui, sheet_header_fill());
                                            sheet_grid_border(ui, false, true);
                                            sheet_cell_label(
                                                ui,
                                                egui::RichText::new((index + 1).to_string())
                                                    .size(14.0 * state.zoom)
                                                    .strong(),
                                                state.zoom,
                                            );
                                        });
                                        for column in 0..columns {
                                            row.col(|ui| {
                                                let style = sheet.styles.get(&(index, column));
                                                sheet_grid_fill(
                                                    ui,
                                                    style
                                                        .and_then(|style| style.bg_color)
                                                        .map(color)
                                                        .unwrap_or(egui::Color32::WHITE),
                                                );
                                                sheet_grid_border(ui, false, false);
                                                let text = sheet.rows[index]
                                                    .get(column)
                                                    .map(String::as_str)
                                                    .unwrap_or("");
                                                let default = egui::Color32::from_gray(30);
                                                let rich = style
                                                    .map(|style| {
                                                        cell_text(text, style, default, state.zoom)
                                                    })
                                                    .unwrap_or_else(|| {
                                                        egui::RichText::new(text)
                                                            .size(14.0 * state.zoom)
                                                            .color(default)
                                                    });
                                                sheet_cell_label(ui, rich, state.zoom);
                                            });
                                        }
                                    },
                                );
                            });
                        vertical_offset = body_output.state.offset.y;
                        ui.add_space(18.0);
                    });
                paint_sheet_frozen_headers(
                    ui,
                    horizontal.inner_rect,
                    horizontal.state.offset.x,
                    vertical_offset,
                    header_height,
                    table_height,
                    &overlay_widths,
                    &overlay_heights,
                    &state.filtered_rows,
                    query.is_empty(),
                    state.zoom,
                );
            },
        );
    });
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        for (index, sheet) in spreadsheet.sheets.iter().enumerate() {
            ui.selectable_value(&mut state.selected_sheet, index, &sheet.name);
        }
    });
    export
}

fn sheet_header_fill() -> egui::Color32 {
    egui::Color32::from_rgb(0xF0, 0xF2, 0xF5)
}

fn paint_sheet_frozen_headers(
    ui: &mut egui::Ui,
    viewport: egui::Rect,
    horizontal_offset: f32,
    vertical_offset: f32,
    header_height: f32,
    table_height: f32,
    widths: &[f32],
    heights: &[f32],
    filtered_rows: &[usize],
    unfiltered: bool,
    zoom: f32,
) {
    let Some(&row_width) = widths.first() else {
        return;
    };
    let header =
        egui::Rect::from_min_size(viewport.min, egui::vec2(viewport.width(), header_height));
    let body = egui::Rect::from_min_max(
        egui::pos2(viewport.left(), header.bottom()),
        egui::pos2(
            viewport.right(),
            (header.bottom() + table_height).min(viewport.bottom()),
        ),
    );
    let frozen = egui::Rect::from_min_max(
        viewport.min,
        egui::pos2(
            (viewport.left() + row_width).min(viewport.right()),
            body.bottom(),
        ),
    );
    let pixel = 1.0 / ui.ctx().pixels_per_point();
    let border = egui::Stroke::new(pixel, egui::Color32::from_rgb(0xD0, 0xD7, 0xDE));
    let align = |value: f32| (value / pixel).round() * pixel - pixel / 2.0;
    let painter = ui.painter_at(header);
    painter.rect_filled(header, 0.0, sheet_header_fill());
    let mut x = viewport.left() + row_width - horizontal_offset;
    for (column, &width) in widths.iter().enumerate().skip(1) {
        let rect = egui::Rect::from_min_size(
            egui::pos2(x, header.top()),
            egui::vec2(width, header_height),
        );
        let visible = rect.intersect(header).intersect(egui::Rect::from_min_max(
            egui::pos2(frozen.right(), header.top()),
            header.right_bottom(),
        ));
        if visible.is_positive() {
            sheet_header_text(&painter, rect.center(), &column_label(column - 1), zoom);
            painter.line_segment(
                [
                    egui::pos2(align(rect.right()), header.top()),
                    egui::pos2(align(rect.right()), header.bottom()),
                ],
                border,
            );
        }
        x += width;
    }
    painter.line_segment(
        [
            egui::pos2(header.left(), align(header.bottom())),
            egui::pos2(header.right(), align(header.bottom())),
        ],
        border,
    );

    let frozen_body = frozen.intersect(body);
    let pinned = ui.painter_at(frozen_body);
    pinned.rect_filled(frozen_body, 0.0, sheet_header_fill());
    let mut y = body.top() - vertical_offset;
    for (visible_index, &row_height) in heights.iter().enumerate() {
        let rect = egui::Rect::from_min_size(
            egui::pos2(frozen.left(), y),
            egui::vec2(frozen.width(), row_height),
        );
        if rect.bottom() >= body.top() && rect.top() <= body.bottom() {
            sheet_header_text(
                &pinned,
                rect.center(),
                &(if unfiltered {
                    visible_index
                } else {
                    filtered_rows[visible_index]
                } + 1)
                    .to_string(),
                zoom,
            );
            pinned.line_segment(
                [
                    egui::pos2(frozen.left(), align(rect.bottom())),
                    egui::pos2(frozen.right(), align(rect.bottom())),
                ],
                border,
            );
        }
        y += row_height;
        if y > body.bottom() {
            break;
        }
    }
    pinned.line_segment(
        [
            egui::pos2(align(frozen.right()), frozen_body.top()),
            egui::pos2(align(frozen.right()), frozen_body.bottom()),
        ],
        border,
    );
    let corner = frozen.intersect(header);
    let corner_painter = ui.painter_at(corner);
    corner_painter.rect_filled(corner, 0.0, sheet_header_fill());
    corner_painter.line_segment(
        [
            egui::pos2(frozen.left(), align(header.bottom())),
            egui::pos2(frozen.right(), align(header.bottom())),
        ],
        border,
    );
    corner_painter.line_segment(
        [
            egui::pos2(align(frozen.right()), corner.top()),
            egui::pos2(align(frozen.right()), corner.bottom()),
        ],
        border,
    );
}

fn sheet_header_text(painter: &egui::Painter, center: egui::Pos2, text: &str, zoom: f32) {
    let font = egui::FontId::proportional(14.0 * zoom);
    let color = egui::Color32::from_rgb(0x25, 0x2B, 0x32);
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        text,
        font.clone(),
        color,
    );
    painter.text(
        center + egui::vec2(0.6 / painter.ctx().pixels_per_point(), 0.0),
        egui::Align2::CENTER_CENTER,
        text,
        font,
        color,
    );
}

fn sheet_row_height(sheet: &core::xlsx::Sheet, row: usize, widths: &[f32], zoom: f32) -> f32 {
    let lines = sheet.rows[row]
        .iter()
        .enumerate()
        .map(|(column, text)| {
            let size = sheet
                .styles
                .get(&(row, column))
                .and_then(|style| style.size)
                .unwrap_or(14.0)
                * zoom;
            let width = widths.get(column + 1).copied().unwrap_or(160.0 * zoom);
            let chars_per_line = ((width - 14.0 * zoom) / (size * 0.55)).floor().max(1.0) as usize;
            let count = text
                .lines()
                .map(|line| line.chars().count().max(1).div_ceil(chars_per_line))
                .sum::<usize>();
            count.max(1) as f32 * size * 1.35 + 8.0 * zoom
        })
        .fold(26.0 * zoom, f32::max);
    lines
}

fn sheet_cell_label(ui: &mut egui::Ui, text: egui::RichText, zoom: f32) {
    let rect = ui.max_rect().shrink2(egui::vec2(6.0 * zoom, 4.0 * zoom));
    ui.allocate_new_ui(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
        |cell_ui| {
            cell_ui.set_clip_rect(rect);
            cell_ui.add(egui::Label::new(text).selectable(true).wrap());
        },
    );
}

fn sheet_grid_border(ui: &egui::Ui, top: bool, left: bool) {
    let rect = ui.max_rect();
    let pixel = 1.0 / ui.ctx().pixels_per_point();
    let stroke = egui::Stroke::new(pixel, egui::Color32::from_rgb(0xD0, 0xD7, 0xDE));
    let align = |value: f32| (value / pixel).round() * pixel - pixel / 2.0;
    ui.painter().line_segment(
        [
            egui::pos2(align(rect.right()), rect.top()),
            egui::pos2(align(rect.right()), rect.bottom()),
        ],
        stroke,
    );
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), align(rect.bottom())),
            egui::pos2(rect.right(), align(rect.bottom())),
        ],
        stroke,
    );
    if top {
        ui.painter().line_segment(
            [
                egui::pos2(rect.left(), align(rect.top())),
                egui::pos2(rect.right(), align(rect.top())),
            ],
            stroke,
        );
    }
    if left {
        ui.painter().line_segment(
            [
                egui::pos2(align(rect.left()), rect.top()),
                egui::pos2(align(rect.left()), rect.bottom()),
            ],
            stroke,
        );
    }
}

fn sheet_grid_fill(ui: &egui::Ui, fill: egui::Color32) {
    ui.painter().rect_filled(ui.max_rect(), 0.0, fill);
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
    zoom: f32,
) {
    let mut job = styled_job(&paragraph.runs, paragraph.align, size, text_color, heading);
    for section in &mut job.sections {
        section.format.font_id.size *= zoom;
    }
    let align = match paragraph.align {
        TextAlign::Center => egui::Align::Center,
        TextAlign::Right => egui::Align::Max,
        _ => egui::Align::Min,
    };
    ui.with_layout(egui::Layout::top_down(align), |ui| {
        ui.add(egui::Label::new(job).selectable(true).wrap().halign(align));
    });
}

fn show_cell_text(ui: &mut egui::Ui, cell: &StyledParagraph, zoom: f32) {
    let show_line = |ui: &mut egui::Ui, runs: Vec<TextRun>| {
        if runs.is_empty() {
            ui.add_space(12.0 * zoom);
            return;
        }
        let align = runs[0].style.align;
        show_paragraph(
            ui,
            &StyledParagraph { runs, align },
            12.0,
            egui::Color32::BLACK,
            false,
            zoom,
        );
    };
    let mut runs = Vec::new();
    for run in &cell.runs {
        for (index, text) in run.text.split('\n').enumerate() {
            if index > 0 {
                show_line(ui, std::mem::take(&mut runs));
            }
            if !text.is_empty() {
                runs.push(TextRun {
                    text: text.to_owned(),
                    style: run.style.clone(),
                });
            }
        }
    }
    if !cell.runs.is_empty() {
        show_line(ui, runs);
    }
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
    let pages = document_pages(document, &query);
    egui::ScrollArea::both().show_viewport(ui, |ui, viewport| {
        let zoom = state.zoom * OFFICE_BASE_SCALE;
        let width = 780.0 * zoom;
        let margin = (28.0 * zoom).round() as i8;
        let left = (viewport.width() - width).max(0.0) / 2.0;
        ui.set_min_width(viewport.width().max(width));
        for page in pages {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(left);
                egui::Frame::new()
                    .fill(egui::Color32::WHITE)
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_gray(205)))
                    .inner_margin(egui::Margin::same(margin))
                    .show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(width - 2.0 * f32::from(margin) - 2.0);
                            ui.set_min_height(1000.0 * zoom - 56.0 * zoom);
                            for index in page {
                                render_docx_block(ui, &document.styled_blocks[index], zoom);
                            }
                        });
                    });
            });
            ui.add_space(24.0 * zoom);
        }
    });
}

fn document_pages(document: &core::docx::TextDocument, query: &str) -> Vec<Vec<usize>> {
    let explicit = document
        .styled_blocks
        .iter()
        .any(|block| matches!(block, StyledBlock::PageBreak));
    let mut pages = vec![Vec::new()];
    let mut height = 0.0;
    for (index, (plain, styled)) in document
        .blocks
        .iter()
        .zip(&document.styled_blocks)
        .enumerate()
    {
        if matches!(styled, StyledBlock::PageBreak) {
            pages.push(Vec::new());
            height = 0.0;
            continue;
        }
        if !block_matches(plain, query) {
            continue;
        }
        let estimate = match plain {
            Block::Heading { level, text } => {
                let size = (25.0 - 2.0 * (*level as f32 - 1.0)).max(16.0);
                size * 1.5 + text.len() as f32 / 38.0 * size
            }
            Block::Paragraph(text) => 26.0 + text.len() as f32 / 85.0 * 17.0,
            Block::Table(rows) => 20.0 + rows.len() as f32 * 28.0,
        };
        if !explicit && height + estimate > 940.0 && !pages.last().unwrap().is_empty() {
            pages.push(Vec::new());
            height = 0.0;
        }
        pages.last_mut().unwrap().push(index);
        height += estimate;
    }
    pages
}

fn render_docx_block(ui: &mut egui::Ui, styled: &StyledBlock, zoom: f32) {
    match styled {
        StyledBlock::PageBreak => {}
        StyledBlock::Heading { level, paragraph } => {
            let size = (25.0 - 2.0 * (*level as f32 - 1.0)).max(16.0);
            show_paragraph(ui, paragraph, size, egui::Color32::BLACK, true, zoom);
            ui.add_space(8.0 * zoom);
        }
        StyledBlock::Paragraph(paragraph) => {
            show_paragraph(ui, paragraph, 12.0, egui::Color32::BLACK, false, zoom);
            ui.add_space(10.0 * zoom);
        }
        StyledBlock::List(paragraph) => {
            ui.horizontal_top(|ui| {
                ui.add_space(18.0 * zoom);
                show_paragraph(ui, paragraph, 12.0, egui::Color32::BLACK, false, zoom);
            });
            ui.add_space(8.0 * zoom);
        }
        StyledBlock::Table(rows) => {
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            if columns > 0 {
                let width = ui.available_width();
                let column_width = width / columns as f32;
                let padding = 8.0 * zoom;
                let pixel = 1.0 / ui.ctx().pixels_per_point();
                let stroke = egui::Stroke::new(pixel, egui::Color32::from_rgb(0xD0, 0xD7, 0xDE));
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    for (row_index, row) in rows.iter().enumerate() {
                        let response = ui
                            .horizontal_top(|ui| {
                                for column in 0..columns {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(column_width, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |cell_ui| {
                                            cell_ui.set_width(column_width);
                                            cell_ui.add_space(padding);
                                            cell_ui.horizontal(|line_ui| {
                                                line_ui.add_space(padding);
                                                line_ui.allocate_ui_with_layout(
                                                    egui::vec2(
                                                        (column_width - 2.0 * padding).max(1.0),
                                                        0.0,
                                                    ),
                                                    egui::Layout::top_down(egui::Align::Min),
                                                    |text_ui| {
                                                        text_ui.set_width(
                                                            (column_width - 2.0 * padding).max(1.0),
                                                        );
                                                        text_ui.spacing_mut().item_spacing.y = 0.0;
                                                        if let Some(cell) = row.get(column) {
                                                            show_cell_text(text_ui, cell, zoom);
                                                        }
                                                    },
                                                );
                                            });
                                            cell_ui.add_space(padding);
                                        },
                                    );
                                }
                            })
                            .response;
                        let rect = response.rect;
                        let align = |value: f32| (value / pixel).round() * pixel - pixel / 2.0;
                        if row_index == 0 {
                            ui.painter().line_segment(
                                [
                                    egui::pos2(rect.left(), align(rect.top())),
                                    egui::pos2(rect.right(), align(rect.top())),
                                ],
                                stroke,
                            );
                        }
                        ui.painter().line_segment(
                            [
                                egui::pos2(rect.left(), align(rect.bottom())),
                                egui::pos2(rect.right(), align(rect.bottom())),
                            ],
                            stroke,
                        );
                        for column in 0..=columns {
                            let x = align(rect.left() + column as f32 * column_width);
                            ui.painter().line_segment(
                                [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                                stroke,
                            );
                        }
                    }
                });
            }
            ui.add_space(10.0 * zoom);
        }
    }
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

fn slide_shape_rect(
    canvas: egui::Rect,
    slide_size: core::pptx::SlideSize,
    bounds: core::pptx::ShapeBounds,
) -> Option<egui::Rect> {
    if slide_size.cx <= 0 || slide_size.cy <= 0 || bounds.cx <= 0 || bounds.cy <= 0 {
        return None;
    }
    let x = canvas.left() + canvas.width() * bounds.x as f32 / slide_size.cx as f32;
    let y = canvas.top() + canvas.height() * bounds.y as f32 / slide_size.cy as f32;
    let width = canvas.width() * bounds.cx as f32 / slide_size.cx as f32;
    let height = canvas.height() * bounds.cy as f32 / slide_size.cy as f32;
    Some(egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(width, height)).intersect(canvas))
}

fn paint_preset_shape(
    painter: &egui::Painter,
    rect: egui::Rect,
    shape: &core::pptx::SlideShape,
    scale: f32,
) {
    let Some(preset) = shape.preset.as_deref() else {
        return;
    };
    let fill = shape.fill.map(color).unwrap_or(egui::Color32::TRANSPARENT);
    let stroke = shape.outline.map_or(egui::Stroke::NONE, |outline| {
        egui::Stroke::new(
            (outline.width as f32 / 12_700.0 * scale).max(0.5),
            color(outline.color),
        )
    });
    match preset {
        "ellipse" | "diamond" | "triangle" => {
            let center = rect.center();
            let points = match preset {
                "diamond" => vec![
                    egui::pos2(center.x, rect.top()),
                    egui::pos2(rect.right(), center.y),
                    egui::pos2(center.x, rect.bottom()),
                    egui::pos2(rect.left(), center.y),
                ],
                "triangle" => vec![
                    egui::pos2(center.x, rect.top()),
                    egui::pos2(rect.right(), rect.bottom()),
                    egui::pos2(rect.left(), rect.bottom()),
                ],
                _ => (0..40)
                    .map(|index| {
                        let angle = index as f32 * std::f32::consts::TAU / 40.0;
                        egui::pos2(
                            center.x + rect.width() * 0.5 * angle.cos(),
                            center.y + rect.height() * 0.5 * angle.sin(),
                        )
                    })
                    .collect(),
            };
            painter.add(egui::Shape::convex_polygon(points, fill, stroke));
        }
        "roundRect" => {
            let radius = rect.width().min(rect.height()) * 0.12;
            painter.rect_filled(rect, radius, fill);
            if stroke != egui::Stroke::NONE {
                painter.rect_stroke(rect, radius, stroke, egui::StrokeKind::Inside);
            }
        }
        _ => {
            painter.rect_filled(rect, 0.0, fill);
            if stroke != egui::Stroke::NONE {
                painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Inside);
            }
        }
    }
}

fn show_slide_media(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    path: &str,
    media: Option<&core::pptx::MediaFile>,
) {
    if let Some(media) = media.filter(|_| is_previewable_image(path)) {
        ui.put(
            rect,
            egui::Image::from_bytes(media.preview_uri.clone(), media.bytes.clone())
                .fit_to_exact_size(rect.size()),
        );
    } else {
        ui.painter()
            .rect_filled(rect, 0.0, egui::Color32::from_gray(235));
        ui.put(
            rect,
            egui::Label::new(path.rsplit('/').next().unwrap_or(path)),
        );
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
    state.selected_slide = state.selected_slide.min(presentation.slides.len() - 1);
    if state.presenting {
        let available = ui.available_size();
        let width = available.x.min(available.y * 16.0 / 9.0).max(1.0);
        let canvas = egui::Rect::from_center_size(
            ui.max_rect().center(),
            egui::vec2(width, width * 9.0 / 16.0),
        );
        render_slide(
            ui,
            presentation,
            &presentation.slides[state.selected_slide],
            canvas,
        );
        let click = ui.ctx().input(|input| {
            if input
                .pointer
                .interact_pos()
                .is_some_and(|pos| canvas.contains(pos))
            {
                if input.pointer.button_clicked(egui::PointerButton::Primary) {
                    return Some(egui::PointerButton::Primary);
                }
                if input.pointer.button_clicked(egui::PointerButton::Secondary) {
                    return Some(egui::PointerButton::Secondary);
                }
            }
            None
        });
        match click {
            Some(egui::PointerButton::Primary) => {
                state.selected_slide =
                    (state.selected_slide + 1).min(presentation.slides.len() - 1);
            }
            Some(egui::PointerButton::Secondary) => {
                state.selected_slide = state.selected_slide.saturating_sub(1);
            }
            _ => {}
        }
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
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(200.0);
            ui.strong("Slides");
            egui::ScrollArea::vertical()
                .id_salt("slide_sidebar")
                .show(ui, |ui| {
                    for (index, slide) in presentation.slides.iter().enumerate() {
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(184.0, 124.0), egui::Sense::click());
                        let thumb = egui::Rect::from_min_size(
                            rect.min + egui::vec2(4.0, 4.0),
                            egui::vec2(176.0, 99.0),
                        );
                        paint_thumbnail(ui, presentation, slide, thumb);
                        ui.painter().text(
                            egui::pos2(rect.center().x, thumb.bottom() + 7.0),
                            egui::Align2::CENTER_TOP,
                            slide.number.to_string(),
                            egui::FontId::proportional(10.0),
                            egui::Color32::from_gray(90),
                        );
                        if state.selected_slide == index {
                            ui.painter().rect_stroke(
                                thumb.expand(2.0),
                                1.0,
                                egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(62, 120, 211)),
                                egui::StrokeKind::Outside,
                            );
                        }
                        if response.clicked() {
                            state.selected_slide = index;
                        }
                        ui.add_space(8.0);
                    }
                });
        });
        ui.separator();
        egui::ScrollArea::both()
            .id_salt("slide_canvas")
            .show(ui, |ui| {
                let available = ui.available_size();
                let fit = (available.x - 16.0)
                    .min((available.y - 16.0) * 16.0 / 9.0)
                    .min(960.0)
                    .max(240.0);
                let width = fit * state.zoom * OFFICE_BASE_SCALE;
                let height = width * 9.0 / 16.0;
                let content_size = egui::vec2(available.x.max(width), available.y.max(height));
                let (content, _) = ui.allocate_exact_size(content_size, egui::Sense::hover());
                let canvas =
                    egui::Rect::from_center_size(content.center(), egui::vec2(width, height));
                render_slide(
                    ui,
                    presentation,
                    &presentation.slides[state.selected_slide],
                    canvas,
                );
            });
    });
    None
}

fn paint_thumbnail(
    ui: &egui::Ui,
    presentation: &core::pptx::Presentation,
    slide: &core::pptx::Slide,
    canvas: egui::Rect,
) {
    let painter = ui.painter().with_clip_rect(canvas);
    painter.rect_filled(canvas, 0.0, egui::Color32::WHITE);
    painter.rect_stroke(
        canvas,
        0.0,
        egui::Stroke::new(1.0_f32, egui::Color32::from_gray(190)),
        egui::StrokeKind::Inside,
    );
    let mut fallback_y = canvas.top() + 4.0;
    if slide.shapes.is_empty() {
        for text in &slide.paragraphs {
            painter.text(
                egui::pos2(canvas.left() + 4.0, fallback_y),
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::proportional(7.0),
                egui::Color32::BLACK,
            );
            fallback_y += 10.0;
        }
    }
    let mut positioned = Vec::with_capacity(slide.shapes.len());
    for shape in &slide.shapes {
        let rect = shape
            .bounds
            .and_then(|bounds| slide_shape_rect(canvas, presentation.slide_size, bounds))
            .unwrap_or_else(|| {
                let rect = egui::Rect::from_min_size(
                    egui::pos2(canvas.left() + 4.0, fallback_y),
                    egui::vec2(canvas.width() - 8.0, 16.0),
                );
                fallback_y += 18.0;
                rect
            });
        positioned.push((rect, shape));
    }
    for (rect, shape) in &positioned {
        if shape.media_path.is_some() {
            painter.rect_filled(*rect, 0.0, egui::Color32::from_gray(229));
            painter.rect_stroke(
                *rect,
                0.0,
                egui::Stroke::new(1.0_f32, egui::Color32::from_gray(180)),
                egui::StrokeKind::Inside,
            );
        }
    }
    for (rect, shape) in &positioned {
        paint_preset_shape(&painter, *rect, shape, canvas.width() / 960.0);
    }
    for (rect, shape) in positioned {
        for (index, runs) in shape.paragraphs.iter().enumerate() {
            let text: String = runs.iter().map(|run| run.text.as_str()).collect();
            painter.text(
                egui::pos2(rect.left() + 2.0, rect.top() + index as f32 * 9.0),
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::proportional(7.0),
                egui::Color32::BLACK,
            );
        }
    }
}

fn render_slide(
    ui: &mut egui::Ui,
    presentation: &core::pptx::Presentation,
    slide: &core::pptx::Slide,
    canvas: egui::Rect,
) {
    ui.painter().rect_filled(canvas, 0.0, egui::Color32::WHITE);
    ui.painter().rect_stroke(
        canvas,
        0.0,
        egui::Stroke::new(1.0_f32, egui::Color32::from_gray(180)),
        egui::StrokeKind::Inside,
    );
    let slide_width_pt = presentation.slide_size.cx.max(1) as f32 / 12_700.0;
    let scale = canvas.width() / slide_width_pt;
    let mut fallback_y = canvas.top() + 18.0 * scale;
    let mut positioned = Vec::with_capacity(slide.shapes.len());
    for (index, shape) in slide.shapes.iter().enumerate() {
        let fallback_height = if shape.media_path.is_some() {
            160.0 * scale
        } else {
            (shape.paragraphs.len().max(1) as f32 * 36.0 * scale).max(24.0 * scale)
        };
        let rect = shape
            .bounds
            .and_then(|bounds| slide_shape_rect(canvas, presentation.slide_size, bounds))
            .unwrap_or_else(|| {
                let rect = egui::Rect::from_min_size(
                    egui::pos2(canvas.left(), fallback_y),
                    egui::vec2(canvas.width(), fallback_height),
                )
                .intersect(canvas);
                fallback_y += fallback_height + 8.0 * scale;
                rect
            });
        if rect.width() <= 2.0 || rect.height() <= 2.0 {
            continue;
        }
        positioned.push((index, rect, shape));
    }
    let mut images: Vec<_> = positioned
        .iter()
        .filter_map(|(_, rect, shape)| shape.media_path.as_deref().map(|path| (*rect, path)))
        .collect();
    for path in slide.media_paths.iter().filter(|path| {
        !slide
            .shapes
            .iter()
            .any(|shape| shape.media_path.as_ref() == Some(*path))
    }) {
        let rect = egui::Rect::from_min_size(
            egui::pos2(canvas.left(), fallback_y),
            egui::vec2(canvas.width(), 160.0 * scale),
        )
        .intersect(canvas);
        fallback_y = rect.bottom() + 8.0 * scale;
        if rect.width() > 2.0 && rect.height() > 2.0 {
            images.push((rect, path));
        }
    }
    images.sort_by(|(a, _), (b, _)| b.area().total_cmp(&a.area()));
    for (rect, path) in images {
        show_slide_media(
            ui,
            rect,
            path,
            presentation.media.iter().find(|media| media.path == path),
        );
    }
    let shape_painter = ui.painter().with_clip_rect(canvas);
    for (_, rect, shape) in &positioned {
        paint_preset_shape(&shape_painter, *rect, shape, scale);
    }
    let mut text_layer = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("slide_text_layer")
            .max_rect(canvas),
    );
    text_layer.set_clip_rect(canvas);
    if slide.shapes.is_empty() {
        let rect = canvas.shrink(18.0 * scale);
        text_layer.allocate_new_ui(
            egui::UiBuilder::new()
                .id_salt("slide_text")
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::LEFT)),
            |text_ui| {
                text_ui.set_clip_rect(rect);
                for runs in &slide.styled_paragraphs {
                    let mut job =
                        styled_job(runs, TextAlign::Left, 24.0, egui::Color32::BLACK, false);
                    for section in &mut job.sections {
                        section.format.font_id.size *= scale;
                    }
                    text_ui.add(egui::Label::new(job).selectable(true).wrap());
                }
            },
        );
    }
    for (index, rect, shape) in positioned {
        if shape.paragraphs.is_empty() {
            continue;
        }
        let text_rect = rect.shrink2(egui::vec2(
            (4.0 * scale).min(rect.width() / 4.0),
            (2.0 * scale).min(rect.height() / 4.0),
        ));
        text_layer.allocate_new_ui(
            egui::UiBuilder::new()
                .id_salt(index)
                .max_rect(text_rect)
                .layout(egui::Layout::top_down(egui::Align::LEFT)),
            |shape_ui| {
                shape_ui.set_clip_rect(rect.intersect(canvas));
                shape_ui.set_width(text_rect.width());
                for runs in &shape.paragraphs {
                    let mut job =
                        styled_job(runs, TextAlign::Left, 24.0, egui::Color32::BLACK, false);
                    for section in &mut job.sections {
                        section.format.font_id.size *= scale;
                    }
                    shape_ui.add(egui::Label::new(job).selectable(true).wrap());
                }
            },
        );
    }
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
    fn zoom_and_page_boundaries() {
        let mut state = ViewerState::default();
        assert_eq!(state.zoom, 1.0);
        state.adjust_zoom(-10.0);
        assert_eq!(state.zoom, 0.5);
        state.adjust_zoom(10.0);
        assert_eq!(state.zoom, 2.5);
        let document = core::docx::TextDocument {
            blocks: vec![
                Block::Paragraph("A".into()),
                Block::Paragraph(String::new()),
                Block::Paragraph("B".into()),
            ],
            styled_blocks: vec![
                StyledBlock::Paragraph(StyledParagraph {
                    runs: Vec::new(),
                    align: TextAlign::Left,
                }),
                StyledBlock::PageBreak,
                StyledBlock::Paragraph(StyledParagraph {
                    runs: Vec::new(),
                    align: TextAlign::Left,
                }),
            ],
        };
        assert_eq!(document_pages(&document, "").len(), 2);
    }
    #[test]
    fn spreadsheet_headers_follow_excel_letters() {
        assert_eq!(column_label(0), "A");
        assert_eq!(column_label(25), "Z");
        assert_eq!(column_label(26), "AA");
        assert_eq!(column_label(701), "ZZ");
    }

    #[test]
    fn spreadsheet_rows_expand_for_multiline_and_wrapped_cells() {
        let sheet = core::xlsx::Sheet {
            name: "Sheet".into(),
            rows: vec![
                vec!["one".into()],
                vec!["one\ntwo\nthree".into()],
                vec!["a long value that wraps".into()],
            ],
            column_count: 1,
            styles: Default::default(),
        };
        let wide = [54.0, 160.0];
        let narrow = [54.0, 50.0];
        assert!(sheet_row_height(&sheet, 1, &wide, 1.0) > sheet_row_height(&sheet, 0, &wide, 1.0));
        assert!(
            sheet_row_height(&sheet, 2, &narrow, 1.0) > sheet_row_height(&sheet, 2, &wide, 1.0)
        );
    }

    #[test]
    fn slide_shape_uses_both_slide_axes() {
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 540.0));
        let rect = slide_shape_rect(
            canvas,
            core::pptx::SlideSize {
                cx: 12_192_000,
                cy: 6_858_000,
            },
            core::pptx::ShapeBounds {
                x: 3_048_000,
                y: 1_714_500,
                cx: 6_096_000,
                cy: 3_429_000,
            },
        )
        .unwrap();
        assert_eq!(rect.min, egui::pos2(240.0, 135.0));
        assert_eq!(rect.size(), egui::vec2(480.0, 270.0));
    }
}
