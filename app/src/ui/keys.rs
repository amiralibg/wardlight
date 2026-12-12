//! SSH Keys: list, detail, generate, import, export, rename.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Justify, Key, Sides, TextRole, Token, Ui};
use uuid::Uuid;
use wardlight_ssh::keys::{self as sshkeys, Kind};
use wardlight_vault::SshKey;
use zeroize::Zeroizing;

use super::{Fit, kit};
use crate::state::{App, ExportForm, GenForm, ImportForm, Open, PickFor, PickKind, PickRequest, RenameForm, Section};

enum Act {
    Select(Uuid),
    Back,
    CopyPublic,
    CopyFingerprint,
    TogglePublic,
    Generate,
    Import,
    Export,
    Rename,
    GoHost(Uuid),
    SubmitGenerate,
    SubmitImport,
    SubmitExport,
    ChooseExportPath,
    SubmitRename,
    Delete,
}

fn visible(o: &Open) -> Vec<usize> {
    let q = o.keys.query.trim().to_lowercase();
    let mut idx: Vec<usize> = (0..o.vault.ssh_keys.len())
        .filter(|&i| {
            let k = &o.vault.ssh_keys[i];
            q.is_empty()
                || k.name.to_lowercase().contains(&q)
                || k.comment.to_lowercase().contains(&q)
                || k.fingerprint.to_lowercase().contains(&q)
                || k.algorithm.to_lowercase().contains(&q)
        })
        .collect();
    idx.sort_by_key(|&i| o.vault.ssh_keys[i].name.to_lowercase());
    idx
}

