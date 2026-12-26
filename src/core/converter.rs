use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(0);

fn find_libreoffice_in(path: Option<OsString>) -> Option<PathBuf> {
    let path = path?;
    for directory in std::env::split_paths(&path) {
        for name in ["soffice", "libreoffice"] {
            let candidate = directory.join(name);
            if candidate.metadata().is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            }) {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn find_libreoffice() -> Option<PathBuf> {
    find_libreoffice_in(std::env::var_os("PATH"))
}

/// Converts to a new PDF in the selected directory without replacing an existing file.
pub fn convert_to_pdf(input: &Path, output_dir: &Path) -> Result<PathBuf, String> {
    let program = find_libreoffice().ok_or(
        "LibreOffice is not installed or neither soffice nor libreoffice is available in PATH",
    )?;
    convert_with_program(input, output_dir, &program)
}

fn convert_with_program(
    input: &Path,
    output_dir: &Path,
    program: &Path,
) -> Result<PathBuf, String> {
    let stem = input
        .file_stem()
        .filter(|stem| !stem.is_empty())
        .ok_or("Input file has no name")?;
    let mut pdf_name = stem.to_os_string();
    pdf_name.push(".pdf");
    let output = output_dir.join(&pdf_name);
    if output.exists() {
        return Err(format!("PDF already exists: {}", output.display()));
    }
    let staging = loop {
        let number = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("khoai-office-pdf-{}-{number}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("Could not create PDF staging directory: {error}")),
        }
    };
    let result = (|| {
        let process = Command::new(program)
            .args(["--headless", "--convert-to", "pdf", "--outdir"])
            .arg(&staging)
            .arg(input)
            .output()
            .map_err(|error| format!("Could not start LibreOffice: {error}"))?;
        if !process.status.success() {
            let detail = String::from_utf8_lossy(&process.stderr).trim().to_owned();
            let detail = if detail.is_empty() {
                String::from_utf8_lossy(&process.stdout).trim().to_owned()
            } else {
                detail
            };
            return Err(format!(
                "LibreOffice PDF conversion failed ({}): {detail}",
                process.status
            ));
        }
        let staged_pdf = staging.join(&pdf_name);
        let mut source = File::open(&staged_pdf).map_err(|error| {
            format!(
                "LibreOffice did not create {}: {error}",
                staged_pdf.display()
            )
        })?;
        let mut target = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&output)
            .map_err(|error| format!("Could not create {}: {error}", output.display()))?;
        if let Err(error) = io::copy(&mut source, &mut target) {
            drop(target);
            let _ = fs::remove_file(&output);
            return Err(format!("Could not save {}: {error}", output.display()));
        }
        Ok(output)
    })();
    let _ = fs::remove_dir_all(staging);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_executable_libreoffice_in_path() {
        let dir = std::env::temp_dir().join(format!(
            "khoai-lo-test-{}-{}",
            std::process::id(),
            NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let executable = dir.join("libreoffice");
        fs::write(&executable, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            find_libreoffice_in(Some(dir.as_os_str().to_owned())),
            Some(executable)
        );
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(find_libreoffice_in(None), None);
    }

    #[test]
    fn converts_dotted_filename_and_preserves_existing_pdf() {
        let dir = std::env::temp_dir().join(format!(
            "khoai-pdf-test-{}-{}",
            std::process::id(),
            NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let input = dir.join("report.v2.docx");
        fs::write(&input, b"source").unwrap();
        let program = dir.join("soffice");
        fs::write(&program, b"#!/bin/sh\n[ \"$1\" = --headless ] || exit 2\n[ \"$2\" = --convert-to ] || exit 2\n[ \"$3\" = pdf ] || exit 2\n[ \"$4\" = --outdir ] || exit 2\nprintf pdf > \"$5/report.v2.pdf\"\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let output = convert_with_program(&input, &dir, &program).unwrap();
        assert_eq!(output, dir.join("report.v2.pdf"));
        assert_eq!(fs::read(&output).unwrap(), b"pdf");
        assert!(convert_with_program(&input, &dir, &program)
            .unwrap_err()
            .contains("already exists"));
        assert_eq!(fs::read(&output).unwrap(), b"pdf");
        fs::remove_dir_all(dir).unwrap();
    }
}
