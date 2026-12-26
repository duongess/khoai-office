use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use keyring::{Entry, Error as KeyringError};
use reqwest::blocking::Client;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};
use url::Url;

const SERVICE: &str = "khoai-office";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provider {
    GoogleDrive,
    Microsoft365,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::GoogleDrive, Self::Microsoft365];

    pub fn index(self) -> usize {
        match self {
            Self::GoogleDrive => 0,
            Self::Microsoft365 => 1,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::GoogleDrive => "Google Drive",
            Self::Microsoft365 => "Microsoft OneDrive",
        }
    }

    fn client_id_var(self) -> &'static str {
        match self {
            Self::GoogleDrive => "KHOAI_GOOGLE_CLIENT_ID",
            Self::Microsoft365 => "KHOAI_MICROSOFT_CLIENT_ID",
        }
    }

    fn authorize_url(self) -> &'static str {
        match self {
            Self::GoogleDrive => "https://accounts.google.com/o/oauth2/v2/auth",
            Self::Microsoft365 => "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
        }
    }

    fn token_url(self) -> &'static str {
        match self {
            Self::GoogleDrive => "https://oauth2.googleapis.com/token",
            Self::Microsoft365 => "https://login.microsoftonline.com/common/oauth2/v2.0/token",
        }
    }

    fn scope(self) -> &'static str {
        match self {
            Self::GoogleDrive => "https://www.googleapis.com/auth/drive.file",
            Self::Microsoft365 => "offline_access Files.ReadWrite",
        }
    }

    fn keyring_user(self) -> &'static str {
        match self {
            Self::GoogleDrive => "google-drive-refresh-token",
            Self::Microsoft365 => "microsoft-onedrive-refresh-token",
        }
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
}

fn client_id(provider: Provider) -> Result<String, String> {
    std::env::var(provider.client_id_var())
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            format!(
                "Set {} to a desktop OAuth client ID",
                provider.client_id_var()
            )
        })
}

fn entry(provider: Provider) -> Result<Entry, String> {
    Entry::new(SERVICE, provider.keyring_user()).map_err(|error| error.to_string())
}

pub fn is_connected(provider: Provider) -> Result<bool, String> {
    match entry(provider)?.get_password() {
        Ok(_) => Ok(true),
        Err(KeyringError::NoEntry) => Ok(false),
        Err(error) => Err(format!(
            "Could not read {} credentials: {error}",
            provider.name()
        )),
    }
}

pub fn disconnect(provider: Provider) -> Result<(), String> {
    match entry(provider)?.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(error) => Err(format!(
            "Could not remove {} credentials: {error}",
            provider.name()
        )),
    }
}

fn random_string() -> Result<String, String> {
    let mut bytes = [0_u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "Could not generate secure OAuth values".to_owned())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())
}

fn token_response(response: reqwest::blocking::Response) -> Result<TokenResponse, String> {
    let status = response.status();
    if !status.is_success() {
        return Err(format!("OAuth token request failed ({status})"));
    }
    response
        .json()
        .map_err(|error| format!("Invalid OAuth token response: {error}"))
}

pub fn connect(provider: Provider) -> Result<(), String> {
    let client_id = client_id(provider)?;
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|error| format!("Could not start OAuth callback listener: {error}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let redirect_host = if provider == Provider::Microsoft365 {
        "localhost"
    } else {
        "127.0.0.1"
    };
    let redirect_uri = format!(
        "http://{}:{}/callback",
        redirect_host,
        listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port()
    );
    let verifier = random_string()?;
    let state = random_string()?;
    let challenge =
        URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes()).as_ref());
    let mut url = Url::parse(provider.authorize_url()).map_err(|error| error.to_string())?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", provider.scope())
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        if provider == Provider::GoogleDrive {
            query
                .append_pair("access_type", "offline")
                .append_pair("prompt", "consent");
        }
    }
    open::that(url.as_str()).map_err(|error| format!("Could not open browser: {error}"))?;
    let code = wait_for_code(listener, &state)?;
    let response = http_client()?
        .post(provider.token_url())
        .form(&[
            ("client_id", client_id.as_str()),
            ("code", code.as_str()),
            ("code_verifier", verifier.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .map_err(|error| format!("OAuth token request failed: {error}"))?;
    let token = token_response(response)?;
    let refresh = token
        .refresh_token
        .ok_or("OAuth response did not contain a refresh token")?;
    entry(provider)?
        .set_password(&refresh)
        .map_err(|error| format!("Could not store {} credentials: {error}", provider.name()))
}

fn wait_for_code(listener: TcpListener, expected_state: &str) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(180);
    while Instant::now() < deadline {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .map_err(|error| error.to_string())?;
                if let Some(result) = read_callback(&mut stream, expected_state)? {
                    return result;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100))
            }
            Err(error) => return Err(format!("OAuth callback failed: {error}")),
        }
    }
    Err("OAuth login timed out".into())
}