fn hosts_using(o: &Open, key: Uuid) -> Vec<(Uuid, String)> {
    o.vault.ssh_hosts.iter().filter(|h| h.key_id == Some(key)).map(|h| (h.id, h.alias.clone())).collect()
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// `~/x` → `$HOME/x`.
pub fn expand_home(p: &str) -> PathBuf {
    let p = p.trim();
    if let Some(rest) = p.strip_prefix("~/")
        && let Some(home) = wardlight_ssh::config::home()
    {
        return home.join(rest);
    }
    PathBuf::from(p)
}

/// Where Wardlight exports a vault key by default (and where the hosts
/// screen looks for it): `~/.ssh/wardlight/<slug>`.
pub fn key_file(ssh_dir: &Path, name: &str) -> String {
    tilde(&ssh_dir.join("wardlight").join(sshkeys::slug(name)))
}

/// `$HOME/x` → `~/x` for display.
pub fn tilde(p: &Path) -> String {
    if let Some(home) = wardlight_ssh::config::home()
        && let Ok(rest) = p.strip_prefix(&home)
    {
        return format!("~/{}", rest.display());
    }
    p.display().to_string()
}

pub fn start_generate(app: &mut App, now: f64) {
    if let Some(o) = app.open_mut() {
        o.section = Section::SshKeys;
        o.keys.generate = Some(GenForm { focus: 2, name: String::new(), comment: String::new(), kind: 0, error: None, job: None, started: now });
    }
}

pub fn start_import(app: &mut App) {
    let dir = app.open().map(|o| o.ssh_dir.clone());
    app.pick = Some(PickRequest::new(PickFor::ImportKey, PickKind::Open, "Import an OpenSSH private key").dir(dir));
    if let Some(o) = app.open_mut() {
        o.section = Section::SshKeys;
    }
}

fn list(ui: &mut Ui, o: &mut Open, fit: Fit, idx: &[usize], acts: &mut Vec<Act>, hints: bool) {
    let col = ui.column().fill_height().pad(Sides { left: 6.0, right: 8.0, top: 10.0, bottom: 6.0 }).gap(8);
    let col = match fit {
        Fit::Wide => col.width(330.0),
        Fit::Medium => col.width(290.0),
        Fit::Narrow => col.fill_width(),
    };
    let total = o.vault.ssh_keys.len();
    col.show(|ui| {
        ui.row().fill_width().pad(Sides::xy(8.0, 0.0)).gap(6).align(Align::Center).show(|ui| {
            let fg = ui.color(Token::Foreground);
            kit::text(ui, "SSH Keys", TextRole::Heading2, None, fg);
            ui.spacer();
            if kit::key_chip(ui, if hints { "I" } else { "" }, "import", false) {
                acts.push(Act::Import);
            }
            if kit::key_chip(ui, &kit::cmd("N"), "generate", false) {
                acts.push(Act::Generate);
            }
        });
        let results = (!o.keys.query.is_empty()).then_some(idx.len());
        ui.row().fill_width().pad(Sides::xy(8.0, 0.0)).show(|ui| {
            ui.search_field(&mut o.keys.query)
                .placeholder(format!("filter {total} keys"))
                .shortcut(kit::cmd("F"))
                .results(results)
                .cmd_key('f')
                .fill_width()
                .id("keys-search");
        });
        let now = ui.time();
        if let Some(since) = o.lights.update(1, o.vault.ssh_keys.is_empty(), now) {
            ui.column().fill().justify(Justify::Center).align(Align::Center).show(|ui| {
                kit::lighting(ui, since, kit::WardCore::Icon("key-round"), "Key added");
            });
            return;
        }
        if idx.is_empty() {
            ui.column().fill().justify(Justify::Center).align(Align::Center).pad(Sides::xy(20.0, 28.0)).show(|ui| {
                if total == 0 {
                    kit::empty_actions(
                        ui,
                        132.0,
                        kit::WardCore::Icon("key-round"),
                        "No SSH keys yet",
                        "Generate an ed25519 key, or import an OpenSSH private key you already use.",
                        |ui| {
                            if kit::key_chip(ui, &kit::cmd("N"), "generate", true) {
                                acts.push(Act::Generate);
                            }
                            if kit::key_chip(ui, if hints { "I" } else { "" }, "import", false) {
                                acts.push(Act::Import);
                            }
                        },
                    );
                } else {
                    kit::empty(ui, 92.0, kit::WardCore::Icon("search"), "Nothing matches", "Search looks at names, comments and fingerprints.");
                }
            });
            return;
        }
        if o.keys.scroll_to_selected {
            o.keys.scroll_to_selected = false;
            if let Some(sel) = o.keys.selected
                && let Some(pos) = idx.iter().position(|&i| o.vault.ssh_keys[i].id == sel)
            {
                kit::scroll_into_view(ui, "keys-list", ("key", sel), pos, 54.0);
            }
        }
        ui.scroll("keys-list").show(|ui| {
            ui.column().fill_width().gap(2).show(|ui| {
                for (n, &i) in idx.iter().enumerate() {
                    let k = &o.vault.ssh_keys[i];
                    let appear = kit::appear(ui, o.keys.shown_at, n);
                    let used = o.vault.ssh_hosts.iter().filter(|h| h.key_id == Some(k.id)).count();
                    let sub = format!("{} · {}", sshkeys::type_label(&k.public_key), kit::short_fp(&k.fingerprint));
                    let flag_text = plural(used, "host");
                    let muted = ui.color(Token::TextMuted);
                    let flag = (used > 0).then_some((flag_text.as_str(), muted));
                    if kit::item_row(ui, ("key", k.id), kit::Glyph::Icon("key-round"), &k.name, &sub, flag, o.keys.selected == Some(k.id), appear) {
                        acts.push(Act::Select(k.id));
                    }
                }
            });
        });
        if hints {
            let c = ui.color(Token::TextMuted);
            ui.row().pad(Sides::xy(8.0, 4.0)).show(|ui| kit::mono(ui, "↑↓ move · P copy public · X export · E edit", 11.0, c));
        }
    });
}

fn detail(ui: &mut Ui, o: &Open, fit: Fit, acts: &mut Vec<Act>, hints: bool) {
    let Some(k) = o.keys.selected.and_then(|id| o.vault.ssh_key(id)) else {
        kit::panel(ui, |ui| {
            ui.column().fill().justify(Justify::Center).align(Align::Center).pad(Sides::xy(32.0, 32.0)).show(|ui| {
                if o.vault.ssh_keys.is_empty() {
                    let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
                    ui.column().width(360.0).align(Align::Center).gap(10).show(|ui| {
                        kit::centered(ui, "Keys live in the vault", TextRole::Heading2, fg, 340.0);
                        kit::centered(
                            ui,
                            "Private keys stay encrypted here and are only written to disk when you export one with 0600 permissions.",
                            TextRole::Body,
                            sec,
                            340.0,
                        );
                    });
                } else {
                    kit::empty(ui, 92.0, kit::WardCore::Icon("key-round"), "Nothing selected", "Pick a key from the list.");
                }
            });
        });
        return;
    };
    let narrow = fit == Fit::Narrow;
    let kh = |s: &'static str| if hints { s } else { "" };
    let used = hosts_using(o, k.id);
    let copied = o.keys.copied;
    let expanded = o.keys.pub_expanded;
    let long_pub = k.public_key.len() > 200;
    let pad = Sides { left: if narrow { 16.0 } else { 40.0 }, right: if narrow { 16.0 } else { 40.0 }, top: 14.0, bottom: 28.0 };
    kit::panel(ui, |ui| {
        ui.scroll("key-detail").show(|ui| {
            kit::panel_column(ui, 780.0, pad, |ui| {
                ui.row().fill_width().gap(6).align(Align::Center).show(|ui| {
                    if narrow && ui.button("SSH Keys").ghost().small().icon("chevron-left").clicked() {
                        acts.push(Act::Back);
                    }
                    ui.spacer();
                    if kit::key_chip(ui, kh("E"), "rename", false) {
                        acts.push(Act::Rename);
                    }
                });
                ui.column().fill_width().align(Align::Center).gap(4).pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 20.0 }).show(|ui| {
                    kit::ring_glyph(ui, "", Some("key-round"), 62.0, 1.0);
                    let fg = ui.color(Token::Foreground);
                    ui.row().pad(Sides { left: 0.0, right: 0.0, top: 10.0, bottom: 0.0 }).show(|ui| kit::text(ui, k.name.clone(), TextRole::Heading1, None, fg));
                    let muted = ui.color(Token::TextMuted);
                    let created = wardlight_vault::time::to_rfc3339(k.created_at);
                    kit::mono(ui, format!("{} · created {} · in the vault only", sshkeys::type_label(&k.public_key), &created[..10]), 12.0, muted);
                });
                let fg = ui.color(Token::Foreground);
                let muted = ui.color(Token::TextMuted);
                let c_fp = kit::is_copied(ui, copied, "fp");
                kit::kv_row(
                    ui,
                    "fingerprint",
                    |ui| kit::mono_wrap(ui, k.fingerprint.clone(), 13.0, fg),
                    |ui| {
                        if kit::key_chip_copied(ui, kh("F"), "copy", false, c_fp) {
                            acts.push(Act::CopyFingerprint);
                        }
                    },
                );
                let c_pub = kit::is_copied(ui, copied, "pub");
                let pub_shown = if long_pub && !expanded {
                    let head: String = k.public_key.chars().take(132).collect();
                    let tail: String = k.public_key.chars().rev().take(36).collect::<String>().chars().rev().collect();
                    format!("{head} … {tail}")
                } else {
                    k.public_key.clone()
                };
                let mut toggle_pub = false;
                let mut copy_pub = false;
                kit::kv_row(
                    ui,
                    "public key",
                    |ui| {
                        kit::code_block(ui, pub_shown);
                        if long_pub
                            && kit::ghost_chip(
                                ui,
                                if expanded { "▴" } else { "▾" },
                                if expanded { "collapse" } else { "show full key" },
                            )
                        {
                            toggle_pub = true;
                        }
                    },
                    |ui| {
                        if kit::key_chip_copied(ui, kh("P"), "copy", true, c_pub) {
                            copy_pub = true;
                        }
                    },
                );
                if toggle_pub {
                    acts.push(Act::TogglePublic);
                }
                if copy_pub {
                    acts.push(Act::CopyPublic);
                }
                kit::kv_row(
                    ui,
                    "private key",
                    |ui| kit::mono_wrap(ui, "kept encrypted in the vault · never written to disk unless you export it", 12.0, muted),
                    |ui| {
                        if kit::key_chip(ui, kh("X"), "export…", false) {
                            acts.push(Act::Export);
                        }
                    },
                );
                kit::kv_row(
                    ui,
                    "used by",
                    |ui| {
                        if used.is_empty() {
                            kit::mono_wrap(ui, "no hosts yet · pick this key on a host in SSH Hosts", 12.0, muted);
                        } else {
                            ui.row().gap(6).wrap().show(|ui| {
                                for (id, alias) in &used {
                                    if kit::key_chip(ui, "", alias, false) {
                                        acts.push(Act::GoHost(*id));
                                    }
                                }
                            });
                        }
                    },
                    |_| {},
                );
                if !k.comment.is_empty() {
                    kit::kv_row(ui, "comment", |ui| kit::mono_wrap(ui, k.comment.clone(), 13.0, fg), |_| {});
                }
            });
        });
    });
}

