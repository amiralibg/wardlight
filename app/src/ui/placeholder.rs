//! Sections whose screens are still being designed. They say so plainly
//! instead of faking functionality.

use lumen_gpui::lumen_core::{Align, Justify, Ui};

use super::kit;
use crate::state::Section;

pub fn view(ui: &mut Ui, section: Section) {
    kit::panel(ui, |ui| {
        ui.column().fill().justify(Justify::Center).align(Align::Center).pad(40).show(|ui| {
            let (icon, title, body) = match section {
                Section::SshKeys => ("key-round", "SSH keys", "Generate, import and export keys. This screen is being designed next."),
                Section::SshHosts => {
                    ("server", "SSH hosts", "Hosts, jump hosts and ~/.ssh/config sync. This screen is being designed next.")
                }
                Section::Backups => {
                    ("archive", "Backups", "Encrypted exports, imports and scheduled backups. This screen is being designed next.")
                }
                Section::Settings => {
                    ("sliders-horizontal", "Settings", "Theme, look, auto-lock and clipboard. This screen is being designed next.")
                }
                Section::Passwords => ("key", "Passwords", ""),
            };
            ui.empty_state(icon, title).description(body).bordered(false).show();
        });
    });
}
