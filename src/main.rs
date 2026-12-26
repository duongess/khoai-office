use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "khoai-office",
        options,
        Box::new(|_cc| Ok(Box::new(OfficeApp::default()))),
    )
}

#[derive(Default)]
struct OfficeApp {
    current_file: Option<PathBuf>,
    status: String,
}

impl eframe::App for OfficeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Thanh cong cu tren cung
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Mo file").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Office", &["xlsx", "xls", "docx", "pptx", "csv"])
                        .pick_file()
                    {
                        self.status = format!("Da mo: {}", path.display());
                        self.current_file = Some(path);
                    }
                }

                // Nut day mot chieu len web (tam thoi dung fallback mo trinh duyet)
                let has_file = self.current_file.is_some();
                if ui.add_enabled(has_file, egui::Button::new("Sua tren Web")).clicked() {
                    let _ = open::that("https://drive.google.com/drive/my-drive");
                    self.status = "Da mo Google Drive tren trinh duyet".to_string();
                }
            });
        });

        // Vung hien thi noi dung chinh
        egui::CentralPanel::default().show(ctx, |ui| {
            match &self.current_file {
                Some(path) => {
                    ui.label(format!("File hien tai: {}", path.display()));
                }
                None => {
                    ui.label("Chon mot file Office de bat dau xem.");
                }
            }
            if !self.status.is_empty() {
                ui.separator();
                ui.label(&self.status);
            }
        });
    }
}