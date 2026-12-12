//! Settings (v2-settings): appearance, security, backups, updates.
//!
//! Everything here lives in settings.json next to the vault: readable before
//! unlock, nothing secret. Each change is saved immediately.

use std::sync::mpsc;

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Size, Style};
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Color, Ease, Key, Sides, TextRole, Token, Ui, vec2};
use wardlight_vault::KdfParams;
use zeroize::Zeroizing;

use super::kit;
use super::keys::tilde;
use crate::config::{AccentPref, LookPref, ThemePref};
use crate::biometric;
use crate::keychain;
use crate::state::{App, ChangeForm, PickFor, PickKind, PickRequest};
use crate::update::{CURRENT, Status};

fn section(ui: &mut Ui, s: &str) {
    let c = ui.color(Token::TextMuted);
    ui.row().pad(Sides { left: 0.0, right: 0.0, top: 22.0, bottom: 6.0 }).show(|ui| kit::mono(ui, s.to_uppercase(), 10.5, c));
}

/// Body text with a muted hint below it.
fn label(ui: &mut Ui, text: &str, hint: Option<&str>) {
    let fg = ui.color(Token::Foreground);
    let st = ui.text_style(TextRole::Body);
    ui.text_leaf(text.to_owned(), st, fg, true, false, Style { width: Size::FILL, ..Style::default() });
    if let Some(h) = hint {
        let muted = ui.color(Token::TextMuted);
        let mut st = ui.text_style(TextRole::Body);
        st.size = 12.0;
        st.line_height = 17.0;
        ui.text_leaf(h.to_owned(), st, muted, true, false, Style { width: Size::FILL, ..Style::default() });
    }
}

/// A round accent swatch; a ring around the selected one. Returns true when clicked.
fn swatch(ui: &mut Ui, key: &str, color: Color, on: bool) -> bool {
    let id = ui.make_id(("swatch", key));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.2, Ease::Out);
    let ring = ui.color(Token::Foreground);
    let hov = ui.color(Token::Border);
    ui.leaf(
        Style::default(),
        vec2(28.0, 28.0),
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        Some(Box::new(move |cx, r| {
            let c = r.center();
            cx.painter.circle(c, 9.5, color, 0.0, Color::TRANSPARENT);
            if on {
                cx.painter.circle(c, 13.0, Color::TRANSPARENT, 1.5, ring);
            } else if hover > 0.01 {
                cx.painter.circle(c, 13.0, Color::TRANSPARENT, 1.0, hov.with_alpha(hover));
            }
        })),
    );
    ix.clicked
}

