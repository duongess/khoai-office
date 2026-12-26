mod app;
mod core;
mod ui;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("Usage: khoai-office [FILE]\nOpen an Office document for read-only viewing.");
        return Ok(());
    }
    if args.len() > 1 {
        eprintln!("Usage: khoai-office [FILE]");
        std::process::exit(2);
    }

    let initial_file = args.into_iter().next().map(PathBuf::from);
    eframe::run_native(
        "khoai-office",
        eframe::NativeOptions::default(),
        Box::new(move |cc| {
            install_unicode_font(&cc.egui_ctx);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(app::OfficeApp::new(
                cc.egui_ctx.clone(),
                initial_file,
            )))
        }),
    )
}

fn install_unicode_font(ctx: &egui::Context) {
    // Prefer Noto Sans; DejaVu and Liberation cover Vietnamese on common Linux installs.
    const CANDIDATES: &[&str] = &[
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ];
    for path in CANDIDATES {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = FontDefinitions::default();
            fonts
                .font_data
                .insert("unicode-sans".into(), FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "unicode-sans".into());
            ctx.set_fonts(fonts);
            return;
        }
    }
    // egui's built-in fonts remain available when no system font is found.
}