/// Pulls focus to `id` while `left` > 0.
fn autofocus(ui: &mut Ui, left: &mut u8, id: lumen_gpui::lumen_core::Id) {
    if *left > 0 {
        ui.request_focus(id);
        *left -= 1;
        ui.request_repaint_after(0.0);
    }
}

fn footer(ui: &mut Ui, primary: &str, busy: bool, acts: &mut Vec<Act>, submit: Act) {
    ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
        ui.spacer();
        if kit::key_chip(ui, "esc", "cancel", false) {
            ui.close_layer();
        }
        if !busy && kit::key_chip(ui, "↵", primary, true) {
            acts.push(submit);
        }
    });
}

fn generate_dialog(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let Some(f) = o.keys.generate.as_mut() else { return };
    let busy = f.job.is_some();
    let mut open = true;
    let now = ui.time();
    ui.dialog("key-generate", &mut open)
        .title("Generate a key")
        .description("A new key pair, made from your OS's randomness. The private half stays in the vault.")
        .width(500.0)
        .dismissible(!busy)
        .show(|ui| {
            ui.column().fill_width().gap(12).show(|ui| {
                let r = ui.text_input(&mut f.name).label("Name").placeholder("deploy-2026").error(f.error.clone()).disabled(busy).fill_width().id("gen-name").show();
                autofocus(ui, &mut f.focus, r.id);
                kit::field_label(ui, "type");
                kit::segmented(ui, &mut f.kind, &[(0, "ed25519 (recommended)"), (1, "RSA 4096")]);
                ui.text_input(&mut f.comment)
                    .label("Comment")
                    .placeholder("you@laptop")
                    .helper("Stored in the public key; servers show it in authorized_keys.")
                    .disabled(busy)
                    .fill_width()
                    .id("gen-comment");
                if busy {
                    let core = kit::core(ui);
                    ui.row().gap(10).align(Align::Center).show(|ui| {
                        let lit = (((now - f.started) * 24.0) % 30.0) as f32;
                        kit::tick_ring(ui, 28.0, lit, core, None, 0.0);
                        let c = ui.color(Token::TextSecondary);
                        kit::mono(ui, "generating RSA 4096 · this takes a few seconds", 12.0, c);
                    });
                    ui.request_repaint_after(1.0 / 30.0);
                } else if f.kind == 1 {
                    kit::note(ui, "triangle-alert", "Use RSA only for old servers that don't accept ed25519.", false);
                }
                footer(ui, "generate", busy, acts, Act::SubmitGenerate);
            });
        });
    if !busy && open && ui.key_pressed(Key::Enter) {
        acts.push(Act::SubmitGenerate);
    }
    if !open {
        o.keys.generate = None;
    }
}

