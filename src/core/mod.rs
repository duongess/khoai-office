pub mod auth;
pub mod cloud;
pub mod converter;
pub mod docx;
pub mod pptx;
pub mod style;
pub mod xlsx;

use std::path::Path;
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io,
};
use zip::ZipArchive;

pub enum Document {
    Spreadsheet(xlsx::Spreadsheet),
    Text(docx::TextDocument),
    Presentation(pptx::Presentation),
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
        "pptx" => pptx::read(path).map(Document::Presentation),
        _ => Err("Unsupported file type. Open a spreadsheet, DOCX, or PPTX file.".into()),
    }
}

/// Extracts image files from an OOXML archive into an existing directory.
/// Existing files and the source archive are never replaced.
pub fn extract_images(input: &Path, output_dir: &Path) -> Result<usize, String> {
    let prefix = match input
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "docx" => "word/media/",
        "pptx" => "ppt/media/",
        "xlsx" => "xl/media/",
        _ => return Err("Image extraction supports DOCX, PPTX, and XLSX files".into()),
    };
    if !output_dir.is_dir() {
        return Err(format!(
            "Choose an existing output directory: {}",
            output_dir.display()
        ));
    }
    let file = File::open(input)
        .map_err(|error| format!("Could not open {}: {error}", input.display()))?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| format!("Could not read Office archive: {error}"))?;
    let mut images = Vec::new();
    let mut names = HashSet::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|error| error.to_string())?;
        let Some(relative) = entry.name().strip_prefix(prefix) else {
            continue;
        };
        if entry.is_dir() || relative.is_empty() {
            continue;
        }
        let parts: Vec<_> = relative.split('/').collect();
        if parts
            .iter()
            .any(|part| part.is_empty() || *part == "." || *part == ".." || part.contains('\\'))
        {
            return Err(format!("Unsafe image path in archive: {}", entry.name()));
        }
        let name = parts.last().unwrap();
        let extension = Path::new(name)
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !matches!(
            extension.as_str(),
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "bmp"
                | "tif"
                | "tiff"
                | "webp"
                | "svg"
                | "emf"
                | "wmf"
                | "ico"
        ) {
            continue;
        }
        if !names.insert((*name).to_owned()) {
            return Err(format!("The archive has multiple images named {name}"));
        }
        let target = output_dir.join(name);
        if target.exists() {
            return Err(format!("Image already exists: {}", target.display()));
        }
        images.push((index, target));
    }
    for (index, target) in &images {
        let mut source = archive
            .by_index(*index)
            .map_err(|error| error.to_string())?;
        let mut destination = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)
            .map_err(|error| format!("Could not create {}: {error}", target.display()))?;
        if let Err(error) = io::copy(&mut source, &mut destination) {
            drop(destination);
            let _ = std::fs::remove_file(target);
            return Err(format!("Could not extract {}: {error}", target.display()));
        }
    }
    Ok(images.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use std::sync::atomic::{AtomicU64, Ordering};
    use zip::{write::SimpleFileOptions, ZipWriter};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn extracts_images_without_overwriting_or_including_other_media() {
        let dir = std::env::temp_dir().join(format!(
            "khoai-extract-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        let input = dir.join("source.docx");
        let output = dir.join("output");
        std::fs::create_dir(&output).unwrap();
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in [
            ("word/media/picture.png", b"image".as_slice()),
            ("word/media/movie.mp4", b"video"),
            ("ppt/media/other.jpg", b"other"),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        std::fs::write(&input, zip.finish().unwrap().into_inner()).unwrap();
        assert_eq!(extract_images(&input, &output).unwrap(), 1);
        assert_eq!(std::fs::read(output.join("picture.png")).unwrap(), b"image");
        assert!(extract_images(&input, &output)
            .unwrap_err()
            .contains("already exists"));
        assert!(!output.join("movie.mp4").exists());
        assert!(!output.join("other.jpg").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn extracts_presentation_and_workbook_images() {
        let dir = std::env::temp_dir().join(format!(
            "khoai-extract-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        for (extension, entry) in [
            ("pptx", "ppt/media/slide.jpg"),
            ("xlsx", "xl/media/chart.svg"),
        ] {
            let input = dir.join(format!("source.{extension}"));
            let output = dir.join(extension);
            std::fs::create_dir(&output).unwrap();
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            zip.start_file(entry, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"image").unwrap();
            std::fs::write(&input, zip.finish().unwrap().into_inner()).unwrap();
            assert_eq!(extract_images(&input, &output).unwrap(), 1);
            assert_eq!(
                std::fs::read(output.join(entry.rsplit('/').next().unwrap())).unwrap(),
                b"image"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
