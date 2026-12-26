use crate::core::auth::Provider;

#[derive(Clone)]
pub enum AccountState {
    Unknown,
    Checking,
    Connected,
    Disconnected,
    Error(String),
}

pub enum AccountAction {
    Connect(Provider),
    Disconnect(Provider),
    Refresh,
}

pub fn show(
    ui: &mut egui::Ui,
    accounts: &[AccountState; 2],
    busy: &[bool; 2],
) -> Option<AccountAction> {
    ui.heading("Accounts");
    ui.label("Connect only when you want to upload a file for cloud editing.");
    ui.add_space(12.0);
    let mut action = None;
    for provider in Provider::ALL {
        let index = provider.index();
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.strong(provider.name());
                let status = match &accounts[index] {
                    AccountState::Unknown => "Status unknown",
                    AccountState::Checking => "Checking...",
                    AccountState::Connected => "Connected",
                    AccountState::Disconnected => "Not connected",
                    AccountState::Error(error) => error.as_str(),
                };
                ui.label(status);
            });
            if busy[index] {
                ui.label("Working...");
            } else if matches!(accounts[index], AccountState::Connected) {
                if ui.button("Disconnect").clicked() {
                    action = Some(AccountAction::Disconnect(provider));
                }
            } else if ui.button("Connect").clicked() {
                action = Some(AccountAction::Connect(provider));
            }
        });
        ui.add_space(8.0);
    }
    if ui.button("Refresh status").clicked() {
        action = Some(AccountAction::Refresh);
    }
    action
}
