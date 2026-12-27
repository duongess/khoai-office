mod app;
mod core;
mod ui;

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
            core::style::install_fonts(&cc.egui_ctx);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(app::OfficeApp::new(
                cc.egui_ctx.clone(),
                initial_file,
            )))
        }),
    )
}