fn import_dialog(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let Some(f) = o.keys.import.as_mut() else { return };
    let mut open = true;
    ui.dialog("key-import", &mut open)
        .title("Import a private key")
        .description("The key is copied into the vault. The file on disk is left as it is.")
        .width(500.0)
        .show(|ui| {
            ui.column().fill_width().gap(12).show(|ui| {
                kit::field_label(ui, "file");
                let fg = ui.color(Token::Foreground);
                kit::mono(ui, tilde(&f.path), 12.5, fg);
                let r = ui.text_input(&mut f.name).label("Name").placeholder("laptop").fill_width().id("imp-name").show();
                autofocus(ui, &mut f.focus, r.id);
                if f.encrypted {
                    ui.password_input(&mut f.passphrase).label("Passphrase").helper("This key file is encrypted.").fill_width().id("imp-pass");
                }
                if let Some(e) = &f.error {
                    kit::note(ui, "triangle-alert", e.clone(), true);
                }
                footer(ui, "import", false, acts, Act::SubmitImport);
            });
        });
    if open && ui.key_pressed(Key::Enter) {
        acts.push(Act::SubmitImport);
    }
    if !open {
        o.keys.import = None;
    }
}

fn export_dialog(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let Some(f) = o.keys.export.as_mut() else { return };
    let mut open = true;
    let exists = expand_home(&f.path).exists();
    ui.dialog("key-export", &mut open)
        .title("Export private key")
        .description("Writes an OpenSSH key file encrypted with a passphrase, plus the .pub next to it.")
        .width(520.0)
        .show(|ui| {
            ui.column().fill_width().gap(12).show(|ui| {
                ui.row().fill_width().gap(8).align(Align::End).show(|ui| {
                    ui.column().fill_width().show(|ui| {
                        let r = ui.text_input(&mut f.path).label("File").mono().fill_width().id("exp-path").show();
                        autofocus(ui, &mut f.focus, r.id);
                    });
                    if kit::key_chip(ui, &kit::cmd("O"), "choose…", false) {
                        acts.push(Act::ChooseExportPath);
                    }
                });
                ui.password_input(&mut f.passphrase).label("Passphrase").fill_width().id("exp-pass");
                ui.row().gap(10).align(Align::Center).show(|ui| kit::strength_meter(ui, &f.passphrase));
                kit::note(ui, "triangle-alert", "Permissions are set to 0600. Leave the passphrase empty only for keys a machine uses unattended.", false);
                if exists {
                    ui.switch("Replace the existing file", &mut f.overwrite);
                }
                if let Some(e) = &f.error {
                    kit::note(ui, "triangle-alert", e.clone(), true);
                }
                footer(ui, "export", false, acts, Act::SubmitExport);
            });
        });
    if open && ui.key_pressed(Key::Enter) {
        acts.push(Act::SubmitExport);
    }
    if open && ui.shortcut_pressed('o') {
        acts.push(Act::ChooseExportPath);
    }
    if !open {
        o.keys.export = None;
    }
}

