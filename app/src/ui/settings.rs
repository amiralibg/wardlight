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
use crate::config::{AccentPref, LookPref, QuickKey, TerminalPref, ThemePref};
use wardlight_ssh::launch::Terminal;
use crate::biometric;
use wardlight_browser::setup::Browser;
use crate::state::{App, ChangeForm, PickFor, PickKind, PickRequest};
use crate::update::{CURRENT, Status};

fn section(ui: &mut Ui, s: &str) {
    let c = ui.color(Token::Foreground);
    ui.row().pad(Sides { left: 0.0, right: 0.0, top: 26.0, bottom: 8.0 }).show(|ui| kit::text(ui, kit::capital(s), TextRole::BodyStrong, Some(15.0), c));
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

fn capital_error(e: &str) -> String {
    format!("{}.", kit::capital(e).trim_end_matches('.'))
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
    if let Some(y) = app.settings_at.take() {
        let id = ui.scroll_id("settings");
        ui.scroll_to(id, y);
    }
    let before = app.settings.clone();
    let mut change = false;
    let mut choose_dir = false;
    let mut check_now = false;
    let mut open_update = false;
    let mut remember: Option<bool> = None;
    let demo = app.demo;
    let browsers_error = app.browsers.error.clone();
    let narrow = app.narrow;
    let backup_dir = app.backup_dir();
    let sensor = biometric::kind();
    let kdf = app.open().map(|o| o.session.kdf());
    let update_available = matches!(app.updater.status, Status::Available(_));
    let update_line = match &app.updater.status {
        Status::Available(r) => format!("{} is available", r.version),
        Status::UpToDate => "Up to date".to_owned(),
        Status::Checking => "Checking…".to_owned(),
        Status::Failed(_) => "The last check failed".to_owned(),
        _ => String::new(),
    };
    let agent_error = app.agent_error.clone();
    let agent_on = app.agent.is_some();
    let quick_error = app.quick_error.clone();
    let at_login = crate::desktop::login_item();
    let mut set_login: Option<bool> = None;
    let browsers: Vec<BrowserRow> = Browser::ALL.into_iter().filter(|b| b.installed()).map(|b| BrowserRow::of(app, b)).collect();
    let mut browser_do: Option<(Browser, BrowserDo)> = None;
    let s = &mut app.settings;
    let pad = Sides { left: if narrow { 16.0 } else { 40.0 }, right: if narrow { 16.0 } else { 40.0 }, top: 28.0, bottom: 30.0 };
    kit::panel(ui, |ui| {
        ui.scroll("settings").show(|ui| {
            kit::panel_column(ui, 760.0, pad, |ui| {
                let (fg, muted) = (ui.color(Token::Foreground), ui.color(Token::TextMuted));
                kit::text(ui, "Settings", TextRole::Heading1, None, fg);
                kit::small(ui, "Kept next to the vault. Nothing here is secret.", 12.0, muted);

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
                        let swatches = [
                            (AccentPref::Ward, 0xFFB547, "Light"),
                            (AccentPref::Blue, 0x3B82F6, "Blue"),
                            (AccentPref::Violet, 0x8B5CF6, "Violet"),
                            (AccentPref::Green, 0x22C55E, "Green"),
                            (AccentPref::Amber, 0xF59E0B, "Amber"),
                            (AccentPref::Rose, 0xF43F5E, "Rose"),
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
                        ui.row().pad(Sides { left: 6.0, right: 0.0, top: 0.0, bottom: 0.0 }).show(|ui| kit::small(ui, name, 11.0, muted));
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
                    label(ui, "Show single-key shortcuts next to actions", Some("Copy C, Show R, Copy code T"));
                }, |ui| {
                    ui.switch("", &mut s.key_hints);
                });

                section(ui, "security");
                kit::kv_row(ui, "auto-lock", |ui| {
                    kit::segmented(ui, &mut s.auto_lock_min, &[(1, "1 min"), (5, "5 min"), (10, "10 min"), (30, "30 min"), (0, "Never")]);
                }, |_| {});
                kit::kv_row(ui, "on sleep", |ui| label(ui, "Lock when the computer sleeps", None), |ui| {
                    ui.switch("", &mut s.lock_on_sleep);
                });
                kit::kv_row(ui, "clipboard", |ui| {
                    kit::segmented(ui, &mut s.clipboard_clear_s, &[(15, "15 s"), (30, "30 s"), (60, "60 s"), (0, "Never")]);
                    let muted = ui.color(Token::TextMuted);
                    kit::small(ui, "Only if it still holds what Wardlight copied", 11.5, muted);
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
                    let text = kdf.map(|k| format!("Argon2id, {} MiB, {} passes", k.m_cost_kib / 1024, k.t_cost)).unwrap_or_default();
                    kit::small(ui, text, 12.5, muted);
                }, |ui| {
                    if kit::key_chip(ui, "", "change…", false) {
                        change = true;
                    }
                });

                section(ui, "SSH");
                let restart = s.ssh_agent != agent_on;
                kit::kv_row(ui, "agent", |ui| {
                    let hint = match &agent_error {
                        Some(e) => capital_error(e),
                        None if restart => "Takes effect the next time Wardlight opens.".to_owned(),
                        None => "ssh and git use the keys in your vault, and each app asks first. No key files.".into(),
                    };
                    label(ui, "Use vault keys with ssh", Some(&hint));
                }, |ui| {
                    ui.switch("", &mut s.ssh_agent);
                });
                let terminals = Terminal::installed();
                if terminals.len() > 1 {
                    kit::kv_row(ui, "terminal", |ui| {
                        let mut opts = vec![(TerminalPref::Auto, "Automatic")];
                        for t in &terminals {
                            opts.push(match t {
                                Terminal::Ghostty => (TerminalPref::Ghostty, "Ghostty"),
                                Terminal::ITerm => (TerminalPref::ITerm, "iTerm"),
                                _ => (TerminalPref::Apple, "Terminal"),
                            });
                        }
                        kit::segmented(ui, &mut s.terminal, &opts);
                        if s.terminal == TerminalPref::Auto {
                            let muted = ui.color(Token::TextMuted);
                            kit::small(ui, format!("Opens {}", terminals[0].name()), 12.5, muted);
                        }
                    }, |_| {});
                }

                if crate::desktop::STAYS {
                    section(ui, "everywhere");
                    kit::kv_row(ui, "quick access", |ui| {
                        kit::segmented(ui, &mut s.quick_key, &[(QuickKey::ShiftCmdSpace, "⇧⌘ Space"), (QuickKey::OptSpace, "⌥ Space"), (QuickKey::Off, "Off")]);
                        let (c, text) = match &quick_error {
                            Some(e) => (ui.color(Token::Danger), e.as_str()),
                            None => (ui.color(Token::TextMuted), "Find a login or connect to a server from any app."),
                        };
                        kit::small(ui, text, 12.5, c);
                    }, |_| {});
                    kit::kv_row(ui, "at login", |ui| {
                        label(ui, "Open Wardlight when you log in", Some("It waits in the menu bar, locked, so ssh can always ask for a key."));
                    }, |ui| {
                        let mut on = at_login;
                        if !demo && ui.switch("", &mut on).changed() {
                            set_login = Some(on);
                        }
                    });
                }

                if !browsers.is_empty() {
                    section(ui, "browsers");
                    if let Some(e) = &browsers_error {
                        kit::note(ui, "triangle-alert", capital_error(e), true);
                    }
                    for b in &browsers {
                        if let Some(d) = browser_row(ui, b, demo) {
                            browser_do = Some((b.browser, d));
                        }
                    }
                }

                section(ui, "backups");
                kit::kv_row(ui, "schedule", |ui| {
                    let mut mode: u8 = if !s.backup.enabled { 0 } else if s.backup.every_hours >= 168 { 2 } else { 1 };
                    if kit::segmented(ui, &mut mode, &[(0, "Off"), (1, "Daily"), (2, "Weekly")]) {
                        s.backup.enabled = mode > 0;
                        s.backup.every_hours = if mode == 2 { 168 } else { 24 };
                    }
                }, |_| {});
                kit::kv_row(ui, "folder", |ui| kit::code_wrap(ui, tilde(&backup_dir), 13.0, fg), |ui| {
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
                        kit::small(ui, format!("Wardlight {CURRENT}"), 13.0, fg);
                        if !update_line.is_empty() {
                            kit::small(ui, update_line.clone(), 11.5, if update_available { kit::core(ui) } else { muted });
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
        // Touch ID on or off changes where the key is kept.
        if app.settings.biometric != before.biometric
            && let Err(e) = app.remember_key()
        {
            app.settings.biometric = before.biometric;
            app.save_settings();
            ui.toast(Toast::new("Couldn't change how the key is saved").description(e).danger());
        }
    }
    if let Some(on) = set_login
        && let Err(e) = crate::desktop::set_login_item(on)
    {
        ui.toast(Toast::new("Couldn't change that").description(e).danger());
    }
    if let Some((b, d)) = browser_do
        && let Err(e) = do_browser(app, b, d)
    {
        ui.toast(Toast::new(format!("Couldn't change {}", b.name())).description(e).danger());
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

struct BrowserRow {
    browser: Browser,
    /// Pointed at Wardlight.
    set_up: bool,
    /// Connected, and whether it was allowed.
    link: Option<bool>,
    old: bool,
}

impl BrowserRow {
    fn of(app: &App, browser: Browser) -> Self {
        let link = app.browsers.state(browser);
        // The demo has nothing set up, whoever is connected.
        let set_up = browser.is_set_up(&app.paths.home) || app.demo && link.is_some();
        Self { browser, set_up, link, old: app.browsers.is_old(browser) }
    }
}

pub enum BrowserDo {
    SetUp,
    Show,
    Allow,
    Off,
}

fn browser_row(ui: &mut Ui, b: &BrowserRow, demo: bool) -> Option<BrowserDo> {
    let name = b.browser.name();
    let mut act = None;
    let steps = match b.browser {
        Browser::Ardia => "In Ardia, open Settings › Profiles › Extensions, choose Load Unpacked Extension, and drag in the folder.",
        Browser::Chrome => "In Chrome, open chrome://extensions, turn on Developer mode, press Load unpacked, and drag in the folder.",
        Browser::Zen => "In Zen, set xpinstall.signatures.required to false in about:config. Then open about:addons, press the gear, choose Install Add-on From File, and drag in the file.",
    };
    let (title, hint) = match (b.set_up, b.link) {
        (true, Some(true)) if b.old && b.browser == Browser::Zen => ("Connected, with an older extension".to_owned(), "Install the new one over it: about:addons, the gear, Install Add-on From File."),
        (true, Some(true)) => (String::new(), ""),
        (true, Some(false)) => (format!("{name} is asking to fill logins"), ""),
        (true, None) => ("Waiting for its extension".into(), steps),
        (false, _) => (format!("Fill logins in {name}"), if demo { "Off for the demo vault." } else { "" }),
    };
    kit::kv_row(ui, name, |ui| {
        if b.set_up && b.link == Some(true) && title.is_empty() {
            let lit = kit::lit_text(ui);
            ui.row().gap(9).align(Align::Center).show(|ui| {
                kit::dot(ui, kit::Dot::Lit);
                kit::text(ui, "Connected", TextRole::BodyStrong, Some(14.0), lit);
            });
        } else {
            label(ui, &title, (!hint.is_empty()).then_some(hint));
        }
    }, |ui| {
        ui.scope(name, |ui| match (b.set_up, b.link) {
            (false, _) if demo => {}
            (false, _) => {
                if kit::key_chip(ui, "", "set up", false) {
                    act = Some(BrowserDo::SetUp);
                }
            }
            (true, link) => {
                if link == Some(false) && kit::key_chip(ui, "", "allow…", true) {
                    act = Some(BrowserDo::Allow);
                }
                if (link.is_none() || b.old) && kit::key_chip(ui, "", if b.browser == Browser::Zen { "show file" } else { "show folder" }, link.is_none()) {
                    act = Some(BrowserDo::Show);
                }
                if kit::key_chip(ui, "", "turn off", false) {
                    act = Some(BrowserDo::Off);
                }
            }
        });
    });
    act
}

pub fn do_browser(app: &mut App, b: Browser, what: BrowserDo) -> Result<(), String> {
    let data = app.paths.browsers.parent().ok_or("no data folder")?.to_path_buf();
    let home = app.paths.home.clone();
    match what {
        BrowserDo::SetUp => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let it = b.set_up(&home, &data, &exe).map_err(|e| e.to_string())?;
            crate::util::show_file(&it)
        }
        BrowserDo::Show => crate::util::show_file(&b.extension(&data)),
        BrowserDo::Allow => {
            app.browser_acts.extend(app.browsers.stranger(b));
            Ok(())
        }
        BrowserDo::Off => {
            b.take_down(&home).map_err(|e| e.to_string())?;
            if let Some(o) = app.open_mut() {
                o.vault.browsers.retain(|x| x.name != b.name());
                app.persist();
            }
            Ok(())
        }
    }
}

fn set_remember(ui: &mut Ui, app: &mut App, on: bool) {
    if on {
        app.settings.remember_device = true;
        if let Err(e) = app.remember_key() {
            app.settings.remember_device = false;
            ui.toast(Toast::new("Couldn't save the key").description(e).danger());
            return;
        }
    } else {
        app.forget_key();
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
                        kit::small(ui, "re-encrypting", 12.0, c);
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
    let mut changed = false;
    let Some(o) = app.open_mut() else { return };
    let Some(f) = o.prefs.change.as_mut() else { return };
    let Some(rx) = &f.job else { return };
    match rx.try_recv() {
        Ok(Ok(session)) => {
            changed = true;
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
    if changed {
        let _ = app.remember_key();
    }
}
