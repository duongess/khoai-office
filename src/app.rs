use crate::core::{self, auth, cloud, converter, xlsx::ExportFormat, Document};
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
        result: Result<(Document, ui::tools::DocumentInfo), String>,
    },
    Action {
        success: &'static str,
        result: Result<(), String>,
    },
    ToolExported {
        id: u64,
        result: Result<Option<PathBuf>, String>,
    },
    Extracted {
        id: u64,
        result: Result<Option<(usize, PathBuf)>, String>,
    },
    Converted {
        id: u64,
        result: Result<Option<PathBuf>, String>,
    },
    ToolStarted {
        id: u64,
        status: &'static str,
    },
    AccountsChecked([Result<bool, String>; 2]),
    AccountChanged {
        provider: auth::Provider,
        connect: bool,
        upload_after: Option<PathBuf>,
        result: Result<(), String>,
    },
    CloudUploaded {
        provider: auth::Provider,
        path: PathBuf,
        result: Result<(), String>,
    },
}

pub struct OfficeApp {
    ctx: egui::Context,
    sender: Sender<TaskResult>,
    receiver: Receiver<TaskResult>,
    current_file: Option<PathBuf>,
    document: Option<Document>,
    document_info: Option<ui::tools::DocumentInfo>,
    viewer: ui::viewer::ViewerState,
    tab: Tab,
    status: String,
    loading: bool,
    choosing_file: bool,
    cloud_dialog: bool,
    cloud_file: Option<PathBuf>,
    cloud_error: Option<String>,
    accounts: [ui::settings::AccountState; 2],
    account_busy: [bool; 2],
    checking_accounts: bool,
    pending_cloud: Option<PathBuf>,
    cloud_busy: bool,
    load_id: u64,
    tools_busy: bool,
    extraction_count: Option<usize>,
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
            document_info: None,
            viewer: ui::viewer::ViewerState::default(),
            tab: Tab::Viewer,
            status: "Ready".into(),
            loading: false,
            choosing_file: false,
            cloud_dialog: false,
            cloud_file: None,
            cloud_error: None,
            accounts: [
                ui::settings::AccountState::Unknown,
                ui::settings::AccountState::Unknown,
            ],
            account_busy: [false; 2],
            checking_accounts: false,
            pending_cloud: None,
            cloud_busy: false,
            load_id: 0,
            tools_busy: false,
            extraction_count: None,
        };
        if let Some(path) = initial_file {
            app.load_file(path);
        }
        app
    }

    fn load_file(&mut self, path: PathBuf) {
        self.cloud_dialog = false;
        self.cloud_file = None;
        self.pending_cloud = None;
        self.current_file = Some(path.clone());
        self.document = None;
        self.document_info = None;
        self.extraction_count = None;
        self.tools_busy = false;
        self.viewer = ui::viewer::ViewerState::default();
        self.tab = Tab::Viewer;
        self.loading = true;
        self.load_id = self.load_id.wrapping_add(1);
        let id = self.load_id;
        self.status = format!("Loading {}", path.display());
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = core::load(&path).map(|document| {
                let info = ui::tools::DocumentInfo::from_document(&path, &document);
                (document, info)
            });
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

    fn refresh_accounts(&mut self) {
        if self.checking_accounts || self.account_busy.iter().any(|busy| *busy) {
            return;
        }
        self.checking_accounts = true;
        self.accounts = [
            ui::settings::AccountState::Checking,
            ui::settings::AccountState::Checking,
        ];
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let results = [
                auth::is_connected(auth::Provider::GoogleDrive),
                auth::is_connected(auth::Provider::Microsoft365),
            ];
            let _ = sender.send(TaskResult::AccountsChecked(results));
            ctx.request_repaint();
        });
    }

    fn change_account(
        &mut self,
        provider: auth::Provider,
        connect: bool,
        upload_after: Option<PathBuf>,
    ) {
        let index = provider.index();
        if self.account_busy[index] {
            return;
        }
        self.account_busy[index] = true;
        self.status = if connect {
            format!("Connecting {}...", provider.name())
        } else {
            format!("Disconnecting {}...", provider.name())
        };
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = if connect {
                auth::connect(provider)
            } else {
                auth::disconnect(provider)
            };
            let _ = sender.send(TaskResult::AccountChanged {
                provider,
                connect,
                upload_after,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn start_upload(&mut self, provider: auth::Provider, path: PathBuf) {
        if self.cloud_busy {
            return;
        }
        self.cloud_busy = true;
        self.cloud_dialog = false;
        self.cloud_file = Some(path.clone());
        self.cloud_error = None;
        self.status = format!("Uploading {} to {}...", path.display(), provider.name());
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = cloud::upload(provider, &path).and_then(|url| {
                open::that(url).map_err(|error| format!("Could not open cloud editor: {error}"))
            });
            let _ = sender.send(TaskResult::CloudUploaded {
                provider,
                path,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn edit_on_cloud(&mut self) {
        self.cloud_file = self.current_file.clone();
        self.pending_cloud = self.current_file.clone();
        self.cloud_error = None;
        self.refresh_accounts();
        self.status = "Checking cloud accounts...".into();
    }

    fn export_selected_sheet(&mut self, format: ExportFormat) {
        if self.tools_busy {
            return;
        }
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
        let id = self.load_id;
        self.tools_busy = true;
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
            let _ = sender.send(TaskResult::ToolExported { id, result });
            ctx.request_repaint();
        });
    }

    fn extract_images(&mut self) {
        if self.tools_busy {
            return;
        }
        let Some(path) = self.current_file.clone() else {
            return;
        };
        self.tools_busy = true;
        self.extraction_count = None;
        self.status = "Choose a folder for embedded images".into();
        let id = self.load_id;
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = rfd::FileDialog::new()
                .pick_folder()
                .map(|folder| {
                    let _ = sender.send(TaskResult::ToolStarted {
                        id,
                        status: "Extracting embedded images...",
                    });
                    ctx.request_repaint();
                    core::extract_images(&path, &folder).map(|count| (count, folder))
                })
                .transpose();
            let _ = sender.send(TaskResult::Extracted { id, result });
            ctx.request_repaint();
        });
    }

    fn convert_pdf(&mut self) {
        if self.tools_busy {
            return;
        }
        let Some(path) = self.current_file.clone() else {
            return;
        };
        self.tools_busy = true;
        self.status = "Choose a folder for the PDF".into();
        let id = self.load_id;
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = rfd::FileDialog::new()
                .pick_folder()
                .map(|folder| {
                    let _ = sender.send(TaskResult::ToolStarted {
                        id,
                        status: "Converting to PDF...",
                    });
                    ctx.request_repaint();
                    converter::convert_to_pdf(&path, &folder)
                })
                .transpose();
            let _ = sender.send(TaskResult::Converted { id, result });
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
                        Ok((document, info)) => {
                            self.document = Some(document);
                            self.document_info = Some(info);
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
                TaskResult::ToolExported { id, result } => {
                    if id != self.load_id {
                        continue;
                    }
                    self.tools_busy = false;
                    self.status = match result {
                        Ok(Some(path)) => format!("Exported {}", path.display()),
                        Ok(None) => "Export canceled".into(),
                        Err(error) => format!("Could not export: {error}"),
                    };
                }
                TaskResult::Extracted { id, result } => {
                    if id != self.load_id {
                        continue;
                    }
                    self.tools_busy = false;
                    self.status = match result {
                        Ok(Some((count, folder))) => {
                            self.extraction_count = Some(count);
                            format!("Extracted {count} images to {}", folder.display())
                        }
                        Ok(None) => "Image extraction canceled".into(),
                        Err(error) => format!("Could not extract images: {error}"),
                    };
                }
                TaskResult::Converted { id, result } => {
                    if id != self.load_id {
                        continue;
                    }
                    self.tools_busy = false;
                    self.status = match result {
                        Ok(Some(path)) => format!("Created PDF {}", path.display()),
                        Ok(None) => "PDF conversion canceled".into(),
                        Err(error) => format!("Could not convert to PDF: {error}"),
                    };
                }
                TaskResult::ToolStarted { id, status } => {
                    if id == self.load_id {
                        self.status = status.into();
                    }
                }
                TaskResult::AccountsChecked(results) => {
                    self.checking_accounts = false;
                    for (index, result) in results.into_iter().enumerate() {
                        self.accounts[index] = match result {
                            Ok(true) => ui::settings::AccountState::Connected,
                            Ok(false) => ui::settings::AccountState::Disconnected,
                            Err(error) => ui::settings::AccountState::Error(error),
                        };
                    }
                    if let Some(path) = self.pending_cloud.take() {
                        let connected: Vec<_> = auth::Provider::ALL
                            .into_iter()
                            .filter(|provider| {
                                matches!(
                                    self.accounts[provider.index()],
                                    ui::settings::AccountState::Connected
                                )
                            })
                            .collect();
                        if connected.len() == 1 {
                            self.start_upload(connected[0], path);
                        } else {
                            self.cloud_dialog = true;
                            self.status = if connected.is_empty() {
                                "Choose an account to connect or open a cloud editor".into()
                            } else {
                                "Choose a cloud editor".into()
                            };
                        }
                    }
                }
                TaskResult::AccountChanged {
                    provider,
                    connect,
                    upload_after,
                    result,
                } => {
                    self.account_busy[provider.index()] = false;
                    match result {
                        Ok(()) => {
                            self.accounts[provider.index()] = if connect {
                                ui::settings::AccountState::Connected
                            } else {
                                ui::settings::AccountState::Disconnected
                            };
                            self.status = if connect {
                                format!("Connected {}", provider.name())
                            } else {
                                format!("Disconnected {}", provider.name())
                            };
                            if connect {
                                if let Some(path) = upload_after {
                                    self.start_upload(provider, path);
                                }
                            }
                        }
                        Err(error) => {
                            self.accounts[provider.index()] =
                                ui::settings::AccountState::Error(error.clone());
                            self.status = error.clone();
                            if upload_after.is_some() {
                                self.cloud_error = Some(error);
                                self.cloud_dialog = true;
                            }
                        }
                    }
                }
                TaskResult::CloudUploaded {
                    provider,
                    path,
                    result,
                } => {
                    self.cloud_busy = false;
                    match result {
                        Ok(()) => {
                            self.status =
                                format!("Opened {} in {}", path.display(), provider.name())
                        }
                        Err(error) => {
                            self.status = format!("Could not edit on {}: {error}", provider.name());
                            self.cloud_file = Some(path);
                            self.cloud_error = Some(error);
                            self.cloud_dialog = true;
                        }
                    }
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
                if let Some(error) = &self.cloud_error {
                    ui.label(error);
                    ui.add_space(8.0);
                }
                ui.label("Upload a copy to edit in the browser.");
                if let Some(path) = &self.cloud_file {
                    ui.label(path.display().to_string());
                }
                for provider in auth::Provider::ALL {
                    let index = provider.index();
                    let connected =
                        matches!(self.accounts[index], ui::settings::AccountState::Connected);
                    let label = if connected {
                        format!("Upload to {}", provider.name())
                    } else {
                        format!("Connect {}", provider.name())
                    };
                    if ui
                        .add_enabled(
                            !self.account_busy[index] && !self.cloud_busy,
                            egui::Button::new(label),
                        )
                        .clicked()
                    {
                        if connected {
                            if let Some(path) = self.cloud_file.clone() {
                                self.start_upload(provider, path);
                            }
                        } else {
                            self.change_account(provider, true, self.cloud_file.clone());
                        }
                        close = true;
                    }
                }
                ui.separator();
                ui.label("Manual upload");
                for provider in auth::Provider::ALL {
                    if ui
                        .button(format!("Open {} and file folder", provider.name()))
                        .clicked()
                    {
                        if let Some(path) = self.cloud_file.clone() {
                            self.spawn_action("Opened cloud editor and file folder", move || {
                                cloud::open_fallback_for_file(provider, &path)
                            });
                        }
                        close = true;
                    }
                }
            });
        self.cloud_dialog = visible && !close;
    }
}

impl eframe::App for OfficeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_tasks();

        if self.viewer.presenting {
            let key = ctx.input(|input| {
                [
                    egui::Key::Escape,
                    egui::Key::ArrowRight,
                    egui::Key::Space,
                    egui::Key::ArrowLeft,
                ]
                .into_iter()
                .find(|key| input.key_pressed(*key))
            });
            if let (Some(key), Some(Document::Presentation(presentation))) = (key, &self.document) {
                self.viewer.presentation_key(key, presentation.slides.len());
                if !self.viewer.presenting {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                }
            }
        } else if self.tab == Tab::Viewer {
            let zoom_key = ctx.input(|input| {
                if !(input.modifiers.ctrl || input.modifiers.command) {
                    return None;
                }
                if input.key_pressed(egui::Key::Num0) {
                    Some(0)
                } else if input.key_pressed(egui::Key::Equals) || input.key_pressed(egui::Key::Plus)
                {
                    Some(1)
                } else if input.key_pressed(egui::Key::Minus) {
                    Some(-1)
                } else {
                    None
                }
            });
            match zoom_key {
                Some(0) => self.viewer.zoom = 1.0,
                Some(delta) => self.viewer.adjust_zoom(delta as f32 * 0.1),
                None => {}
            }
        }

        if !self.viewer.presenting {
            egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.choosing_file, egui::Button::new("Open File"))
                        .clicked()
                    {
                        self.pick_file();
                    }
                    let has_file = self.current_file.is_some();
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
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                has_file
                                    && !self.cloud_busy
                                    && !self.account_busy.iter().any(|busy| *busy),
                                egui::Button::new("Edit on Cloud"),
                            )
                            .clicked()
                        {
                            self.edit_on_cloud();
                        }
                    });
                });
            });

            egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
                ui.label(&self.status);
            });
        }

        if self.tab == Tab::Settings
            && self
                .accounts
                .iter()
                .any(|state| matches!(state, ui::settings::AccountState::Unknown))
        {
            self.refresh_accounts();
        }

        egui::CentralPanel::default()
            .frame(if self.viewer.presenting {
                egui::Frame::NONE
            } else {
                egui::Frame::central_panel(&ctx.style())
            })
            .show(ctx, |ui| match self.tab {
                Tab::Viewer => {
                    if self.document.is_some() && !self.viewer.presenting {
                        let wheel = ctx.input(|input| {
                            let over_viewer = input
                                .pointer
                                .hover_pos()
                                .is_some_and(|position| ui.max_rect().contains(position));
                            if over_viewer && (input.modifiers.ctrl || input.modifiers.command) {
                                let raw = input.raw_scroll_delta.y;
                                Some(if raw != 0.0 {
                                    raw
                                } else {
                                    input.smooth_scroll_delta.y
                                })
                            } else {
                                None
                            }
                        });
                        if let Some(delta) = wheel.filter(|delta| *delta != 0.0) {
                            self.viewer.adjust_zoom(delta / 120.0 * 0.1);
                            ctx.input_mut(|input| {
                                input.raw_scroll_delta.y = 0.0;
                                input.smooth_scroll_delta.y = 0.0;
                            });
                        }
                    }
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
                        }
                    }
                }
                Tab::Tools => {
                    if let Some(action) = ui::tools::show(
                        ui,
                        self.current_file.as_deref(),
                        self.document.as_ref(),
                        self.document_info.as_ref(),
                        self.viewer.selected_sheet,
                        self.extraction_count,
                        self.tools_busy,
                        self.loading,
                    ) {
                        match action {
                            ui::tools::ToolAction::ExportSheet(format) => {
                                self.export_selected_sheet(format)
                            }
                            ui::tools::ToolAction::ExtractImages => self.extract_images(),
                            ui::tools::ToolAction::ConvertPdf => self.convert_pdf(),
                        }
                    }
                }
                Tab::Settings => {
                    if let Some(action) = ui::settings::show(ui, &self.accounts, &self.account_busy)
                    {
                        match action {
                            ui::settings::AccountAction::Connect(provider) => {
                                self.change_account(provider, true, None)
                            }
                            ui::settings::AccountAction::Disconnect(provider) => {
                                self.change_account(provider, false, None)
                            }
                            ui::settings::AccountAction::Refresh => self.refresh_accounts(),
                        }
                    }
                }
            });
        self.show_cloud_dialog(ctx);
    }
}