fn rename_dialog(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let used = o.keys.rename.as_ref().map(|f| hosts_using(o, f.key).len()).unwrap_or(0);
    let Some(f) = o.keys.rename.as_mut() else { return };
    let mut open = true;
    ui.dialog("key-rename", &mut open).title("Edit key").width(460.0).show(|ui| {
        ui.column().fill_width().gap(12).show(|ui| {
            let r = ui.text_input(&mut f.name).label("Name").fill_width().id("ren-name").show();
            autofocus(ui, &mut f.focus, r.id);
            ui.text_input(&mut f.comment)
                .label("Comment")
                .helper("Changes the comment Wardlight shows and exports, not keys already on servers.")
                .fill_width()
                .id("ren-comment");
            if f.confirm_delete {
                let msg = if used > 0 {
                    format!("Delete this key? {} using it will lose the link. This can't be undone once the .bak copies roll over.", plural(used, "host"))
                } else {
                    "Delete this key? This can't be undone once the .bak copies roll over.".into()
                };
                kit::note(ui, "triangle-alert", msg, true);
            }
            ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                if f.confirm_delete {
                    if ui.button("Delete key").danger().small().clicked() {
                        acts.push(Act::Delete);
                    }
                } else if kit::key_chip(ui, "", "delete…", false) {
                    f.confirm_delete = true;
                }
                ui.spacer();
                if kit::key_chip(ui, "esc", "cancel", false) {
                    ui.close_layer();
                }
                if kit::key_chip(ui, "↵", "save", true) {
                    acts.push(Act::SubmitRename);
                }
            });
        });
    });
    if open && ui.key_pressed(Key::Enter) {
        acts.push(Act::SubmitRename);
    }
    if !open {
        o.keys.rename = None;
    }
}

