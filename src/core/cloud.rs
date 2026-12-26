use reqwest as _;

pub enum Provider {
    GoogleDrive,
    Microsoft365,
}

// v0.1 opens a cloud editor for manual upload; direct upload is planned for v0.3.
pub fn open_fallback(provider: Provider) -> Result<(), String> {
    let url = match provider {
        Provider::GoogleDrive => "https://drive.google.com/drive/my-drive",
        Provider::Microsoft365 => "https://www.microsoft365.com/",
    };
    open::that(url).map_err(|error| error.to_string())
}