fn read_callback(
    stream: &mut TcpStream,
    expected_state: &str,
) -> Result<Option<Result<String, String>>, String> {
    let mut line = Vec::new();
    while line.len() < 8192 {
        let mut byte = [0_u8; 1];
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                line.push(byte[0]);
                if byte[0] == b'\n' {
                    break;
                }
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    let request = String::from_utf8_lossy(&line);
    let target = request
        .trim_end()
        .strip_prefix("GET ")
        .and_then(|line| line.split_whitespace().next());
    let parsed = target.and_then(|path| Url::parse(&format!("http://127.0.0.1{path}")).ok());
    let Some(url) = parsed.filter(|url| url.path() == "/callback") else {
        reply(stream, "Invalid callback", "400 Bad Request");
        return Ok(None);
    };
    let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    if params.get("state").map(String::as_str) != Some(expected_state) {
        reply(stream, "Invalid login state", "400 Bad Request");
        return Ok(None);
    }
    if let Some(error) = params.get("error") {
        reply(
            stream,
            "Login was canceled or denied. Return to khoai-office.",
            "200 OK",
        );
        return Ok(Some(Err(format!("OAuth login failed: {error}"))));
    }
    let Some(code) = params.get("code") else {
        reply(stream, "Missing authorization code", "400 Bad Request");
        return Ok(None);
    };
    reply(
        stream,
        "Authorization received. Return to khoai-office.",
        "200 OK",
    );
    Ok(Some(Ok(code.clone())))
}

fn reply(stream: &mut TcpStream, message: &str, status: &str) {
    let body = format!("<!doctype html><title>khoai-office</title><p>{message}</p>");
    let response = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let _ = stream.write_all(response.as_bytes());
}

pub fn access_token(provider: Provider) -> Result<String, String> {
    let refresh = entry(provider)?
        .get_password()
        .map_err(|error| match error {
            KeyringError::NoEntry => format!("{} is not connected", provider.name()),
            _ => format!("Could not read {} credentials: {error}", provider.name()),
        })?;
    let client_id = client_id(provider)?;
    let response = http_client()?
        .post(provider.token_url())
        .form(&[
            ("client_id", client_id.as_str()),
            ("refresh_token", refresh.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .map_err(|error| format!("Could not refresh {} access: {error}", provider.name()))?;
    let token = token_response(response)?;
    if let Some(new_refresh) = token.refresh_token {
        entry(provider)?
            .set_password(&new_refresh)
            .map_err(|error| {
                format!("Could not update {} credentials: {error}", provider.name())
            })?;
    }
    Ok(token.access_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_requires_matching_state_and_accepts_split_request_line() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let sender = std::thread::spawn(move || {
            for request in [
                "GET /callback?code=wrong&state=other HTTP/1.1\r\n",
                "GET /callback?code=correct&state=expected HTTP/1.1\r\n",
            ] {
                let mut stream = TcpStream::connect(address).unwrap();
                let split = request.len() / 2;
                stream.write_all(&request.as_bytes()[..split]).unwrap();
                stream.write_all(&request.as_bytes()[split..]).unwrap();
                let mut response = String::new();
                stream.read_to_string(&mut response).unwrap();
                assert!(response.starts_with("HTTP/1.1"));
            }
        });
        let (mut first, _) = listener.accept().unwrap();
        assert!(read_callback(&mut first, "expected").unwrap().is_none());
        drop(first);
        let (mut second, _) = listener.accept().unwrap();
        let code = read_callback(&mut second, "expected")
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(code, "correct");
        drop(second);
        sender.join().unwrap();
    }
}