pub fn view(ui: &mut Ui, app: &mut App) {
    if let Some(Some(dir)) = app.take_picked(PickFor::BackupDir) {
        app.settings.backup.dir = Some(dir);
        app.settings.backup.last = None;
        app.save_settings();
    }
    poll_change(ui, app);
    let before = app.settings.clone();
    let mut change = false;
    let mut choose_dir = false;
    let mut check_now = false;
    let mut open_update = false;
    let mut remember: Option<bool> = None;
    let demo = app.demo;
    let narrow = app.narrow;
    let backup_dir = app.backup_dir();
    let sensor = biometric::kind();
    let kdf = app.open().map(|o| o.session.kdf());
    let update_available = matches!(app.updater.status, Status::Available(_));
    let update_line = match &app.updater.status {
        Status::Available(r) => format!("{} is available", r.version),
        Status::UpToDate => "up to date".to_owned(),
        Status::Checking => "checking…".to_owned(),
        Status::Failed(_) => "the last check failed".to_owned(),
        _ => String::new(),
    };
    let s = &mut app.settings;
    let pad = Sides { left: if narrow { 16.0 } else { 40.0 }, right: if narrow { 16.0 } else { 40.0 }, top: 28.0, bottom: 30.0 };
    kit::panel(ui, |ui| {
        ui.scroll("settings").show(|ui| {
            kit::panel_column(ui, 760.0, pad, |ui| {
                let (fg, muted) = (ui.color(Token::Foreground), ui.color(Token::TextMuted));
                kit::text(ui, "Settings", TextRole::Heading1, None, fg);
                kit::mono(ui, "stored next to the vault, readable before unlock · nothing secret here", 12.0, muted);

                section(ui, "appearance");
                kit::kv_row(ui, "theme", |ui| {
                    kit::segmented(ui, &mut s.theme, &[(ThemePref::System, "System"), (ThemePref::Light, "Light"), (ThemePref::Dark, "Dark")]);
                }, |_| {});
                kit::kv_row(ui, "look", |ui| {
                    kit::segmented(
                        ui,
                        &mut s.look,
                        &[(LookPref::Native, "Native"), (LookPref::Lumen, "Lumen"), (LookPref::Mac, "macOS"), (LookPref::Windows, "Windows"), (LookPref::Gnome, "GNOME")],
                    );
                }, |_| {});
                kit::kv_row(ui, "accent", |ui| {
                    ui.row().gap(4).align(Align::Center).show(|ui| {
                        let dark = ui.mode() == lumen_gpui::lumen_core::Mode::Dark;
                        let swatches = [
                            (AccentPref::Ward, if dark { 0xAEBBFF } else { 0x25306A }, "ward"),
                            (AccentPref::Blue, 0x3B82F6, "blue"),
                            (AccentPref::Violet, 0x8B5CF6, "violet"),
                            (AccentPref::Green, 0x22C55E, "green"),
                            (AccentPref::Amber, 0xF59E0B, "amber"),
                            (AccentPref::Rose, 0xF43F5E, "rose"),
                        ];
                        let mut name = "";
                        for (pref, hex, n) in swatches {
                            if pref == s.accent {
                                name = n;
                            }
                            if swatch(ui, n, Color::hex(hex), pref == s.accent) {
                                s.accent = pref;
                            }
                        }
                        let muted = ui.color(Token::TextMuted);
                        ui.row().pad(Sides { left: 6.0, right: 0.0, top: 0.0, bottom: 0.0 }).show(|ui| kit::mono(ui, name, 11.0, muted));
                    });
                }, |_| {});
                kit::kv_row(ui, "translucency", |ui| {
                    let hint = if cfg!(target_os = "linux") {
                        "The desktop shows through the sidebar and lists. Needs a compositor; blur where it supports it."
                    } else {
                        "The desktop shows through the sidebar and lists, blurred. Detail panels stay solid."
                    };
                    label(ui, "Translucent window", Some(hint));
                }, |ui| {
                    ui.switch("", &mut s.translucent);
                });
                kit::kv_row(ui, "key hints", |ui| {
                    label(ui, "Show single-key shortcuts next to actions", Some("C copy, T code, R reveal…"));
                }, |ui| {
                    ui.switch("", &mut s.key_hints);
                });

                section(ui, "security");
                kit::kv_row(ui, "auto-lock", |ui| {
                    kit::segmented(ui, &mut s.auto_lock_min, &[(1, "1 min"), (5, "5 min"), (10, "10 min"), (30, "30 min"), (0, "never")]);
                }, |_| {});
                kit::kv_row(ui, "on sleep", |ui| label(ui, "Lock when the computer sleeps", None), |ui| {
                    ui.switch("", &mut s.lock_on_sleep);
                });
                kit::kv_row(ui, "clipboard", |ui| {
                    kit::segmented(ui, &mut s.clipboard_clear_s, &[(15, "15 s"), (30, "30 s"), (60, "60 s"), (0, "never")]);
                    let muted = ui.color(Token::TextMuted);
                    kit::mono(ui, "cleared only if it still holds what Wardlight copied", 11.5, muted);
                }, |_| {});
                let store_name = if cfg!(target_os = "macos") {
                    "the macOS Keychain"
                } else if cfg!(target_os = "windows") {
                    "Windows Credential Manager"
                } else {
                    "the Secret Service keyring"
                };
                kit::kv_row(ui, "this device", |ui| {
                    label(
                        ui,
                        &format!("Remember the vault key in {store_name}"),
                        Some(if demo { "Off for the demo vault." } else { "Unlock without typing. Your master password itself is never stored." }),
                    );
                }, |ui| {
                    let mut on = s.remember_device;
                    if !demo && ui.switch("", &mut on).changed() {
                        remember = Some(on);
                    }
                });
                // Shown when the device has a sensor, or to turn it off if
                // it was on and the sensor went away.
                if let Some(kind) = sensor.or(s.biometric.then_some(biometric::Kind::Fingerprint)) {
                    let gated = s.remember_device && !demo;
                    kit::kv_row(ui, "fingerprint", |ui| {
                        let hint = if demo {
                            "Off for the demo vault."
                        } else if !gated {
                            "Turn on “this device” first: the key it unlocks is the one kept there."
                        } else if sensor.is_none() {
                            "No sensor right now. The lock screen asks for your master password instead."
                        } else {
                            "Replaces the keychain button on the lock screen. Your master password always works."
                        };
                        label(ui, &kind.unlock_phrase(), Some(hint));
                    }, |ui| {
                        let mut on = s.biometric && gated;
                        if ui.switch("", &mut on).disabled(!gated).changed() {
                            s.biometric = on;
                        }
                    });
                }
                kit::kv_row(ui, "master password", |ui| {
                    let text = kdf.map(|k| format!("argon2id · {} MiB · {} passes", k.m_cost_kib / 1024, k.t_cost)).unwrap_or_default();
                    kit::mono(ui, text, 12.5, muted);
                }, |ui| {
                    if kit::key_chip(ui, "", "change…", false) {
                        change = true;
                    }
                });

                section(ui, "backups");
                kit::kv_row(ui, "schedule", |ui| {
                    let mut mode: u8 = if !s.backup.enabled { 0 } else if s.backup.every_hours >= 168 { 2 } else { 1 };
                    if kit::segmented(ui, &mut mode, &[(0, "off"), (1, "daily"), (2, "weekly")]) {
                        s.backup.enabled = mode > 0;
                        s.backup.every_hours = if mode == 2 { 168 } else { 24 };
                    }
                }, |_| {});
                kit::kv_row(ui, "folder", |ui| kit::mono_wrap(ui, tilde(&backup_dir), 13.0, fg), |ui| {
                    if kit::key_chip(ui, "", "choose…", false) {
                        choose_dir = true;
                    }
                });
                kit::kv_row(ui, "keep", |ui| {
                    kit::segmented(ui, &mut s.backup.keep, &[(5, "5"), (10, "10"), (30, "30")]);
                }, |_| {});

                section(ui, "updates");
                kit::kv_row(ui, "version", |ui| {
                    ui.row().gap(10).align(Align::Center).show(|ui| {
                        kit::mono(ui, format!("Wardlight {CURRENT}"), 13.0, fg);
                        if !update_line.is_empty() {
                            kit::mono(ui, update_line.clone(), 11.5, if update_available { kit::core(ui) } else { muted });
                        }
                    });
                }, |ui| {
                    if update_available {
                        if kit::key_chip(ui, "", "install…", true) {
                            open_update = true;
                        }
                    } else if kit::key_chip(ui, "", "check now", false) {
                        check_now = true;
                    }
                });
                kit::kv_row(ui, "automatically", |ui| {
                    label(ui, "Check GitHub for new releases", Some("After launch and every six hours. Only asks api.github.com for the latest release."));
                }, |ui| {
                    ui.switch("", &mut s.check_updates);
                });
            });
        });
    });
    if app.settings != before {
        app.save_settings();
    }
    if let Some(on) = remember {
        set_remember(ui, app, on);
    }
    if choose_dir {
        let dir = app.backup_dir();
        app.pick = Some(PickRequest::new(PickFor::BackupDir, PickKind::Folder, "Folder for scheduled backups").dir(dir.parent().map(|p| p.to_path_buf())));
    }
    if open_update {
        app.updater.dialog = true;
    } else if check_now {
        app.updater.check_now();
    }
    if change && let Some(o) = app.open_mut() {
        o.prefs.change = Some(ChangeForm {
            current: Zeroizing::default(),
            new: Zeroizing::default(),
            confirm: Zeroizing::default(),
            error: None,
            job: None,
            focus: 2,
        });
    }
    change_dialog(ui, app);
}

