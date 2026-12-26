use crate::core::{self, cloud, xlsx::ExportFormat, Document};
use crate::ui;
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(PartialEq)]
enum Tab {
    Viewer,
    Tools,
    Settings,
}

enum TaskResult {
    Picked(Option<PathBuf>),
    Loaded {
        id: u64,
        path: PathBuf,
        result: Result<Document, String>,
    },
    Action {
        success: &'static str,
        result: Result<(), String>,
    },
    Exported(Result<Option<PathBuf>, String>),
}

pub struct OfficeApp {
    ctx: egui::Context,
    sender: Sender<TaskResult>,
    receiver: Receiver<TaskResult>,
    current_file: Option<PathBuf>,
    document: Option<Document>,
    viewer: ui::viewer::ViewerState,
    tab: Tab,
    status: String,
    loading: bool,
    choosing_file: bool,
    cloud_dialog: bool,
    load_id: u64,
}

impl OfficeApp {
    pub fn new(ctx: egui::Context, initial_file: Option<PathBuf>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut app = Self {
            ctx,
            sender,
            receiver,
            current_file: None,
            document: None,
            viewer: ui::viewer::ViewerState::default(),
            tab: Tab::Viewer,
            status: "Ready".into(),
            loading: false,
            choosing_file: false,
            cloud_dialog: false,
            load_id: 0,
        };
        if let Some(path) = initial_file {
            app.load_file(path);
        }
        app
    }

    fn load_file(&mut self, path: PathBuf) {
        self.current_file = Some(path.clone());
        self.document = None;
        self.viewer = ui::viewer::ViewerState::default();
        self.tab = Tab::Viewer;
        self.loading = true;
        self.load_id = self.load_id.wrapping_add(1);
        let id = self.load_id;
        self.status = format!("Loading {}", path.display());
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = core::load(&path);
            let _ = sender.send(TaskResult::Loaded { id, path, result });
            ctx.request_repaint();
        });
    }

    fn pick_file(&mut self) {
        self.choosing_file = true;
        self.status = "Choose a file to open".into();
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let path = rfd::FileDialog::new()
                .add_filter(
                    "Office documents",
                    &["xlsx", "xls", "ods", "csv", "docx", "pptx"],
                )
                .pick_file();
            let _ = sender.send(TaskResult::Picked(path));
            ctx.request_repaint();
        });
    }

    fn spawn_action(
        &mut self,
        success: &'static str,
        action: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        self.status = "Opening...".into();
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = action();
            let _ = sender.send(TaskResult::Action { success, result });
            ctx.request_repaint();
        });
    }

    fn export_selected_sheet(&mut self, format: ExportFormat) {
        let (Some(path), Some(Document::Spreadsheet(workbook))) =
            (&self.current_file, &self.document)
        else {
            return;
        };
        let Some(sheet) = workbook.sheets.get(self.viewer.selected_sheet).cloned() else {
            return;
        };
        let input_path = path.clone();
        let file_name = format!(
            "{}.{}",
            path.file_stem().unwrap_or_default().to_string_lossy(),
            format.extension()
        );
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        self.status = format!(
            "Choose a {} export path",
            format.extension().to_ascii_uppercase()
        );
        std::thread::spawn(move || {
            let selected = rfd::FileDialog::new()
                .add_filter(
                    format.extension().to_ascii_uppercase(),
                    &[format.extension()],
                )
                .set_file_name(file_name)
                .save_file();
            let result = selected
                .map(|mut output| {
                    if output.extension().is_none() {
                        output.set_extension(format.extension());
                    }
                    if !output
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case(format.extension()))
                    {
                        return Err(format!("Choose a .{} file", format.extension()));
                    }
                    core::xlsx::export_sheet(&sheet, &input_path, &output, format)?;
                    Ok(output)
                })
                .transpose();
            let _ = sender.send(TaskResult::Exported(result));
            ctx.request_repaint();
        });
    }

    fn save_media(&mut self, index: usize) {
        let Some(Document::Presentation(presentation)) = &self.document else {
            return;
        };
        let Some(media) = presentation.media.get(index).cloned() else {
            return;
        };
        let file_name = media.path.rsplit('/').next().unwrap_or("media").to_owned();
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        self.status = "Choose a path for the embedded file".into();
        std::thread::spawn(move || {
            let result = rfd::FileDialog::new()
                .set_file_name(file_name)
                .save_file()
                .map(|output| {
                    core::pptx::export_media(&media, &output)?;
                    Ok(output)
                })
                .transpose();
            let _ = sender.send(TaskResult::Exported(result));
            ctx.request_repaint();
        });
    }

    fn poll_tasks(&mut self) {
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                TaskResult::Picked(path) => {
                    self.choosing_file = false;
                    if let Some(path) = path {
                        self.load_file(path);
                    } else {
                        self.status = "File selection canceled".into();
                    }
                }
                TaskResult::Loaded { id, path, result } => {
                    // Ignore an older load that finished after a newer file was selected.
                    if id != self.load_id {
                        continue;
                    }
                    self.loading = false;
                    match result {
                        Ok(document) => {
                            self.document = Some(document);
                            self.status = format!("Opened {}", path.display());
                        }
                        Err(error) => {
                            self.status = format!("Could not open {}: {error}", path.display())
                        }
                    }
                }
                TaskResult::Action { success, result } => {
                    self.status = match result {
                        Ok(()) => success.into(),
                        Err(error) => format!("Could not open: {error}"),
                    };
                }
                TaskResult::Exported(result) => {
                    self.status = match result {
                        Ok(Some(path)) => format!("Exported {}", path.display()),
                        Ok(None) => "Export canceled".into(),
                        Err(error) => format!("Could not export: {error}"),
                    };
                }
            }
        }
    }

    fn show_cloud_dialog(&mut self, ctx: &egui::Context) {
        if !self.cloud_dialog {
            return;
        }
        let mut visible = self.cloud_dialog;
        let mut close = false;
        egui::Window::new("Edit on Cloud")
            .open(&mut visible)
            .show(ctx, |ui| {
                ui.label("Open a cloud editor, then upload the current file there.");
                if ui.button("Google Drive").clicked() {
                    self.spawn_action("Opened Google Drive", || {
                        cloud::open_fallback(cloud::Provider::GoogleDrive)
                    });
                    close = true;
                }
                if ui.button("Microsoft 365").clicked() {
                    self.spawn_action("Opened Microsoft 365", || {
                        cloud::open_fallback(cloud::Provider::Microsoft365)
                    });
                    close = true;
                }
                if ui.button("Reveal File Folder").clicked() {
                    if let Some(path) = &self.current_file {
                        let folder = path.parent().map(PathBuf::from);
                        self.spawn_action("Opened file folder", move || {
                            let folder = folder.ok_or("File has no parent folder")?;
                            open::that(folder).map_err(|error| error.to_string())
                        });
                    }
                    close = true;
                }
            });
        self.cloud_dialog = visible && !close;
    }
}