pub fn view(ui: &mut Ui, app: &mut App, fit: Fit) {
    let hints = app.settings.key_hints;
    let mut acts = Vec::new();
    let now = ui.time();
    // A file picked for us?
    if let Some(Some(p)) = app.take_picked(PickFor::ImportKey) {
        open_import(ui, app, p);
    }
    if let Some(Some(p)) = app.take_picked(PickFor::ExportKey)
        && let Some(f) = app.open_mut().and_then(|o| o.keys.export.as_mut())
    {
        f.path = tilde(&p);
        f.error = None;
    }
    poll_generate(ui, app);
    {
        let Some(o) = app.open_mut() else { return };
        if o.keys.shown_at == 0.0 {
            o.keys.shown_at = now;
        }
        let idx = visible(o);
        if o.keys.selected.is_none_or(|s| o.vault.ssh_key(s).is_none()) {
            o.keys.selected = idx.first().map(|&i| o.vault.ssh_keys[i].id);
        }
        let show_list = fit != Fit::Narrow || !o.keys.detail;
        let show_detail = fit != Fit::Narrow || o.keys.detail;
        ui.row().fill().show(|ui| {
            if show_list {
                list(ui, o, fit, &idx, &mut acts, hints && fit == Fit::Wide);
            }
            if show_detail {
                detail(ui, o, fit, &mut acts, hints);
            }
        });
        let dialog = o.keys.generate.is_some() || o.keys.import.is_some() || o.keys.export.is_some() || o.keys.rename.is_some();
        generate_dialog(ui, o, &mut acts);
        import_dialog(ui, o, &mut acts);
        export_dialog(ui, o, &mut acts);
        rename_dialog(ui, o, &mut acts);
        if !dialog {
            let pos = o.keys.selected.and_then(|s| idx.iter().position(|&i| o.vault.ssh_keys[i].id == s));
            if ui.shortcut(Key::ArrowDown)
                && let Some(&i) = idx.get(pos.map_or(0, |p| (p + 1).min(idx.len().saturating_sub(1))))
            {
                o.keys.scroll_to_selected = true;
                acts.push(Act::Select(o.vault.ssh_keys[i].id));
            }
            if ui.shortcut(Key::ArrowUp)
                && let Some(&i) = idx.get(pos.map_or(0, |p| p.saturating_sub(1)))
            {
                o.keys.scroll_to_selected = true;
                acts.push(Act::Select(o.vault.ssh_keys[i].id));
            }
            for (key, act) in [('p', Act::CopyPublic), ('f', Act::CopyFingerprint), ('x', Act::Export), ('e', Act::Rename), ('i', Act::Import)] {
                if ui.shortcut(Key::Char(key)) {
                    acts.push(act);
                }
            }
        }
    }
    for a in acts {
        apply(ui, app, a, now);
    }
}

fn poll_generate(ui: &mut Ui, app: &mut App) {
    let Some(o) = app.open_mut() else { return };
    let Some(f) = o.keys.generate.as_mut() else { return };
    let Some(rx) = &f.job else { return };
    match rx.try_recv() {
        Ok(Ok(kp)) => {
            let name = f.name.trim().to_owned();
            let key = sshkeys::to_vault(kp, &name);
            let id = key.id;
            o.vault.ssh_keys.push(key);
            o.keys.selected = Some(id);
            o.keys.generate = None;
            app.persist();
            ui.toast(Toast::new(format!("Generated “{name}”")).description("Copy the public key with P and add it to the server.").success());
        }
        Ok(Err(e)) => {
            f.job = None;
            f.error = Some(e);
        }
        Err(mpsc::TryRecvError::Empty) => ui.request_repaint_after(0.1),
        Err(mpsc::TryRecvError::Disconnected) => f.job = None,
    }
}