fn set_remember(ui: &mut Ui, app: &mut App, on: bool) {
    let path = app.file.path().to_path_buf();
    if on {
        let Some(raw) = app.open().map(|o| o.session.key().to_raw()) else { return };
        match keychain::store(&path, &raw) {
            Ok(()) => app.settings.remember_device = true,
            Err(e) => {
                ui.toast(Toast::new("Couldn't save the key").description(e).danger());
                return;
            }
        }
    } else {
        keychain::forget(&path);
        app.settings.remember_device = false;
        app.settings.biometric = false;
    }
    app.save_settings();
}

fn change_dialog(ui: &mut Ui, app: &mut App) {
    let file = app.file.clone();
    let Some(o) = app.open_mut() else { return };
    let vault = o.vault.clone();
    let Some(f) = o.prefs.change.as_mut() else { return };
    let busy = f.job.is_some();
    let mut open = true;
    let mut submit = false;
    ui.dialog("change-master", &mut open)
        .title("Change the master password")
        .description("The vault is re-encrypted with a key derived from the new password.")
        .width(500.0)
        .dismissible(!busy)
        .show(|ui| {
            ui.column().fill_width().gap(12).show(|ui| {
                let r = ui.password_input(&mut f.current).label("Current password").disabled(busy).fill_width().id("chg-current").show();
                if f.focus > 0 {
                    ui.request_focus(r.id.with("edit"));
                    f.focus -= 1;
                    ui.request_repaint_after(0.0);
                }
                ui.password_input(&mut f.new).label("New password").strength(true).disabled(busy).fill_width().id("chg-new");
                ui.password_input(&mut f.confirm).label("Confirm").disabled(busy).fill_width().id("chg-confirm");
                kit::note(
                    ui,
                    "triangle-alert",
                    "The three .bak copies next to the vault and backups made before now still open with the old password. Scheduled backups after this use the new one.",
                    false,
                );
                if let Some(e) = &f.error {
                    kit::note(ui, "triangle-alert", e.clone(), true);
                }
                ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                    if busy {
                        let core = kit::core(ui);
                        let now = ui.time();
                        kit::tick_ring(ui, 24.0, ((now * 24.0) % 30.0) as f32, core, None, 0.0);
                        let c = ui.color(Token::TextSecondary);
                        kit::mono(ui, "re-encrypting", 12.0, c);
                        ui.request_repaint_after(1.0 / 30.0);
                    }
                    ui.spacer();
                    if !busy && kit::key_chip(ui, "esc", "cancel", false) {
                        ui.close_layer();
                    }
                    if !busy && kit::key_chip(ui, "↵", "change password", true) {
                        submit = true;
                    }
                });
            });
        });
    if open && !busy && ui.key_pressed(Key::Enter) {
        submit = true;
    }
    if submit {
        if f.new.chars().count() < 8 {
            f.error = Some("Use at least 8 characters. A few random words work well.".into());
        } else if *f.new != *f.confirm {
            f.error = Some("The two new passwords don't match.".into());
        } else if *f.new == *f.current {
            f.error = Some("That's the password you have now.".into());
        } else {
            let (tx, rx) = mpsc::channel();
            let (cur, new) = (Zeroizing::new(f.current.as_str().to_owned()), Zeroizing::new(f.new.as_str().to_owned()));
            // Check the current password, then re-encrypt: two Argon2 runs, off the UI thread.
            std::thread::spawn(move || {
                let res = file.unlock(&cur).and_then(|_| file.change_password(&vault, &new, KdfParams::DEFAULT));
                let _ = tx.send(res);
            });
            f.job = Some(rx);
            f.error = None;
        }
    }
    if !open {
        o.prefs.change = None;
    }
}

fn poll_change(ui: &mut Ui, app: &mut App) {
    let remember = app.settings.remember_device && !app.demo;
    let path = app.file.path().to_path_buf();
    let Some(o) = app.open_mut() else { return };
    let Some(f) = o.prefs.change.as_mut() else { return };
    let Some(rx) = &f.job else { return };
    match rx.try_recv() {
        Ok(Ok(session)) => {
            if remember {
                let _ = keychain::store(&path, &session.key().to_raw());
            }
            o.session = session;
            o.prefs.change = None;
            o.saved_at = wardlight_vault::time::now_ms();
            o.save_error = None;
            ui.toast(Toast::new("Master password changed").success());
        }
        Ok(Err(e)) => {
            f.job = None;
            f.current = Zeroizing::default();
            f.error = Some(match e {
                wardlight_vault::Error::WrongPassword => "The current password isn't right.".into(),
                other => other.to_string(),
            });
        }
        Err(mpsc::TryRecvError::Empty) => ui.request_repaint_after(0.1),
        Err(mpsc::TryRecvError::Disconnected) => f.job = None,
    }
}