impl eframe::App for OfficeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_tasks();

        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.choosing_file, egui::Button::new("Open File"))
                    .clicked()
                {
                    self.pick_file();
                }
                let has_file = self.current_file.is_some();
                if ui
                    .add_enabled(has_file, egui::Button::new("Edit on Cloud"))
                    .clicked()
                {
                    self.cloud_dialog = true;
                }
                if ui
                    .add_enabled(has_file, egui::Button::new("Open in Local App"))
                    .clicked()
                {
                    if let Some(path) = self.current_file.clone() {
                        self.spawn_action("Opened in local app", move || {
                            open::that(path).map_err(|error| error.to_string())
                        });
                    }
                }
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Viewer, "Viewer");
                ui.selectable_value(&mut self.tab, Tab::Tools, "Tools");
                ui.selectable_value(&mut self.tab, Tab::Settings, "Settings");
            });
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.label(&self.status);
        });

        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Viewer => {
                if let Some(action) = ui::viewer::show(
                    ui,
                    self.current_file.as_deref(),
                    self.document.as_ref(),
                    &mut self.viewer,
                    self.loading,
                ) {
                    match action {
                        ui::viewer::ViewerAction::ExportSheet(format) => {
                            self.export_selected_sheet(format)
                        }
                        ui::viewer::ViewerAction::SaveMedia(index) => self.save_media(index),
                    }
                }
            }
            Tab::Tools => ui::tools::show(ui),
            Tab::Settings => ui::settings::show(ui),
        });
        self.show_cloud_dialog(ctx);
    }
}
