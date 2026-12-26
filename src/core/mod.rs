pub mod auth;
pub mod cloud;
pub mod converter;
pub mod docx;
pub mod pptx;
pub mod xlsx;

use std::path::Path;

pub enum Document {
    Spreadsheet(xlsx::Spreadsheet),
    Text(docx::TextDocument),
}

pub fn load(path: &Path) -> Result<Document, String> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "xlsx" | "xls" | "ods" | "csv" => xlsx::read(path).map(Document::Spreadsheet),
        "docx" => docx::read(path).map(Document::Text),
        _ => Err("Unsupported file type. Open a spreadsheet or DOCX file.".into()),
    }
}
