# khoai-office

Native read-only Office viewer with optional one-way cloud editing.

## Cloud accounts

Cloud login is optional. Configure one or both public desktop OAuth client IDs
in the environment before starting the app:

```sh
export KHOAI_GOOGLE_CLIENT_ID="your-google-desktop-client-id"
export KHOAI_MICROSOFT_CLIENT_ID="your-microsoft-public-client-id"
```

For Google, enable the Drive API and create a Desktop OAuth client with the
`drive.file` scope. For Microsoft, register a public mobile/desktop client
with delegated `Files.ReadWrite` permission and the loopback redirect URI
`http://localhost/callback`. The operating system keyring stores each
provider's refresh token independently. Connect or disconnect accounts in
Settings, or connect when prompted by Edit on Cloud.

Edit on Cloud uploads a copy and opens the returned browser link. If upload
fails, choose a manual-upload option to open the provider and the local file's
folder. Local documents are not changed by cloud edits.
