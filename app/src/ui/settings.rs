//! Settings: appearance, security, extensions & system apps, backups and updates.
//!
//! Everything here lives in settings.json next to the vault: readable before
//! unlock, nothing secret. Each change is saved immediately.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Color, Ease, Key, Sides, TextRole, Token, Ui, vec2};
use wardlight_browser::setup::{Browser, Family};
use wardlight_ssh::launch::Terminal;
use wardlight_vault::KdfParams;
use zeroize::Zeroizing;

use super::keys::tilde;
use super::kit;
use crate::biometric;
use crate::config::{AccentPref, LookPref, QuickKey, TerminalPref, ThemePref};
use crate::state::{App, ChangeForm, PickFor, PickKind, PickRequest, Section, SettingsTab};
use crate::update::{CURRENT, Status};

fn section(ui: &mut Ui, s: &str, hint: Option<&str>) {
    let fg = ui.color(Token::Foreground);
    let muted = ui.color(Token::TextMuted);
    ui.column().fill_width().gap(3).pad(Sides { left: 0.0, right: 0.0, top: 24.0, bottom: 8.0 }).show(|ui| {
        kit::text(ui, kit::capital(s), TextRole::BodyStrong, Some(15.0), fg);
        if let Some(h) = hint {
            kit::wrap_text(ui, h, 12.5, muted);
        }
    });
}

/// Body text with a muted hint below it.
fn label(ui: &mut Ui, text: &str, hint: Option<&str>) {
    let fg = ui.color(Token::Foreground);
    let st = ui.text_style(TextRole::Body);
    ui.text_leaf(text.to_owned(), st, fg, true, false, Style { width: Size::FILL, ..Style::default() });
    if let Some(h) = hint {
        let muted = ui.color(Token::TextMuted);
        let mut st = ui.text_style(TextRole::Body);
        st.size = 12.5;
        st.line_height = 18.0;
        ui.text_leaf(h.to_owned(), st, muted, true, false, Style { width: Size::FILL, ..Style::default() });
    }
}

fn capital_error(e: &str) -> String {
    format!("{}.", kit::capital(e).trim_end_matches('.'))
}

/// A subtle card for step-by-step setup guides and copyable snippets.
fn guide_box(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    let bg = ui.color(Token::Background);
    let line = ui.color(Token::BorderSubtle);
    ui.row().fill_width().pad(Sides { left: 0.0, right: 0.0, top: 0.0, bottom: 14.0 }).show(|ui| {
        ui.begin(
            Style { dir: Dir::Column, width: Size::FILL, pad: Sides::xy(16.0, 14.0), gap: 10.0, ..Style::default() },
            None,
            Sense::NONE,
            CursorIcon::Default,
            false,
            Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(12.0), bg, 1.0, line))),
        );
        f(ui);
        ui.end();
    });
}

/// One numbered step inside a guide card.
fn step(ui: &mut Ui, n: usize, text: &str) {
    let muted = ui.color(Token::TextMuted);
    let sec = ui.color(Token::TextSecondary);
    ui.row().fill_width().gap(10).align(Align::Start).show(|ui| {
        ui.column().width(18.0).show(|ui| kit::text(ui, format!("{n}."), TextRole::BodyStrong, Some(12.5), muted));
        kit::wrap_text(ui, text, 12.5, sec);
    });
}

