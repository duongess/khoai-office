use crate::core::auth;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use reqwest::blocking::{Body, Client};
use reqwest::header::CONTENT_TYPE;
use ring::rand::{SecureRandom, SystemRandom};
use serde::Deserialize;
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
    time::Duration,
};

pub use auth::Provider;

#[derive(Deserialize)]
struct GoogleFile {
    #[serde(rename = "webViewLink")]
    web_view_link: Option<String>,
}

#[derive(Deserialize)]
struct MicrosoftFile {
    #[serde(rename = "webUrl")]
    web_url: Option<String>,
}

fn client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|error| error.to_string())
}

fn media_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "xls" => "application/vnd.ms-excel",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "csv" => "text/csv",
        _ => "application/octet-stream",
    }
}

fn file_name(path: &Path) -> Result<String, String> {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| "File has no name".into())
}

pub fn upload(provider: Provider, path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!("File does not exist: {}", path.display()));
    }
    let token = auth::access_token(provider)?;
    match provider {
        Provider::GoogleDrive => upload_google(path, &token),
        Provider::Microsoft365 => upload_microsoft(path, &token),
    }
}

fn upload_google(path: &Path, token: &str) -> Result<String, String> {
    let name = file_name(path)?;
    let mut boundary_bytes = [0_u8; 16];
    SystemRandom::new()
        .fill(&mut boundary_bytes)
        .map_err(|_| "Could not prepare upload boundary".to_owned())?;
    let boundary = format!("khoai-{}", URL_SAFE_NO_PAD.encode(boundary_bytes));
    let metadata = serde_json::json!({"name": name, "mimeType": media_type(path)});
    let prefix = format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n--{boundary}\r\nContent-Type: {}\r\n\r\n", media_type(path));
    let suffix = format!("\r\n--{boundary}--\r\n");
    let file =
        File::open(path).map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let total_len = prefix.len() as u64
        + file.metadata().map_err(|error| error.to_string())?.len()
        + suffix.len() as u64;
    let body = Cursor::new(prefix.into_bytes())
        .chain(file)
        .chain(Cursor::new(suffix.into_bytes()));
    let response = client()?
        .post("https://www.googleapis.com/upload/drive/v3/files")
        .query(&[("uploadType", "multipart"), ("fields", "webViewLink")])
        .bearer_auth(token)
        .header(
            CONTENT_TYPE,
            format!("multipart/related; boundary={boundary}"),
        )
        .body(Body::sized(body, total_len))
        .send()
        .map_err(|error| format!("Google Drive upload failed: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Google Drive upload failed ({status})"));
    }
    response
        .json::<GoogleFile>()
        .map_err(|error| format!("Invalid Google Drive response: {error}"))?
        .web_view_link
        .ok_or_else(|| "Google Drive did not return a webViewLink".into())
}

fn encode_path_segment(value: &str) -> String {
    let mut output = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            output.push(byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

fn upload_microsoft(path: &Path, token: &str) -> Result<String, String> {
    let name = file_name(path)?;
    let file =
        File::open(path).map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let file_len = file.metadata().map_err(|error| error.to_string())?.len();
    if file_len > 250_000_000 {
        return Err("OneDrive direct upload supports files up to 250 MB".into());
    }
    let url = format!(
        "https://graph.microsoft.com/v1.0/me/drive/root:/{}:/content",
        encode_path_segment(&name)
    );
    let response = client()?
        .put(url)
        .query(&[("@microsoft.graph.conflictBehavior", "rename")])
        .bearer_auth(token)
        .header(CONTENT_TYPE, media_type(path))
        .body(Body::sized(file, file_len))
        .send()
        .map_err(|error| format!("OneDrive upload failed: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("OneDrive upload failed ({status})"));
    }
    response
        .json::<MicrosoftFile>()
        .map_err(|error| format!("Invalid OneDrive response: {error}"))?
        .web_url
        .ok_or_else(|| "OneDrive did not return a webUrl".into())
}

pub fn open_fallback(provider: Provider) -> Result<(), String> {
    let url = match provider {
        Provider::GoogleDrive => "https://drive.google.com/drive/my-drive",
        Provider::Microsoft365 => "https://www.microsoft365.com/",
    };
    open::that(url).map_err(|error| error.to_string())
}

pub fn open_fallback_for_file(provider: Provider, path: &Path) -> Result<(), String> {
    let folder = path
        .parent()
        .filter(|folder| folder.is_dir())
        .ok_or("File has no parent folder")?;
    open_fallback(provider)?;
    open::that(folder).map_err(|error| format!("Could not reveal file folder: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_path_segment_encodes_reserved_characters() {
        assert_eq!(
            encode_path_segment("a b#c/đ.docx"),
            "a%20b%23c%2F%C4%91.docx"
        );
    }
}
