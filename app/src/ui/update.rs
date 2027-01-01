//! The update dialog (Wardlight → Check for Updates…, the palette, or the
//! status bar's "update available").

use lumen_gpui::lumen_core::{Align, Key, Token, Ui};

use super::kit;
use crate::state::App;
use crate::update::{self, CURRENT, Status};

const RELEASES: &str = "https://github.com/amiralibg/wardlight/releases";

fn spinner(ui: &mut Ui, text: &str) {
    let now = ui.time();
    let core = kit::core(ui);
    ui.row().gap(10).align(Align::Center).show(|ui| {
        kit::tick_ring(ui, 28.0, ((now * 24.0) % 30.0) as f32, core, None, 0.0);
        let c = ui.color(Token::TextSecondary);
        kit::small(ui, text, 12.0, c);
    });
    ui.request_repaint_after(1.0 / 30.0);
}

pub fn dialog(ui: &mut Ui, app: &mut App) {
    if !app.updater.dialog {
        return;
    }
    let status = app.updater.status.clone();
    let busy = matches!(status, Status::Installing(_) | Status::Ready(_));
    let self_install = update::can_self_install();
    let mut open = true;
    let mut install = false;
    let mut page: Option<String> = None;
    let title = match &status {
        Status::Available(r) => format!("Wardlight {} is available", r.version),
        Status::Installing(r) => format!("Installing Wardlight {}", r.version),
        Status::Ready(_) => "Restarting…".to_owned(),
        Status::UpToDate => "You're up to date".to_owned(),
        Status::Failed(_) => "Couldn't update".to_owned(),
        Status::Checking | Status::Idle => "Checking for updates".to_owned(),
    };
    ui.dialog("update", &mut open).title(title).width(500.0).dismissible(!busy).show(|ui| {
        ui.column().fill_width().gap(12).show(|ui| {
            let sec = ui.color(Token::TextSecondary);
            match &status {
                Status::Checking | Status::Idle => spinner(ui, "asking GitHub for the latest release"),
                Status::UpToDate => kit::para(ui, format!("Wardlight {CURRENT} is the latest version."), sec),
                Status::Available(r) => {
                    kit::para(ui, format!("You have {CURRENT}."), sec);
                    if !r.notes.is_empty() {
                        let notes: String = r.notes.chars().take(1500).collect();
                        let lines = notes.lines().count().max(1) as f32;
                        ui.scroll("update-notes").height((lines * 20.0 + 24.0).min(220.0)).show(|ui| kit::code_block(ui, notes));
                    }
                    if !self_install {
                        let why = if cfg!(target_os = "macos") {
                            "This copy can't replace itself (it isn't an app in a folder you can write to), so download the new version instead."
                        } else {
                            "Download the new version from the release page and install it over this one."
                        };
                        kit::note(ui, "triangle-alert", why, false);
                    }
                }
                Status::Installing(_) => spinner(ui, "downloading, checking the SHA-256 and the signature"),
                Status::Ready(_) => spinner(ui, "the new version opens in a moment"),
                Status::Failed(e) => kit::note(ui, "triangle-alert", e.clone(), true),
            }
            ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                ui.spacer();
                if !busy && kit::key_chip(ui, "esc", if matches!(status, Status::Available(_)) { "later" } else { "close" }, false) {
                    ui.close_layer();
                }
                match &status {
                    Status::Available(r) if self_install => {
                        if kit::key_chip(ui, "↵", "install and restart", true) {
                            install = true;
                        }
                        if kit::key_chip(ui, "", "release notes", false) {
                            page = Some(r.page.clone());
                        }
                    }
                    Status::Available(r) => {
                        if kit::key_chip(ui, "↵", "open the release page", true) {
                            page = Some(r.page.clone());
                        }
                    }
                    Status::Failed(_) => {
                        if kit::key_chip(ui, "", "open the release page", false) {
                            page = Some(RELEASES.to_owned());
                        }
                    }
                    _ => {}
                }
            });
        });
    });
    if open && ui.key_pressed(Key::Enter)
        && let Status::Available(r) = &status
    {
        if self_install {
            install = true;
        } else {
            page = Some(r.page.clone());
        }
    }
    if install {
        app.updater.install();
    }
    if let Some(url) = page {
        let _ = crate::util::open_url(&url);
    }
    if !open {
        app.updater.dialog = false;
    }
}