/// A copyable mono snippet inside a guide card.
fn snippet(
    ui: &mut Ui,
    id: &'static str,
    title: &str,
    code: &str,
    copied: Option<(&'static str, f64)>,
    out: &mut Option<(&'static str, String)>,
) {
    let fg = ui.color(Token::Foreground);
    let line = ui.color(Token::BorderSubtle);
    let surface = ui.color(Token::Surface);
    let sec = ui.color(Token::TextSecondary);
    let is_done = kit::is_copied(ui, copied, id);
    ui.column().fill_width().gap(6).show(|ui| {
        ui.row().fill_width().align(Align::Center).gap(8).show(|ui| {
            kit::text(ui, title, TextRole::BodyStrong, Some(12.5), fg);
            ui.spacer();
            ui.scope(id, |ui| {
                if kit::key_chip_copied(ui, "", "copy", false, is_done) {
                    *out = Some((id, code.to_owned()));
                }
            });
        });
        ui.begin(
            Style { width: Size::FILL, pad: Sides::xy(12.0, 9.0), ..Style::default() },
            None,
            Sense::NONE,
            CursorIcon::Default,
            false,
            Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(8.0), surface, 1.0, line))),
        );
        let mut st = ui.text_style(TextRole::Mono);
        st.size = 11.5;
        st.line_height = 18.0;
        ui.text_leaf(code.to_owned(), st, sec, true, false, Style { width: Size::FILL, ..Style::default() });
        ui.end();
    });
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
    let mut tab = app.open().map(|o| o.prefs.tab).unwrap_or_default();
    let tab_before = tab;
    let guides: HashSet<&'static str> = app.open().map(|o| o.prefs.guides.clone()).unwrap_or_default();
    let copied = app.open().and_then(|o| o.prefs.copied);
    let mut toggle_guide: Option<&'static str> = None;
    let mut copy_snippet: Option<(&'static str, String)> = None;
    let mut jump_to: Option<Section> = None;

    let mut change = false;
    let mut choose_dir = false;
    let mut check_now = false;
    let mut open_update = false;
    let mut remember: Option<bool> = None;
    let demo = app.demo;
    let browsers_error = app.browsers.error.clone();
    let narrow = app.narrow;
    let backup_dir = app.backup_dir();
    let ssh_socket = app.paths.ssh.join("wardlight.sock");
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
    let browsers: Vec<BrowserRow> = Browser::ALL
        .into_iter()
        .map(|b| BrowserRow::of(app, b))
        .filter(|b| b.installed || b.set_up || b.link.is_some())
        .collect();
    let chromium_ext = app.paths.browsers.parent().map(|d| Browser::Chrome.extension(d)).filter(|p| p.exists());
    let firefox_ext = app.paths.browsers.parent().map(|d| Browser::Zen.extension(d)).filter(|p| p.exists());
    let mut browser_do: Option<(Browser, BrowserDo)> = None;

    let s = &mut app.settings;
    let pad = Sides { left: if narrow { 16.0 } else { 40.0 }, right: if narrow { 16.0 } else { 40.0 }, top: 28.0, bottom: 36.0 };

    kit::panel(ui, |ui| {
        ui.scroll("settings").show(|ui| {
            kit::panel_column(ui, 760.0, pad, |ui| {
                let (fg, muted) = (ui.color(Token::Foreground), ui.color(Token::TextMuted));
                kit::text(ui, "Settings", TextRole::Heading1, None, fg);
                kit::small(ui, "Kept next to the vault. Nothing here is secret.", 12.5, muted);
                ui.row().pad(Sides { left: 0.0, right: 0.0, top: 18.0, bottom: 4.0 }).show(|ui| {
                    kit::segmented(
                        ui,
                        &mut tab,
                        &[
                            (SettingsTab::General, "General"),
                            (SettingsTab::Security, "Security"),
                            (SettingsTab::Integrations, "Extensions & Apps"),
                            (SettingsTab::Backups, "Backups & Updates"),
                        ],
                    );
                });

                match tab {
                    SettingsTab::General => {
                        section(ui, "appearance", None);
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
                                ui.row().pad(Sides { left: 6.0, right: 0.0, top: 0.0, bottom: 0.0 }).show(|ui| kit::small(ui, name, 12.5, muted));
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

                        let terminals = Terminal::installed();
                        if terminals.len() > 1 || crate::desktop::STAYS {
                            section(ui, "desktop", None);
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
                                kit::kv_row(ui, "at login", |ui| {
                                    label(ui, "Open Wardlight when you log in", Some("Runs in the menu bar, locked, so ssh and browsers can always reach it."));
                                }, |ui| {
                                    let mut on = at_login;
                                    if !demo && ui.switch("", &mut on).changed() {
                                        set_login = Some(on);
                                    }
                                });
                            }
                        }
                    }

                    SettingsTab::Security => {
                        section(ui, "locking & clipboard", None);
                        kit::kv_row(ui, "auto-lock", |ui| {
                            kit::segmented(ui, &mut s.auto_lock_min, &[(1, "1 min"), (5, "5 min"), (10, "10 min"), (30, "30 min"), (0, "Never")]);
                        }, |_| {});
                        kit::kv_row(ui, "on sleep", |ui| label(ui, "Lock when the computer sleeps", None), |ui| {
                            ui.switch("", &mut s.lock_on_sleep);
                        });
                        kit::kv_row(ui, "clipboard", |ui| {
                            kit::segmented(ui, &mut s.clipboard_clear_s, &[(15, "15 s"), (30, "30 s"), (60, "60 s"), (0, "Never")]);
                            let muted = ui.color(Token::TextMuted);
                            kit::small(ui, "Only if it still holds what Wardlight copied", 12.5, muted);
                        }, |_| {});

                        section(ui, "unlock", None);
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
                    }

                    SettingsTab::Integrations => {
                        section(
                            ui,
                            "browser extensions",
                            Some("Fill logins and one-time codes on sign-in pages. Choose from the browsers installed on this Mac — one login crosses only when you click the lantern or press Return."),
                        );
                        if cfg!(target_os = "macos") {
                            if let Some(e) = &browsers_error {
                                kit::note(ui, "triangle-alert", capital_error(e), true);
                            }
                            let chromium: Vec<&BrowserRow> = browsers.iter().filter(|b| b.browser.family() == Family::Chromium).collect();
                            let firefox: Vec<&BrowserRow> = browsers.iter().filter(|b| b.browser.family() == Family::Firefox).collect();

                            let chromium_auto = chromium.iter().any(|b| b.set_up && b.link.is_none());
                            let chromium_open = guides.contains("chromium") || chromium_auto;
                            if family_header(ui, "chromium", "Chromium-based", "Ardia, Chrome, Helium, Dia, Arc, Brave, Edge, Vivaldi", chromium_open, chromium_auto) {
                                toggle_guide = Some("chromium");
                            }
                            if chromium.is_empty() {
                                kit::kv_row(ui, "installed", |ui| label(ui, "No Chromium-based browser found", Some("Install Ardia, Chrome, Helium, Dia, Arc, Brave, Edge or Vivaldi.")), |_| {});
                            } else {
                                for b in &chromium {
                                    if let Some(d) = browser_row(ui, b, demo) {
                                        browser_do = Some((b.browser, d));
                                    }
                                }
                            }
                            if chromium_open {
                                family_guide(ui, Family::Chromium, chromium_ext.as_deref(), copied, &mut copy_snippet);
                            }

                            let firefox_auto = firefox.iter().any(|b| b.set_up && (b.link.is_none() || b.old));
                            let firefox_open = guides.contains("firefox") || firefox_auto;
                            if family_header(ui, "firefox", "Firefox-based", "Zen, Firefox Developer Edition, Firefox Nightly", firefox_open, firefox_auto) {
                                toggle_guide = Some("firefox");
                            }
                            if firefox.is_empty() {
                                kit::kv_row(ui, "installed", |ui| label(ui, "No supported Firefox-based browser found", Some("Install Zen, Firefox Developer Edition or Firefox Nightly.")), |_| {});
                            } else {
                                for b in &firefox {
                                    if let Some(d) = browser_row(ui, b, demo) {
                                        browser_do = Some((b.browser, d));
                                    }
                                }
                            }
                            if firefox_open {
                                family_guide(ui, Family::Firefox, firefox_ext.as_deref(), copied, &mut copy_snippet);
                            }
                        } else {
                            kit::kv_row(ui, "browsers", |ui| {
                                label(ui, "Chromium-based and Firefox-based browsers", Some("Browser autofill is available on macOS for now."));
                            }, |_| {});
                        }

                        if crate::desktop::STAYS {
                            section(
                                ui,
                                "quick access",
                                Some("Call up Wardlight over any app. Over a connected browser, the site in front comes first and Return fills it; anywhere else, type a few letters and Return copies the password or connects to a server."),
                            );
                            kit::kv_row(ui, "shortcut", |ui| {
                                kit::segmented(ui, &mut s.quick_key, &[(QuickKey::ShiftCmdSpace, "⇧⌘ Space"), (QuickKey::OptSpace, "⌥ Space"), (QuickKey::Off, "Off")]);
                                if let Some(e) = &quick_error {
                                    let danger = ui.color(Token::Danger);
                                    kit::small(ui, e.as_str(), 12.5, danger);
                                }
                            }, |_| {});
                        }

                        section(
                            ui,
                            "SSH & Git",
                            Some("Serve vault keys to ssh, scp and git without private key files on disk. Each app asks once before signing."),
                        );
                        if cfg!(unix) {
                            let restart = s.ssh_agent != agent_on;
                            kit::kv_row(ui, "SSH agent", |ui| {
                                if agent_error.is_none() && !restart && agent_on {
                                    let lit = kit::lit_text(ui);
                                    ui.row().gap(9).align(Align::Center).show(|ui| {
                                        kit::dot(ui, kit::Dot::Lit);
                                        kit::text(ui, "Listening", TextRole::BodyStrong, Some(14.0), lit);
                                    });
                                    kit::wrap_text(ui, "Ready for ssh and git. Keep Wardlight running in the menu bar.", 12.5, muted);
                                } else {
                                    let hint = match &agent_error {
                                        Some(e) => capital_error(e),
                                        None if restart => "Takes effect the next time Wardlight opens.".to_owned(),
                                        None => "Turn on to let ssh and git sign with keys from your vault.".into(),
                                    };
                                    label(ui, "Use vault keys with ssh", Some(&hint));
                                }
                            }, |ui| {
                                ui.switch("", &mut s.ssh_agent);
                            });

                            let ssh_open = guides.contains("ssh");
                            let sock_display = tilde(&ssh_socket);
                            let sock_copied = kit::is_copied(ui, copied, "ssh-sock");
                            kit::kv_row(ui, "socket", |ui| {
                                kit::code_wrap(ui, sock_display.clone(), 13.0, fg);
                            }, |ui| {
                                ui.scope("ssh-sock", |ui| {
                                    if kit::key_chip_copied(ui, "", "copy", false, sock_copied) {
                                        copy_snippet = Some(("ssh-sock", sock_display.clone()));
                                    }
                                });
                                ui.scope("ssh-guide", |ui| {
                                    if kit::key_chip(ui, "", if ssh_open { "hide steps" } else { "how to use" }, false) {
                                        toggle_guide = Some("ssh");
                                    }
                                });
                            });
                            if ssh_open {
                                ssh_guide(ui, &sock_display, copied, &mut copy_snippet, &mut jump_to);
                            }
                        } else {
                            kit::kv_row(ui, "SSH agent", |ui| {
                                label(ui, "macOS and Linux", Some("The SSH agent isn't available on Windows yet. You can still manage keys and write ~/.ssh/config from Servers."));
                            }, |_| {});
                        }

                        section(
                            ui,
                            "import & CLI",
                            Some("Bring logins and servers from browsers, password managers or ~/.ssh/config."),
                        );
                        let import_open = guides.contains("import");
                        kit::kv_row(ui, "from apps", |ui| {
                            label(
                                ui,
                                "Zen, Firefox, Chrome, Safari, 1Password, Bitwarden or SSH config",
                                Some("Drop any CSV, Bitwarden JSON or SSH config file onto Wardlight's window to preview and merge."),
                            );
                        }, |ui| {
                            ui.scope("go-backups-import", |ui| {
                                if kit::key_chip(ui, "", "open backups", false) {
                                    jump_to = Some(Section::Backups);
                                }
                            });
                            ui.scope("import-guide", |ui| {
                                if kit::key_chip(ui, "", if import_open { "hide steps" } else { "CLI & steps" }, false) {
                                    toggle_guide = Some("import");
                                }
                            });
                        });
                        if import_open {
                            import_guide(ui, copied, &mut copy_snippet);
                        }
                    }

                    SettingsTab::Backups => {
                        section(ui, "scheduled backups", None);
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
                        kit::kv_row(ui, "history", |ui| {
                            label(ui, "Manual exports, imports and backup timeline", None);
                        }, |ui| {
                            if kit::key_chip(ui, "", "open backups", false) {
                                jump_to = Some(Section::Backups);
                            }
                        });

                        section(ui, "updates", None);
                        kit::kv_row(ui, "version", |ui| {
                            ui.row().gap(10).align(Align::Center).show(|ui| {
                                kit::small(ui, format!("Wardlight {CURRENT}"), 13.0, fg);
                                if !update_line.is_empty() {
                                    kit::small(ui, update_line.clone(), 12.5, if update_available { kit::core(ui) } else { muted });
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
                    }
                }
            });
        });
    });

    if tab != tab_before {
        let id = ui.scroll_id("settings");
        ui.scroll_to(id, 0.0);
        if let Some(o) = app.open_mut() {
            o.prefs.tab = tab;
        }
    }
    if let Some(key) = toggle_guide
        && let Some(o) = app.open_mut()
        && !o.prefs.guides.remove(key)
    {
        o.prefs.guides.insert(key);
    }
    if let Some((key, value)) = copy_snippet {
        match app.copy_plain(&value) {
            Ok(()) => {
                if let Some(o) = app.open_mut() {
                    o.prefs.copied = Some((key, ui.time()));
                }
            }
            Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
        }
    }
    if let Some(sec) = jump_to
        && let Some(o) = app.open_mut()
    {
        o.section = sec;
    }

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

fn family_header(ui: &mut Ui, id: &'static str, title: &str, subtitle: &str, open: bool, auto_open: bool) -> bool {
    let fg = ui.color(Token::Foreground);
    let muted = ui.color(Token::TextMuted);
    let mut toggle = false;
    ui.row().fill_width().align(Align::Center).gap(12).pad(Sides { left: 0.0, right: 0.0, top: 14.0, bottom: 8.0 }).show(|ui| {
        ui.column().fill_width().gap(2).show(|ui| {
            kit::text(ui, title, TextRole::BodyStrong, Some(13.5), fg);
            kit::wrap_text(ui, subtitle, 12.0, muted);
        });
        if !auto_open {
            ui.scope(("family-guide", id), |ui| {
                if kit::key_chip(ui, "", if open { "hide steps" } else { "how to add" }, false) {
                    toggle = true;
                }
            });
        }
    });
    toggle
}

struct BrowserRow {
    browser: Browser,
    installed: bool,
    /// Pointed at Wardlight.
    set_up: bool,
    /// Connected, and whether it was allowed.
    link: Option<bool>,
    old: bool,
    /// Folder (Chromium-based) or `.xpi` file (Firefox-based) once written.
    ext_path: Option<PathBuf>,
}

impl BrowserRow {
    fn of(app: &App, browser: Browser) -> Self {
        let link = app.browsers.state(browser);
        let installed = browser.installed();
        // The demo has nothing set up, whoever is connected.
        let set_up = browser.is_set_up(&app.paths.home) || app.demo && link.is_some();
        let ext_path = app.paths.browsers.parent().map(|d| browser.extension(d)).filter(|p| p.exists());
        Self { browser, installed, set_up, link, old: app.browsers.is_old(browser), ext_path }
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
    let (title, hint) = match (b.set_up, b.link) {
        (true, Some(true)) if b.old && b.browser.is_firefox() => ("Connected, with an older extension".to_owned(), "Install the new Wardlight.xpi over the old one in about:addons."),
        (true, Some(true)) => (String::new(), ""),
        (true, Some(false)) => (format!("{name} is asking to fill logins"), "Allow it once so it can ask Wardlight for the site in front."),
        (true, None) => ("Waiting for its extension".into(), "Follow the steps below to load the extension, then allow it."),
        (false, _) => (format!("Fill logins in {name}"), if demo { "Off for the demo vault." } else { "Ready to set up." }),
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
                if b.ext_path.is_some()
                    && kit::key_chip(ui, "", if b.browser.is_firefox() { "show file" } else { "show folder" }, link.is_none())
                {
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

fn family_guide(
    ui: &mut Ui,
    family: Family,
    ext_path: Option<&std::path::Path>,
    copied: Option<(&'static str, f64)>,
    copy_snippet: &mut Option<(&'static str, String)>,
) {
    let muted = ui.color(Token::TextMuted);
    guide_box(ui, |ui| {
        match family {
            Family::Chromium => {
                step(ui, 1, "Click Set up on your browser above. Wardlight writes the browser helper and reveals the Wardlight extension folder.");
                step(ui, 2, "In Ardia: open Settings › Profiles › Extensions → Load Unpacked Extension…, and choose that folder (once per profile).");
                step(ui, 3, "In Chrome, Helium, Dia, Arc, Brave, Edge or Vivaldi: open chrome://extensions, turn on Developer mode, click Load unpacked, and choose that folder.");
                step(ui, 4, "Allow the browser when Wardlight asks, then reload any sign-in pages that were already open.");
            }
            Family::Firefox => {
                step(ui, 1, "Open about:config, search for xpinstall.signatures.required, and set it to false.");
                step(ui, 2, "Click Set up on your browser above. Wardlight writes the browser helper and reveals Wardlight.xpi.");
                step(ui, 3, "Open about:addons, press the gear icon → Install Add-on From File…, and pick Wardlight.xpi.");
                step(ui, 4, "Allow the browser when Wardlight asks, then reload any sign-in pages that were already open.");
                kit::wrap_text(ui, "Standard Firefox release requires Mozilla-signed add-ons, so Zen, Firefox Developer Edition and Nightly are supported.", 12.0, muted);
            }
        }
        if let Some(ext) = ext_path {
            let shown = tilde(ext);
            let (key, title) = match family {
                Family::Chromium => ("ext-chromium", "Extension folder (press ⇧⌘G in the file picker to paste)"),
                Family::Firefox => ("ext-firefox", "Extension file (press ⇧⌘G in the file picker to paste)"),
            };
            snippet(ui, key, title, &shown, copied, copy_snippet);
        }
    });
}

fn guide_divider(ui: &mut Ui) {
    let line = ui.color(Token::BorderSubtle);
    ui.row().fill_width().pad(Sides::xy(0.0, 2.0)).show(|ui| {
        ui.leaf(
            Style { width: Size::FILL, ..Style::default() },
            vec2(0.0, 1.0),
            None,
            Sense::NONE,
            CursorIcon::Default,
            Some(Box::new(move |cx, r| cx.painter.rect(r, line))),
        );
    });
}

fn ssh_guide(
    ui: &mut Ui,
    sock_display: &str,
    copied: Option<(&'static str, f64)>,
    copy_snippet: &mut Option<(&'static str, String)>,
    jump_to: &mut Option<Section>,
) {
    let fg = ui.color(Token::Foreground);
    let muted = ui.color(Token::TextMuted);
    guide_box(ui, |ui| {
        ui.row().fill_width().align(Align::Center).gap(8).show(|ui| {
            ui.column().fill_width().gap(2).show(|ui| {
                kit::text(ui, "Servers in Wardlight (automatic)", TextRole::BodyStrong, Some(13.0), fg);
                kit::wrap_text(ui, "Link a vault key to a server on Servers, then run Write SSH config. Wardlight maintains ~/.ssh/config and the .pub files automatically.", 12.5, muted);
            });
            ui.scope("ssh-go-servers", |ui| {
                if kit::key_chip(ui, "", "open servers", false) {
                    *jump_to = Some(Section::SshHosts);
                }
            });
        });

        guide_divider(ui);

        let ssh_cfg = format!("Host *\n    IdentityAgent {sock_display}");
        snippet(ui, "ssh-cfg", "Any SSH host in ~/.ssh/config (e.g. GitHub)", &ssh_cfg, copied, copy_snippet);

        let env_line = format!("export SSH_AUTH_SOCK=\"{sock_display}\"");
        snippet(ui, "ssh-env", "Or in your shell profile (~/.zshrc, ~/.bashrc)", &env_line, copied, copy_snippet);

        guide_divider(ui);

        ui.row().fill_width().align(Align::Center).gap(8).show(|ui| {
            ui.column().fill_width().gap(2).show(|ui| {
                kit::text(ui, "Sign Git commits with a vault SSH key", TextRole::BodyStrong, Some(13.0), fg);
                kit::wrap_text(ui, "Point Git at the key's .pub file in ~/.ssh/wardlight/ (written by Servers, or saved from SSH keys). Wardlight prompts you when git signs.", 12.5, muted);
            });
            ui.scope("ssh-go-keys", |ui| {
                if kit::key_chip(ui, "", "open SSH keys", false) {
                    *jump_to = Some(Section::SshKeys);
                }
            });
        });
        let git_cmd = "git config --global gpg.format ssh\ngit config --global user.signingkey ~/.ssh/wardlight/<key>.pub\ngit config --global commit.gpgsign true";
        snippet(ui, "git-sign", "Git SSH signing commands", git_cmd, copied, copy_snippet);
    });
}

fn import_guide(ui: &mut Ui, copied: Option<(&'static str, f64)>, copy_snippet: &mut Option<(&'static str, String)>) {
    let muted = ui.color(Token::TextMuted);
    guide_box(ui, |ui| {
        step(ui, 1, "Export logins from your browser or password manager as CSV (Zen/Firefox: about:logins → ⋯ → Export passwords; Chrome/Brave/Safari) or Bitwarden JSON.");
        step(ui, 2, "Drop the file onto Wardlight's window — or click Open Backups above — to review what's new or changed before anything is saved.");
        step(ui, 3, "Or import from a terminal (quit Wardlight first). Works for password exports and SSH config files alike:");
        let bin = if cfg!(target_os = "macos") {
            "/Applications/Wardlight.app/Contents/MacOS/wardlight"
        } else {
            "wardlight"
        };
        let cmd = format!("{bin} import ~/Downloads/passwords.csv --delete-source");
        snippet(ui, "cli-import", "Terminal import command", &cmd, copied, copy_snippet);
        kit::wrap_text(ui, "--delete-source deletes the plain-text export once imported. Running the same file twice skips identical logins.", 12.5, muted);
    });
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
            let keep_shared_manifest = b.is_firefox()
                && app.open().is_some_and(|o| {
                    o.vault.browsers.iter().any(|x| {
                        x.name != b.name()
                            && Browser::ALL.into_iter().any(|other| other.is_firefox() && other.name() == x.name)
                    })
                });
            if !keep_shared_manifest {
                b.take_down(&home).map_err(|e| e.to_string())?;
            }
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
