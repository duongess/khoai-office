# khoai-office Specification

## 1. Overview
`khoai-office` is a lightweight, native Linux desktop application built in Rust for fast, read-only viewing of Microsoft Office documents and common document utilities. Instead of attempting to replicate a full Office editor, it focuses on instant startup, low memory usage, a unified toolkit, and one-way handoff to cloud editors (Google Drive / Docs or Microsoft OneDrive / 365) when full editing is needed.

## 2. Goals & Non-Goals

### Goals
- **Instant Read-Only Viewing:** Open `.xlsx`, `.xls`, `.ods`, `.csv`, `.docx`, and `.pptx` files quickly without launching a heavy office suite.
- **Unified Document Toolkit:** Bundle practical, lightweight tools (data export, image extraction, PDF utilities, format conversion) into a single binary.
- **One-Way Cloud Editing:** Provide an "Edit on Cloud" action to upload the active file to Google Drive or OneDrive and open it directly in the browser for editing, with no two-way sync complexity.
- **Optional Cloud Auth (Lazy Login):** Never block offline viewing with a mandatory login screen; authenticate only when the user chooses to connect an account or clicks "Edit on Cloud".
- **Native Linux Experience:** Low RAM footprint, clean packaging (`.deb` / standalone binary), and full Vietnamese Unicode rendering.

### Non-Goals
- Full WYSIWYG document, spreadsheet, or presentation editing on desktop.
- Pixel-perfect rendering of complex Microsoft Office layouts (SmartArt, macros, floating shapes, complex pagination).
- Two-way cloud synchronization or local file overwriting from cloud edits.

## 3. Core Features

### 3.1 File Viewer (Read-Only)
- **Spreadsheets (`.xlsx`, `.xls`, `.ods`, `.csv`):**
  - Multi-sheet tab switching.
  - Virtualized table scrolling for large datasets.
  - Basic keyword search / row filtering.
- **Documents (`.docx`):**
  - Clean text extraction preserving headings, paragraphs, and simple tables.
  - In-document search (`Ctrl+F`) and text copy.
- **Presentations (`.pptx`):**
  - Slide-by-slide text and embedded image preview.
- **Fallback / External Open:**
  - Quick button to launch the current file in an installed local app (e.g., LibreOffice / ONLYOFFICE).

### 3.2 Edit on Cloud (One-Way Upload)
- **Supported Providers:**
  - **Google Drive** (Google Drive API v3 multipart upload -> open `webViewLink`).
  - **Microsoft OneDrive** (Microsoft Graph API upload -> open web editor URL).
- **Onboarding & Auth Flow (Lazy Login):**
  - First launch goes directly to the viewer with no login gate.
  - Users can connect either Google, Microsoft, or both independently via **Settings / Accounts** or directly when clicking **Edit on Cloud**.
  - Uses **OAuth 2.0 + PKCE** with a temporary local loopback callback server (`127.0.0.1:0`) so no hardcoded client secret is required.
  - Stores `refresh_token` securely in the OS keyring (GNOME Keyring / Secret Service via `keyring`).
  - Subsequent clicks reuse the stored token, upload in a background thread, and open the returned editor link in the default browser.
- **Unauthenticated Fallback:**
  - If no account is connected or upload fails, provide an option to open Google Drive / Microsoft 365 in the browser and reveal the local file folder for drag-and-drop.

### 3.3 Built-in Tools Tab
- **Export:** Convert spreadsheets to `.csv` or `.json`.
- **Asset Extraction:** Extract embedded images from `.docx` / `.pptx` / `.xlsx` into a target directory.
- **PDF Conversion:** Convert Office documents to PDF via headless LibreOffice (`soffice --headless --convert-to pdf`) when installed on the host.
- **Document Info / Stats:** Show basic metadata (sheet count, row/column count, word count, embedded file count).

## 4. Technical Stack
- **Language:** Rust (2021 edition)
- **GUI Framework:** `eframe` + `egui` + `egui_extras` (`TableBuilder` for virtualized grids)
- **File Parsing:**
  - `calamine` for `.xlsx`, `.xls`, `.ods`
  - `zip` + `quick-xml` for OOXML (`.docx`, `.pptx`)
  - `csv` + `serde_json` for CSV/JSON parsing and export
- **Desktop & System Integration:**
  - `rfd` for native Linux file dialogs
  - `open` for launching URLs and local apps
  - `keyring` for storing OAuth tokens securely
- **Networking & OAuth:**
  - `reqwest` (with `blocking`, `json`, `multipart`)
  - Local loopback HTTP listener (`std::net::TcpListener`) for OAuth 2.0 + PKCE callback

## 5. Project Structure
```text
khoai-office/
├── Cargo.toml
├── SPEC.md
└── src/
    ├── main.rs            # App entry point, eframe setup, Vietnamese font loading
    ├── app.rs             # Top-level state, toolbar, tab switching, background task polling
    ├── core/
    │   ├── mod.rs
    │   ├── xlsx.rs        # Spreadsheet reader and CSV/JSON exporter
    │   ├── docx.rs        # DOCX zip + XML parser
    │   ├── pptx.rs        # PPTX slide parser and image extractor
    │   ├── converter.rs   # Optional headless LibreOffice PDF converter
    │   ├── auth.rs        # OAuth 2.0 + PKCE flow and keyring token storage
    │   └── cloud.rs       # One-way upload to Google Drive / OneDrive + browser fallback
    └── ui/
        ├── mod.rs
        ├── viewer.rs      # Table, text, and slide views with search bar
        ├── tools.rs       # Export, extract, convert, and metadata panels
        └── settings.rs    # Optional Google / Microsoft account connection UI

```

## 6. Architecture & Constraints

* **Non-blocking UI:** Large file parsing, extraction, conversion, OAuth callbacks, and cloud uploads run on background threads (`std::thread::spawn` + `std::sync::mpsc`) so the UI thread stays responsive.
* **Read-Only Safety:** Original input files are never modified in place. All exports write to a new user-selected path.
* **Font Support:** Bundle or load a Unicode-capable sans-serif font (e.g., `Noto Sans`) at startup to render Vietnamese text accurately.
* **Graceful Degradation:** Optional external dependencies (LibreOffice for PDF conversion, OAuth credentials for cloud upload) fail gracefully with clear status messages.

## 7. Milestones

1. **v0.1 (MVP):**
* Window shell with toolbar, `rfd` file picker, and "Edit on Cloud" browser fallback.
* Read-only `.xlsx`/`.csv` viewer with virtualized table and sheet tabs.
* Basic `.docx` text reader.


2. **v0.2 (Daily Driver):**
* `.pptx` slide text & image preview.
* Search bar (`Ctrl+F`) across viewers.
* Tools tab: export CSV/JSON, extract embedded images, PDF conversion via LibreOffice.


3. **v0.3 (Cloud Integration & Packaging):**
* Optional OAuth 2.0 + PKCE login (`auth.rs`) with `keyring` persistence.
* One-way upload to Google Drive and Microsoft OneDrive (`cloud.rs`).
* Settings panel (`settings.rs`) to connect/disconnect accounts.
* CLI argument support (`khoai-office path/to/file.xlsx`) and `.deb` packaging for Ubuntu/Debian.