fn open_import(ui: &mut Ui, app: &mut App, path: PathBuf) {
    let text = match std::fs::metadata(&path) {
        Ok(m) if m.len() > 64 * 1024 => Err("That file is too big to be an SSH key.".to_owned()),
        Ok(_) => std::fs::read_to_string(&path).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let text = match text {
        Ok(t) => Zeroizing::new(t),
        Err(e) => {
            ui.toast(Toast::new("Couldn't read the key").description(e).danger());
            return;
        }
    };
    let Some(encrypted) = sshkeys::is_encrypted(&text) else {
        let hint = if text.contains("PRIVATE KEY-----") {
            "It's a PEM key. Convert it with `ssh-keygen -p -f <file>` first."
        } else if text.trim_start().starts_with("ssh-") {
            "That's a public key (.pub). Pick the private key file next to it."
        } else {
            "Pick an OpenSSH private key (-----BEGIN OPENSSH PRIVATE KEY-----)."
        };
        ui.toast(Toast::new("Not an OpenSSH private key").description(hint).danger());
        return;
    };
    let name = path.file_stem().map(|s| s.to_string_lossy().trim_start_matches("id_").to_owned()).unwrap_or_default();
    if let Some(o) = app.open_mut() {
        o.section = Section::SshKeys;
        o.keys.import = Some(ImportForm { focus: 2, path, text, name, encrypted, passphrase: Zeroizing::default(), error: None });
    }
}

fn apply(ui: &mut Ui, app: &mut App, act: Act, now: f64) {
    let selected: Option<SshKey> = app.open().and_then(|o| o.keys.selected.and_then(|s| o.vault.ssh_key(s).cloned()));
    match act {
        Act::Select(id) => {
            if let Some(o) = app.open_mut() {
                if o.keys.selected != Some(id) {
                    o.keys.pub_expanded = false;
                    o.keys.copied = None;
                }
                o.keys.selected = Some(id);
                o.keys.detail = true;
            }
        }
        Act::Back => {
            if let Some(o) = app.open_mut() {
                o.keys.detail = false;
                o.keys.shown_at = now;
            }
        }
        Act::TogglePublic => {
            if let Some(o) = app.open_mut() {
                o.keys.pub_expanded = !o.keys.pub_expanded;
            }
        }
        Act::CopyPublic | Act::CopyFingerprint => {
            let Some(k) = selected else { return };
            let (value, what, key) = if matches!(act, Act::CopyPublic) {
                (k.public_key, "Public key", "pub")
            } else {
                (k.fingerprint, "Fingerprint", "fp")
            };
            match app.copy_plain(&value) {
                Ok(()) => {
                    if let Some(o) = app.open_mut() {
                        o.keys.copied = Some((key, now));
                    }
                    ui.toast(Toast::new(format!("{what} copied")));
                }
                Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
            }
        }
        Act::Generate => start_generate(app, now),
        Act::Import => start_import(app),
        Act::Export => {
            let Some(k) = selected else { return };
            if let Some(o) = app.open_mut() {
                o.keys.export = Some(ExportForm {
                    focus: 2,
                    key: k.id,
                    path: key_file(&o.ssh_dir, &k.name),
                    passphrase: Zeroizing::default(),
                    overwrite: false,
                    error: None,
                });
            }
        }
        Act::Rename => {
            let Some(k) = selected else { return };
            if let Some(o) = app.open_mut() {
                o.keys.rename = Some(RenameForm { focus: 2, key: k.id, name: k.name, comment: k.comment, confirm_delete: false });
            }
        }
        Act::GoHost(id) => {
            if let Some(o) = app.open_mut() {
                o.section = Section::SshHosts;
                o.hosts.selected = Some(id);
                o.hosts.detail = true;
            }
        }
        Act::SubmitGenerate => {
            let Some(o) = app.open_mut() else { return };
            let Some(f) = o.keys.generate.as_mut() else { return };
            if f.job.is_some() {
                return;
            }
            let name = f.name.trim();
            if name.is_empty() {
                f.error = Some("Give it a name.".into());
                return;
            }
            if o.vault.ssh_keys.iter().any(|k| k.name.eq_ignore_ascii_case(name)) {
                f.error = Some("A key with that name already exists.".into());
                return;
            }
            let comment = if f.comment.trim().is_empty() { name.to_owned() } else { f.comment.trim().to_owned() };
            let kind = if f.kind == 1 { Kind::Rsa(4096) } else { Kind::Ed25519 };
            let (tx, rx) = mpsc::channel();
            // RSA 4096 takes seconds; never block the frame.
            std::thread::spawn(move || {
                let _ = tx.send(sshkeys::generate(kind, &comment).map_err(|e| e.to_string()));
            });
            f.job = Some(rx);
            f.error = None;
            f.started = now;
        }
        Act::SubmitImport => {
            let Some(o) = app.open_mut() else { return };
            let Some(f) = o.keys.import.as_mut() else { return };
            let name = f.name.trim().to_owned();
            if name.is_empty() {
                f.error = Some("Give it a name.".into());
                return;
            }
            let kp = match sshkeys::import(&f.text, f.encrypted.then_some(f.passphrase.as_str())) {
                Ok(kp) => kp,
                Err(e) => {
                    f.error = Some(match e {
                        wardlight_ssh::Error::NeedsPassphrase => "Enter the key's passphrase.".into(),
                        wardlight_ssh::Error::WrongPassphrase => "That passphrase doesn't open this key.".into(),
                        other => other.to_string(),
                    });
                    return;
                }
            };
            if let Some(dup) = o.vault.ssh_keys.iter().find(|k| k.fingerprint == kp.fingerprint) {
                f.error = Some(format!("This key is already in the vault as “{}”.", dup.name));
                return;
            }
            let key = sshkeys::to_vault(kp, &name);
            let id = key.id;
            o.vault.ssh_keys.push(key);
            o.keys.selected = Some(id);
            o.keys.import = None;
            app.persist();
            ui.toast(Toast::new(format!("Imported “{name}”")).success());
        }
        Act::ChooseExportPath => {
            let Some(f) = app.open().and_then(|o| o.keys.export.as_ref()) else { return };
            let p = expand_home(&f.path);
            let req = PickRequest::new(PickFor::ExportKey, PickKind::Save, "Export private key")
                .dir(p.parent().filter(|d| d.exists()).map(Path::to_path_buf).or_else(|| app.open().map(|o| o.ssh_dir.clone())))
                .name(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            app.pick = Some(req);
        }
        Act::SubmitExport => {
            let Some(o) = app.open_mut() else { return };
            let Some(f) = o.keys.export.as_mut() else { return };
            let Some(k) = o.vault.ssh_key(f.key) else { return };
            let path = expand_home(&f.path);
            if f.path.trim().is_empty() || path.file_name().is_none() {
                f.error = Some("Choose where to write the key.".into());
                return;
            }
            let res = sshkeys::export_private(&k.private_key, &f.passphrase)
                .and_then(|text| sshkeys::write_key_files(&path, &text, &k.public_key, f.overwrite));
            match res {
                Ok(()) => {
                    let shown = tilde(&path);
                    let enc = !f.passphrase.is_empty();
                    o.keys.export = None;
                    ui.toast(
                        Toast::new("Key exported")
                            .description(format!("{shown} ({}, 0600) and {shown}.pub", if enc { "encrypted" } else { "no passphrase" }))
                            .success(),
                    );
                }
                Err(e) => {
                    f.error = Some(match e {
                        wardlight_ssh::Error::Key(m) if m.ends_with("already exists") => {
                            "That file already exists. Turn on “Replace the existing file” or pick another name.".into()
                        }
                        other => other.to_string(),
                    });
                }
            }
        }
        Act::SubmitRename => {
            let Some(o) = app.open_mut() else { return };
            let Some(f) = o.keys.rename.take() else { return };
            let name = f.name.trim().to_owned();
            if name.is_empty() {
                o.keys.rename = Some(f);
                return;
            }
            if let Some(k) = o.vault.ssh_keys.iter_mut().find(|k| k.id == f.key) {
                k.name = name;
                if k.comment != f.comment.trim() {
                    k.comment = f.comment.trim().to_owned();
                    // Keep the public line's comment in step.
                    let mut parts: Vec<&str> = k.public_key.split_whitespace().take(2).collect();
                    if !k.comment.is_empty() {
                        parts.push(&k.comment);
                    }
                    k.public_key = parts.join(" ");
                }
                k.updated_at = wardlight_vault::time::now_ms();
            }
            app.persist();
        }
        Act::Delete => {
            let Some(o) = app.open_mut() else { return };
            let Some(f) = o.keys.rename.take() else { return };
            o.vault.ssh_keys.retain(|k| k.id != f.key);
            for h in o.vault.ssh_hosts.iter_mut().filter(|h| h.key_id == Some(f.key)) {
                h.key_id = None;
                h.updated_at = wardlight_vault::time::now_ms();
            }
            o.keys.selected = None;
            app.persist();
            ui.toast(Toast::new("Key deleted"));
        }
    }
}
