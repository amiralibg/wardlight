//! SSH Hosts: list, detail, edit; copy the ssh command, open it in a
//! terminal; import from ~/.ssh/config and write Wardlight's managed block
//! back after a diff preview.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Justify, Key, Rect, Sides, TextRole, Token, Ui, vec2};
use std::path::Path;

use uuid::Uuid;
use wardlight_ssh::config::{self, Pending};
use wardlight_ssh::diff::{self, Op};
use wardlight_ssh::launch;
use wardlight_vault::{SshHost, Vault};

use super::keys::{expand_home, key_file, tilde};
use super::{Fit, kit};
use crate::state::{App, ConfigCache, HostDraft, HostImport, Open, Section, WriteForm};

enum Act {
    Select(Uuid),
    Back,
    New,
    Edit,
    Save,
    Cancel,
    ForceCancel,
    AskDelete,
    Delete,
    CopyCommand,
    Terminal,
    Import,
    ConfirmImport,
    Write,
    ConfirmWrite,
    GoKey(Uuid),
    Tag(String),
    ClearFilter,
}

/// A path in the SSH folder as `~/.ssh/...` (the demo's scratch folder
/// stands in for `~/.ssh`).
fn shown(ssh_dir: &Path, p: &Path) -> String {
    match p.strip_prefix(ssh_dir) {
        Ok(rest) => format!("~/.ssh/{}", rest.display()),
        Err(_) => tilde(p),
    }
}

/// The config file Wardlight manages.
fn config_path(o: &Open) -> std::path::PathBuf {
    o.ssh_dir.join("config")
}

/// IdentityFile for a host's linked vault key, if that key's file exists
/// (Wardlight writes key files only when you export them).
fn identity_for(ssh_dir: &Path, v: &Vault, h: &SshHost) -> Option<String> {
    let k = h.key_id.and_then(|id| v.ssh_key(id))?;
    let shown = key_file(ssh_dir, &k.name);
    expand_home(&shown).exists().then_some(shown)
}

fn block(o: &Open) -> String {
    config::render_block(&o.vault.ssh_hosts, |h| identity_for(&o.ssh_dir, &o.vault, h))
}

/// Re-reads ~/.ssh/config at most every 2 s, and recomputes what's pending.
fn refresh(o: &mut Open, now: f64, force: bool) {
    let stale = o.hosts.config.as_ref().is_none_or(|c| now - c.read_at > 2.0);
    if !(force || stale) {
        return;
    }
    let path = config_path(o);
    let text = config::read(&path).map_err(|e| e.to_string());
    o.hosts.pending = match &text {
        Ok(t) => config::pending(t, &block(o)),
        Err(_) => Pending::default(),
    };
    o.hosts.config = Some(ConfigCache { path, text, read_at: now });
}

fn visible(o: &Open) -> Vec<usize> {
    let q = o.hosts.query.trim().to_lowercase();
    let mut idx: Vec<usize> = (0..o.vault.ssh_hosts.len())
        .filter(|&i| {
            let h = &o.vault.ssh_hosts[i];
            o.hosts.tag.as_ref().is_none_or(|t| h.tags.contains(t))
                && (q.is_empty()
                    || h.alias.to_lowercase().contains(&q)
                    || h.hostname.to_lowercase().contains(&q)
                    || h.user.to_lowercase().contains(&q)
                    || h.tags.iter().any(|t| t.contains(&q)))
        })
        .collect();
    idx.sort_by_key(|&i| o.vault.ssh_hosts[i].alias.to_lowercase());
    idx
}

fn target(h: &SshHost) -> String {
    let host = if h.hostname.is_empty() { &h.alias } else { &h.hostname };
    let mut s = if h.user.is_empty() { host.clone() } else { format!("{}@{host}", h.user) };
    if h.port != 22 && h.port != 0 {
        s.push_str(&format!(":{}", h.port));
    }
    s
}

/// The command to run: just `ssh alias` when the written config already has
/// this host as it is now, the full command otherwise.
fn command(o: &Open, h: &SshHost) -> Vec<String> {
    let in_config = o.hosts.config.as_ref().and_then(|c| c.text.as_ref().ok()).is_some_and(|t| {
        config::parse(t).iter().any(|s| s.managed && s.patterns.contains(&h.alias))
    });
    let current = !o.hosts.pending.added.contains(&h.alias) && !o.hosts.pending.changed.contains(&h.alias);
    launch::ssh_args(h, identity_for(&o.ssh_dir, &o.vault, h).as_deref(), in_config && current)
}

pub fn new_host(app: &mut App) {
    if let Some(o) = app.open_mut() {
        o.section = Section::SshHosts;
        let mut h = SshHost::default();
        if let Some(t) = &o.hosts.tag {
            h.tags.push(t.clone());
        }
        o.hosts.selected = Some(h.id);
        o.hosts.detail = true;
        o.hosts.draft = Some(draft_of(&h, true));
    }
}

fn draft_of(h: &SshHost, is_new: bool) -> HostDraft {
    let port = if h.port == 0 { "22".into() } else { h.port.to_string() };
    let identity = h.identity_file.clone().unwrap_or_default();
    let options = h.options.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join("\n");
    let snapshot = (
        h.alias.clone(),
        h.hostname.clone(),
        port.clone(),
        h.user.clone(),
        h.key_id,
        identity.clone(),
        h.jump_host.clone(),
        options.clone(),
        h.tags.clone(),
    );
    HostDraft { host: h.clone(), is_new, port, identity, options, error: None, focus: 2, snapshot }
}

pub fn start_import(app: &mut App, ui: &mut Ui) {
    let Some(path) = app.open().map(config_path) else { return };
    let text = match config::read(&path) {
        Ok(t) => t,
        Err(e) => {
            ui.toast(Toast::new("Couldn't read ~/.ssh/config").description(e.to_string()).danger());
            return;
        }
    };
    let Some(o) = app.open_mut() else { return };
    o.section = Section::SshHosts;
    let found: Vec<(SshHost, bool, bool)> = config::import_hosts(&text)
        .into_iter()
        .map(|h| {
            let exists = o.vault.ssh_hosts.iter().any(|x| x.alias == h.alias);
            (h, !exists, exists)
        })
        .collect();
    if found.is_empty() {
        ui.toast(Toast::new("No hosts to import").description(format!("{} has no Host sections outside Wardlight's block.", shown(&o.ssh_dir, &path))));
        return;
    }
    o.hosts.import = Some(HostImport { found, path });
}

fn list(ui: &mut Ui, o: &mut Open, fit: Fit, idx: &[usize], acts: &mut Vec<Act>, hints: bool) {
    let col = ui.column().fill_height().pad(Sides { left: 6.0, right: 8.0, top: 10.0, bottom: 6.0 }).gap(8);
    let col = match fit {
        Fit::Wide => col.width(330.0),
        Fit::Medium => col.width(290.0),
        Fit::Narrow => col.fill_width(),
    };
    let total = o.vault.ssh_hosts.len();
    let pending = o.hosts.pending.clone();
    let has_tag = o.hosts.tag.is_some();
    col.show(|ui| {
        ui.row().fill_width().pad(Sides::xy(8.0, 0.0)).gap(6).align(Align::Center).show(|ui| {
            let fg = ui.color(Token::Foreground);
            let title = o.hosts.tag.as_ref().map(|t| format!("#{t}")).unwrap_or_else(|| "SSH Hosts".into());
            kit::text(ui, title, TextRole::Heading2, None, fg);
            if has_tag && kit::ghost_chip(ui, "×", "all") {
                acts.push(Act::ClearFilter);
            }
            ui.spacer();
            if kit::key_chip(ui, if hints { "I" } else { "" }, "import", false) {
                acts.push(Act::Import);
            }
            if kit::key_chip(ui, &kit::cmd("N"), "new", false) {
                acts.push(Act::New);
            }
        });
        let results = (!o.hosts.query.is_empty()).then_some(idx.len());
        ui.row().fill_width().pad(Sides::xy(8.0, 0.0)).show(|ui| {
            ui.search_field(&mut o.hosts.query)
                .placeholder(format!("filter {total} hosts"))
                .shortcut(kit::cmd("F"))
                .results(results)
                .cmd_key('f')
                .fill_width()
                .id("hosts-search");
        });
        let now = ui.time();
        if let Some(since) = o.lights.update(2, o.vault.ssh_hosts.is_empty(), now) {
            ui.column().fill().justify(Justify::Center).align(Align::Center).show(|ui| {
                kit::lighting(ui, since, kit::WardCore::Icon("server"), "Host added");
            });
            return;
        }
        if idx.is_empty() {
            ui.column().fill().justify(Justify::Center).align(Align::Center).pad(Sides::xy(20.0, 28.0)).show(|ui| {
                if total == 0 {
                    kit::empty_actions(
                        ui,
                        132.0,
                        kit::WardCore::Icon("server"),
                        "No SSH hosts yet",
                        "Add a host, or import the Host blocks already in ~/.ssh/config.",
                        |ui| {
                            if kit::key_chip(ui, &kit::cmd("N"), "new", true) {
                                acts.push(Act::New);
                            }
                            if kit::key_chip(ui, if hints { "I" } else { "" }, "import ~/.ssh/config", false) {
                                acts.push(Act::Import);
                            }
                        },
                    );
                } else {
                    kit::empty_actions(
                        ui,
                        92.0,
                        kit::WardCore::Icon("search"),
                        "Nothing matches",
                        "Search looks at aliases, hostnames, users and tags.",
                        |ui| {
                            if kit::key_chip(ui, "", "clear filters", false) {
                                acts.push(Act::ClearFilter);
                            }
                        },
                    );
                }
            });
            return;
        }
        if o.hosts.scroll_to_selected {
            o.hosts.scroll_to_selected = false;
            if let Some(sel) = o.hosts.selected
                && let Some(pos) = idx.iter().position(|&i| o.vault.ssh_hosts[i].id == sel)
            {
                kit::scroll_into_view(ui, "hosts-list", ("host", sel), pos, 54.0);
            }
        }
        let (ok, core) = (ui.color(Token::Success), kit::core(ui));
        ui.scroll("hosts-list").show(|ui| {
            ui.column().fill_width().gap(2).show(|ui| {
                for (n, &i) in idx.iter().enumerate() {
                    let h = &o.vault.ssh_hosts[i];
                    let appear = kit::appear(ui, o.hosts.shown_at, n);
                    let flag = if pending.added.contains(&h.alias) {
                        Some(("+ new", ok))
                    } else if pending.changed.contains(&h.alias) {
                        Some(("~ edited", core))
                    } else {
                        None
                    };
                    let title = if h.alias.is_empty() { "untitled" } else { h.alias.as_str() };
                    if kit::item_row(ui, ("host", h.id), kit::Glyph::Icon("server"), title, &target(h), flag, o.hosts.selected == Some(h.id), appear) {
                        acts.push(Act::Select(h.id));
                    }
                }
            });
        });
        let c = ui.color(Token::TextMuted);
        let n = pending.total();
        ui.row().pad(Sides::xy(8.0, 4.0)).align(Align::Center).show(|ui| {
            if n > 0 {
                let id = ui.make_id("hosts-pending-bar");
                let ix = ui.interact(id, Sense::CLICK, false);
                let core = kit::core(ui);
                let fill = core.with_alpha(if ix.hovered { 0.16 } else { 0.08 });
                ui.begin(
                    Style { dir: Dir::Row, width: Size::FILL, pad: Sides::xy(8.0, 4.0), align: Align::Center, ..Style::default() },
                    Some(id),
                    Sense::CLICK,
                    CursorIcon::Pointer,
                    false,
                    Some(Box::new(move |cx, r| {
                        cx.painter.rrect(r, lumen_gpui::lumen_core::math::Corners::all(6.0), fill, 0.0, lumen_gpui::lumen_core::Color::TRANSPARENT);
                    })),
                );
                kit::mono(ui, format!("{} not in ssh config · W write", plural(n, "change")), 11.0, core);
                ui.end();
                if ix.clicked {
                    acts.push(Act::Write);
                }
            } else if hints {
                kit::mono(ui, "↑↓ move · ↵ terminal · C copy · E edit", 11.0, c);
            }
        });
    });
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

fn detail(ui: &mut Ui, o: &Open, fit: Fit, acts: &mut Vec<Act>, hints: bool) {
    let Some(h) = o.hosts.selected.and_then(|id| o.vault.ssh_host(id)) else {
        kit::panel(ui, |ui| {
            ui.column().fill().justify(Justify::Center).align(Align::Center).pad(Sides::xy(32.0, 32.0)).show(|ui| {
                if o.vault.ssh_hosts.is_empty() {
                    let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
                    ui.column().width(360.0).align(Align::Center).gap(10).show(|ui| {
                        kit::centered(ui, "Keep ~/.ssh/config tidy", TextRole::Heading2, fg, 340.0);
                        kit::centered(
                            ui,
                            "Store aliases, jump hosts and keys in the vault, then preview a diff before writing Wardlight's managed block.",
                            TextRole::Body,
                            sec,
                            340.0,
                        );
                    });
                } else {
                    kit::empty(ui, 92.0, kit::WardCore::Icon("server"), "Nothing selected", "Pick a host from the list.");
                }
            });
        });
        return;
    };
    let narrow = fit == Fit::Narrow;
    let kh = |s: &'static str| if hints { s } else { "" };
    let cmd = launch::command_line(&command(o, h));
    let key = h.key_id.and_then(|id| o.vault.ssh_key(id));
    let key_on_disk = identity_for(&o.ssh_dir, &o.vault, h);
    let copied = o.hosts.copied;
    let pad = Sides { left: if narrow { 16.0 } else { 40.0 }, right: if narrow { 16.0 } else { 40.0 }, top: 14.0, bottom: 28.0 };
    kit::panel(ui, |ui| {
        ui.scroll("host-detail").show(|ui| {
            kit::panel_column(ui, 780.0, pad, |ui| {
                ui.row().fill_width().gap(6).align(Align::Center).show(|ui| {
                    if narrow && ui.button("SSH Hosts").ghost().small().icon("chevron-left").clicked() {
                        acts.push(Act::Back);
                    }
                    ui.spacer();
                    if kit::key_chip(ui, kh("E"), "edit", false) {
                        acts.push(Act::Edit);
                    }
                });
                ui.column().fill_width().align(Align::Center).gap(4).pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 20.0 }).show(|ui| {
                    kit::ring_glyph(ui, "", Some("server"), 62.0, 1.0);
                    let fg = ui.color(Token::Foreground);
                    ui.row().pad(Sides { left: 0.0, right: 0.0, top: 10.0, bottom: 0.0 }).show(|ui| kit::text(ui, h.alias.clone(), TextRole::Heading1, None, fg));
                    let muted = ui.color(Token::TextMuted);
                    kit::mono(ui, if cmd.len() > 64 { format!("ssh {}", h.alias) } else { cmd.clone() }, 12.0, muted);
                });
                let fg = ui.color(Token::Foreground);
                let muted = ui.color(Token::TextMuted);
                let mono_row = |ui: &mut Ui, k: &str, v: String| {
                    kit::kv_row(ui, k, |ui| kit::mono_wrap(ui, v, 13.0, fg), |_| {});
                };
                mono_row(ui, "hostname", if h.hostname.is_empty() { h.alias.clone() } else { h.hostname.clone() });
                if !h.user.is_empty() {
                    mono_row(ui, "user", h.user.clone());
                }
                if h.port != 22 && h.port != 0 {
                    mono_row(ui, "port", h.port.to_string());
                }
                match (key, &h.identity_file) {
                    (Some(k), _) => {
                        kit::kv_row(
                            ui,
                            "key",
                            |ui| {
                                ui.row().gap(10).align(Align::Center).wrap().show(|ui| {
                                    kit::text(ui, k.name.clone(), TextRole::Body, Some(14.5), fg);
                                    kit::mono(ui, format!("{} · {}", wardlight_ssh::keys::type_label(&k.public_key), kit::short_fp(&k.fingerprint)), 11.5, muted);
                                });
                                if key_on_disk.is_none() {
                                    let core = kit::core(ui);
                                    kit::mono_wrap(ui, "not on disk yet · export it from SSH Keys (X) so ssh can use it", 11.5, core);
                                }
                            },
                            |ui| {
                                if kit::key_chip(ui, "", "open key", false) {
                                    acts.push(Act::GoKey(k.id));
                                }
                            },
                        );
                    }
                    (None, Some(path)) => mono_row(ui, "identity", path.clone()),
                    (None, None) => kit::kv_row(ui, "key", |ui| kit::mono(ui, "ssh's defaults (agent, ~/.ssh/id_*)", 12.0, muted), |_| {}),
                }
                if !h.jump_host.is_empty() {
                    mono_row(ui, "jump", h.jump_host.clone());
                }
                if !h.options.is_empty() {
                    let text = h.options.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join("\n");
                    kit::kv_row(ui, "options", |ui| kit::mono_wrap(ui, text, 12.5, fg), |_| {});
                }
                if !h.tags.is_empty() {
                    kit::kv_row(
                        ui,
                        "tags",
                        |ui| {
                            ui.row().gap(6).wrap().show(|ui| {
                                for t in &h.tags {
                                    if kit::key_chip(ui, "", &format!("#{t}"), false) {
                                        acts.push(Act::Tag(t.clone()));
                                    }
                                }
                            });
                        },
                        |_| {},
                    );
                }
                kit::kv_row(
                    ui,
                    "command",
                    |ui| kit::code_block(ui, cmd.clone()),
                    |_| {},
                );
                let c_cmd = kit::is_copied(ui, copied, "cmd");
                kit::kv_row(
                    ui,
                    "actions",
                    |ui| {
                        ui.row().gap(8).wrap().show(|ui| {
                            if kit::key_chip(ui, kh("↵"), "open in terminal", true) {
                                acts.push(Act::Terminal);
                            }
                            if kit::key_chip_copied(ui, kh("C"), "copy command", false, c_cmd) {
                                acts.push(Act::CopyCommand);
                            }
                            if kit::key_chip(ui, kh("W"), "write config", false) {
                                acts.push(Act::Write);
                            }
                        });
                    },
                    |_| {},
                );
            });
        });
    });
}

fn editor(ui: &mut Ui, o: &mut Open, fit: Fit, acts: &mut Vec<Act>) {
    let narrow = fit == Fit::Narrow;
    let mut keys: Vec<(Option<Uuid>, String)> = vec![(None, "none · use the identity file or ssh's defaults".into())];
    keys.extend(o.vault.ssh_keys.iter().map(|k| (Some(k.id), format!("{} · {}", k.name, wardlight_ssh::keys::type_label(&k.public_key)))));
    let aliases: Vec<String> = o.vault.ssh_hosts.iter().map(|h| h.alias.clone()).collect();
    let Some(d) = o.hosts.draft.as_mut() else { return };
    kit::panel(ui, |ui| {
        ui.scroll("host-edit").show(|ui| {
            let side = if narrow { 16.0 } else { 40.0 };
            let pad = Sides { left: side, right: side, top: 18.0, bottom: 28.0 };
            kit::panel_column(ui, 760.0, pad, |ui| {
                ui.column().fill_width().gap(14).show(|ui| {
                    ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                        let fg = ui.color(Token::Foreground);
                        kit::text(ui, if d.is_new { "New host" } else { "Edit host" }, TextRole::Heading2, None, fg);
                        ui.spacer();
                        if !d.is_new && kit::key_chip(ui, "", "delete", false) {
                            acts.push(Act::AskDelete);
                        }
                        if kit::key_chip(ui, "esc", "cancel", false) {
                            acts.push(Act::Cancel);
                        }
                        if kit::key_chip(ui, &kit::cmd("↵"), "save", true) {
                            acts.push(Act::Save);
                        }
                    });
                    let r = ui
                        .text_input(&mut d.host.alias)
                        .label("Alias")
                        .placeholder("prod-api")
                        .helper("What you type after ssh. No spaces.")
                        .error(d.error.clone())
                        .mono()
                        .fill_width()
                        .id("host-alias")
                        .show();
                    if d.focus > 0 {
                        ui.request_focus(r.id);
                        d.focus -= 1;
                        ui.request_repaint_after(0.0);
                    }
                    ui.row().fill_width().gap(12).show(|ui| {
                        ui.column().fill_width().show(|ui| {
                            ui.text_input(&mut d.host.hostname).label("Hostname").placeholder("10.20.0.14").mono().fill_width().id("host-hostname");
                        });
                        ui.column().width(110.0).show(|ui| {
                            ui.text_input(&mut d.port).label("Port").mono().fill_width().id("host-port");
                        });
                    });
                    ui.text_input(&mut d.host.user).label("User").placeholder("deploy").mono().fill_width().id("host-user");
                    let opts: Vec<(Option<Uuid>, &str)> = keys.iter().map(|(id, l)| (*id, l.as_str())).collect();
                    ui.select(&mut d.host.key_id, &opts).label("Key").fill_width().show();
                    if d.host.key_id.is_none() {
                        ui.text_input(&mut d.identity)
                            .label("Identity file")
                            .placeholder("~/.ssh/id_ed25519")
                            .helper("Optional. A key file on disk, for keys that aren't in the vault.")
                            .mono()
                            .fill_width()
                            .id("host-identity");
                    }
                    let jump_help = {
                        let others: Vec<&str> = aliases.iter().map(String::as_str).filter(|a| *a != d.host.alias && !a.is_empty()).take(4).collect();
                        if others.is_empty() { "Optional. Another host to hop through (ProxyJump).".to_owned() } else { format!("Optional. Another host to hop through, e.g. {}.", others.join(", ")) }
                    };
                    ui.text_input(&mut d.host.jump_host).label("Jump host").placeholder("bastion").helper(jump_help).mono().fill_width().id("host-jump");
                    ui.text_area(&mut d.options).label("Other options").placeholder("ServerAliveInterval 30").rows(2, 8).fill_width();
                    ui.tag_input(&mut d.host.tags).label("Tags").placeholder("add a tag").lowercase(true);
                });
            });
        });
    });
    let alias = d.host.alias.clone();
    let mut confirm = o.hosts.confirm_delete;
    let mut discard = o.hosts.confirm_discard;
    let mut do_delete = false;
    ui.dialog("delete-host", &mut confirm)
        .title(format!("Delete “{alias}”?"))
        .description("It's removed from the vault. The next “write config” takes it out of ~/.ssh/config too.")
        .width(420.0)
        .show(|ui| {
            ui.row().fill_width().gap(8).show(|ui| {
                ui.spacer();
                if kit::key_chip(ui, "esc", "cancel", false) {
                    ui.close_layer();
                }
                if ui.button("Delete").danger().clicked() {
                    do_delete = true;
                }
            });
        });
    if do_delete {
        acts.push(Act::Delete);
        confirm = false;
    }
    let mut do_discard = false;
    ui.dialog("discard-host", &mut discard)
        .title("Discard unsaved changes?")
        .description("Your edits to this SSH host haven't been saved yet.")
        .width(400.0)
        .show(|ui| {
            ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                ui.spacer();
                if kit::key_chip(ui, "esc", "keep editing", false) {
                    ui.close_layer();
                }
                if ui.button("Discard").danger().clicked() {
                    do_discard = true;
                }
            });
        });
    if do_discard {
        acts.push(Act::ForceCancel);
        discard = false;
    }
    o.hosts.confirm_delete = confirm;
    o.hosts.confirm_discard = discard;
    if ui.key_pressed(Key::Escape) && !confirm && !discard {
        acts.push(Act::Cancel);
    }
    if ui.modifiers().command() && ui.key_down(Key::Enter) {
        acts.push(Act::Save);
    }
}

fn import_dialog(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let ssh_dir = o.ssh_dir.clone();
    let Some(f) = o.hosts.import.as_mut() else { return };
    let mut open = true;
    let n = f.found.iter().filter(|x| x.1).count();
    ui.dialog("host-import", &mut open)
        .title("Import from ~/.ssh/config")
        .description(format!("Found {} in {}. The file isn't changed.", plural(f.found.len(), "host"), shown(&ssh_dir, &f.path)))
        .width(560.0)
        .show(|ui| {
            ui.column().fill_width().gap(12).show(|ui| {
                ui.scroll("host-import-list").height((f.found.len() as f32 * 46.0).min(300.0)).show(|ui| {
                    ui.column().fill_width().gap(2).show(|ui| {
                        for (h, on, exists) in f.found.iter_mut() {
                            ui.row().fill_width().gap(10).align(Align::Center).show(|ui| {
                                ui.checkbox("", on);
                                let fg = ui.color(Token::Foreground);
                                let muted = ui.color(Token::TextMuted);
                                ui.column().fill_width().show(|ui| {
                                    kit::mono(ui, h.alias.clone(), 13.0, fg);
                                    kit::mono(ui, target(h), 11.5, muted);
                                });
                                if *exists {
                                    let core = kit::core(ui);
                                    kit::mono(ui, "already in vault", 10.5, core);
                                }
                            });
                        }
                    });
                });
                if f.found.iter().any(|x| x.1 && x.2) {
                    kit::note(ui, "triangle-alert", "Hosts already in the vault are replaced by the version in the file.", false);
                }
                ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                    ui.spacer();
                    if kit::key_chip(ui, "esc", "cancel", false) {
                        ui.close_layer();
                    }
                    if n > 0 && kit::key_chip(ui, "↵", &format!("import {}", plural(n, "host")), true) {
                        acts.push(Act::ConfirmImport);
                    }
                });
            });
        });
    if open && ui.key_pressed(Key::Enter) {
        acts.push(Act::ConfirmImport);
    }
    if !open {
        o.hosts.import = None;
    }
}

/// The diff, drawn as rows with a line-number gutter and flat tinted fills.
fn diff_view(ui: &mut Ui, lines: &[diff::Line]) {
    let (ok, bad, muted, fg, acc) = (ui.color(Token::Success), ui.color(Token::Danger), ui.color(Token::TextMuted), ui.color(Token::TextSecondary), ui.color(Token::Accent));
    let bg = ui.color(Token::Background);
    let line = ui.color(Token::BorderSubtle);
    ui.begin(
        Style { width: Size::FILL, pad: Sides::xy(0.0, 6.0), ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| {
            cx.painter.rect(r, bg);
            cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line);
            cx.painter.rect(Rect { min: vec2(r.min.x, r.max.y - 1.0), max: r.max }, line);
        })),
    );
    let mut st = ui.text_style(TextRole::Mono);
    st.size = 12.0;
    st.line_height = 19.0;
    for l in lines {
        let marker = l.text.trim_start().starts_with(config::BEGIN) || l.text.trim_start().starts_with(config::END);
        let (tint, sign, color) = match l.op {
            Op::Add => (Some(ok.with_alpha(0.12)), "+", ok),
            Op::Del => (Some(bad.with_alpha(0.12)), "-", bad),
            Op::Fold => (None, " ", muted),
            Op::Same => (None, " ", if marker { acc } else { fg }),
        };
        ui.begin(
            Style { dir: Dir::Row, width: Size::FILL, pad: Sides::xy(12.0, 0.0), gap: 10.0, ..Style::default() },
            None,
            Sense::NONE,
            CursorIcon::Default,
            false,
            Some(Box::new(move |cx, r| {
                if let Some(t) = tint {
                    cx.painter.rect(r, t);
                }
            })),
        );
        let num = match l.op {
            Op::Del => l.old,
            _ => l.new.or(l.old),
        }
        .map(|n| n.to_string())
        .unwrap_or_default();
        ui.text_leaf(format!("{num:>4}"), st, muted, false, false, Style { width: Size::Fixed(36.0), ..Style::default() });
        let text = if l.op == Op::Fold { format!("⋯ {}", l.text) } else { format!("{sign} {}", l.text) };
        ui.text_leaf(text, st, color, false, true, Style { width: Size::FILL, ..Style::default() });
        ui.end();
    }
    ui.end();
}

fn write_dialog(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let ssh_dir = o.ssh_dir.clone();
    let scratch = config::home().map(|h| h.join(".ssh")).as_deref() != Some(ssh_dir.as_path());
    let Some(f) = o.hosts.write.as_mut() else { return };
    let mut open = true;
    let title = format!("Write to {}", shown(&ssh_dir, &f.path));
    let desc = format!(
        "Only the lines between the wardlight markers change. Your other {} stay as they are.",
        plural(f.other_lines, "line")
    ) + if scratch { " (Demo: this is a scratch copy, not your real ~/.ssh/config.)" } else { "" };
    ui.dialog("host-write", &mut open).title(title).description(desc).width(760.0).show(|ui| {
        ui.column().fill_width().gap(12).show(|ui| {
            let (ok, core, bad, muted) = (ui.color(Token::Success), kit::core(ui), ui.color(Token::Danger), ui.color(Token::TextMuted));
            let p = &f.pending;
            ui.row().gap(16).show(|ui| {
                if p.total() == 0 {
                    kit::mono(ui, "no changes · the file already matches the vault", 11.5, muted);
                }
                if !p.added.is_empty() {
                    kit::mono(ui, format!("+{}", plural(p.added.len(), "host")), 11.5, ok);
                }
                if !p.changed.is_empty() {
                    kit::mono(ui, format!("~{} changed", p.changed.len()), 11.5, core);
                }
                if !p.removed.is_empty() {
                    kit::mono(ui, format!("−{} removed", p.removed.len()), 11.5, bad);
                }
            });
            ui.scroll("host-write-diff").height((f.lines.len() as f32 * 19.0 + 14.0).min(360.0)).show(|ui| diff_view(ui, &f.lines));
            if !f.missing_keys.is_empty() {
                kit::note(
                    ui,
                    "triangle-alert",
                    format!(
                        "{} not on disk, so the block has no IdentityFile for {}. Export from SSH Keys first if ssh should use {}.",
                        f.missing_keys.join(", "),
                        if f.missing_keys.len() == 1 { "its hosts" } else { "their hosts" },
                        if f.missing_keys.len() == 1 { "it" } else { "them" }
                    ),
                    false,
                );
            }
            if let Some(e) = &f.error {
                kit::note(ui, "triangle-alert", e.clone(), true);
            }
            ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                ui.checkbox(format!("Keep a copy at {}.wardlight.bak", shown(&ssh_dir, &f.path)), &mut f.backup);
                ui.spacer();
                if kit::key_chip(ui, "esc", "cancel", false) {
                    ui.close_layer();
                }
                if f.pending.total() > 0 && f.error.is_none() && kit::key_chip(ui, "↵", "write changes", true) {
                    acts.push(Act::ConfirmWrite);
                }
            });
        });
    });
    if open && ui.key_pressed(Key::Enter) && f.pending.total() > 0 {
        acts.push(Act::ConfirmWrite);
    }
    if !open {
        o.hosts.write = None;
    }
}

pub fn view(ui: &mut Ui, app: &mut App, fit: Fit) {
    let hints = app.settings.key_hints;
    let mut acts = Vec::new();
    if let Some(id) = app.terminal_request.take() {
        acts.push(Act::Select(id));
        acts.push(Act::Terminal);
    }
    let now = ui.time();
    {
        let Some(o) = app.open_mut() else { return };
        if o.hosts.shown_at == 0.0 {
            o.hosts.shown_at = now;
        }
        refresh(o, now, false);
        ui.request_repaint_after(2.0);
        if std::mem::take(&mut o.hosts.auto_write) {
            acts.push(Act::Write);
        }
        let idx = visible(o);
        if o.hosts.selected.is_none_or(|s| o.vault.ssh_host(s).is_none()) && o.hosts.draft.as_ref().is_none_or(|d| !d.is_new) {
            o.hosts.selected = idx.first().map(|&i| o.vault.ssh_hosts[i].id);
        }
        let editing = o.hosts.draft.is_some();
        let show_list = fit != Fit::Narrow || !o.hosts.detail;
        let show_detail = fit != Fit::Narrow || o.hosts.detail;
        ui.row().fill().show(|ui| {
            if show_list {
                list(ui, o, fit, &idx, &mut acts, hints && fit == Fit::Wide);
            }
            if show_detail {
                if editing {
                    editor(ui, o, fit, &mut acts);
                } else {
                    detail(ui, o, fit, &mut acts, hints);
                }
            }
        });
        let dialog = o.hosts.import.is_some() || o.hosts.write.is_some();
        import_dialog(ui, o, &mut acts);
        write_dialog(ui, o, &mut acts);
        if !editing && !dialog {
            let pos = o.hosts.selected.and_then(|s| idx.iter().position(|&i| o.vault.ssh_hosts[i].id == s));
            if ui.shortcut(Key::ArrowDown)
                && let Some(&i) = idx.get(pos.map_or(0, |p| (p + 1).min(idx.len().saturating_sub(1))))
            {
                o.hosts.scroll_to_selected = true;
                acts.push(Act::Select(o.vault.ssh_hosts[i].id));
            }
            if ui.shortcut(Key::ArrowUp)
                && let Some(&i) = idx.get(pos.map_or(0, |p| p.saturating_sub(1)))
            {
                o.hosts.scroll_to_selected = true;
                acts.push(Act::Select(o.vault.ssh_hosts[i].id));
            }
            if ui.shortcut(Key::Enter) {
                acts.push(Act::Terminal);
            }
            for (key, act) in [('c', Act::CopyCommand), ('e', Act::Edit), ('w', Act::Write), ('i', Act::Import)] {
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

fn apply(ui: &mut Ui, app: &mut App, act: Act, now: f64) {
    let selected: Option<SshHost> = app.open().and_then(|o| o.hosts.selected.and_then(|s| o.vault.ssh_host(s).cloned()));
    match act {
        Act::Select(id) => {
            if let Some(o) = app.open_mut() {
                o.hosts.selected = Some(id);
                o.hosts.detail = true;
            }
        }
        Act::Back => {
            if let Some(o) = app.open_mut() {
                o.hosts.detail = false;
                o.hosts.shown_at = now;
            }
        }
        Act::New => new_host(app),
        Act::Edit => {
            if let (Some(h), Some(o)) = (selected, app.open_mut()) {
                o.hosts.draft = Some(draft_of(&h, false));
                o.hosts.confirm_discard = false;
            }
        }
        Act::Cancel => {
            if let Some(o) = app.open_mut() {
                if o.hosts.draft.as_ref().is_some_and(HostDraft::is_dirty) {
                    o.hosts.confirm_discard = true;
                } else if o.hosts.draft.take().is_some_and(|d| d.is_new) {
                    o.hosts.selected = None;
                }
            }
        }
        Act::ForceCancel => {
            if let Some(o) = app.open_mut() {
                o.hosts.confirm_discard = false;
                if o.hosts.draft.take().is_some_and(|d| d.is_new) {
                    o.hosts.selected = None;
                }
            }
        }
        Act::Tag(t) => {
            if let Some(o) = app.open_mut() {
                o.hosts.tag = Some(t);
                o.hosts.detail = false;
                o.hosts.shown_at = now;
            }
        }
        Act::ClearFilter => {
            if let Some(o) = app.open_mut() {
                o.hosts.tag = None;
                o.hosts.query.clear();
                o.hosts.shown_at = now;
            }
        }
        Act::AskDelete => {
            if let Some(o) = app.open_mut() {
                o.hosts.confirm_delete = true;
            }
        }
        Act::Delete => {
            if let Some(o) = app.open_mut()
                && let Some(d) = o.hosts.draft.take()
            {
                o.vault.ssh_hosts.retain(|h| h.id != d.host.id);
                o.hosts.selected = None;
                refresh(o, now, true);
            }
            app.persist();
        }
        Act::Save => {
            let Some(o) = app.open_mut() else { return };
            let hosts = &o.vault.ssh_hosts;
            let Some(d) = o.hosts.draft.as_mut() else { return };
            let alias = d.host.alias.trim().to_owned();
            let err = if alias.is_empty() {
                Some("Give it an alias.".to_owned())
            } else if alias.contains(char::is_whitespace) || alias.contains(['*', '?', '!']) {
                Some("Aliases can't have spaces or wildcards.".to_owned())
            } else if hosts.iter().any(|h| h.alias == alias && h.id != d.host.id) {
                Some("Another host already uses that alias.".to_owned())
            } else if d.port.trim().parse::<u16>().map_or(true, |p| p == 0) {
                Some("The port must be a number from 1 to 65535.".to_owned())
            } else {
                None
            };
            if err.is_some() {
                d.error = err;
                return;
            }
            let d = o.hosts.draft.take().unwrap();
            let mut h = d.host;
            h.alias = alias;
            h.hostname = h.hostname.trim().to_owned();
            h.user = h.user.trim().to_owned();
            h.jump_host = h.jump_host.trim().to_owned();
            h.port = d.port.trim().parse().unwrap_or(22);
            h.identity_file = if h.key_id.is_some() { None } else { Some(d.identity.trim().to_owned()).filter(|s| !s.is_empty()) };
            h.options = d
                .options
                .lines()
                .filter_map(|l| {
                    let l = l.trim();
                    if l.is_empty() || l.starts_with('#') {
                        return None;
                    }
                    let (k, v) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
                    Some((k.to_owned(), v.trim().to_owned()))
                })
                .collect();
            h.updated_at = wardlight_vault::time::now_ms();
            let id = h.id;
            match o.vault.ssh_hosts.iter_mut().find(|x| x.id == id) {
                Some(slot) => *slot = h,
                None => o.vault.ssh_hosts.push(h),
            }
            o.hosts.selected = Some(id);
            refresh(o, now, true);
            app.persist();
        }
        Act::CopyCommand => {
            let Some(h) = selected else { return };
            let Some(line) = app.open().map(|o| launch::command_line(&command(o, &h))) else { return };
            match app.copy_plain(&line) {
                Ok(()) => {
                    if let Some(o) = app.open_mut() {
                        o.hosts.copied = Some(("cmd", now));
                    }
                    ui.toast(Toast::new("Command copied").description(line));
                }
                Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
            }
        }
        Act::Terminal => {
            let Some(h) = selected else { return };
            let Some(args) = app.open().map(|o| command(o, &h)) else { return };
            if let Err(e) = launch::open_in_terminal(&args) {
                ui.toast(Toast::new("Couldn't open a terminal").description(e).danger());
            }
        }
        Act::GoKey(id) => {
            if let Some(o) = app.open_mut() {
                o.section = Section::SshKeys;
                o.keys.selected = Some(id);
            }
        }
        Act::Import => start_import(app, ui),
        Act::ConfirmImport => {
            let Some(o) = app.open_mut() else { return };
            let Some(f) = o.hosts.import.take() else { return };
            let mut n = 0;
            for (mut h, on, _) in f.found {
                if !on {
                    continue;
                }
                n += 1;
                match o.vault.ssh_hosts.iter_mut().find(|x| x.alias == h.alias) {
                    Some(slot) => {
                        h.id = slot.id;
                        h.created_at = slot.created_at;
                        h.key_id = slot.key_id;
                        h.tags = slot.tags.clone();
                        *slot = h;
                    }
                    None => o.vault.ssh_hosts.push(h),
                }
            }
            o.hosts.shown_at = now;
            refresh(o, now, true);
            app.persist();
            ui.toast(Toast::new(format!("Imported {}", plural(n, "host"))).success());
        }
        Act::Write => {
            let Some(o) = app.open_mut() else { return };
            refresh(o, now, true);
            let Some(c) = &o.hosts.config else { return };
            let path = c.path.clone();
            let old = match &c.text {
                Ok(t) => t.clone(),
                Err(e) => {
                    ui.toast(Toast::new("Couldn't read the config").description(e.clone()).danger());
                    return;
                }
            };
            let block = block(o);
            let missing_keys: Vec<String> = {
                let mut v: Vec<String> = o
                    .vault
                    .ssh_hosts
                    .iter()
                    .filter_map(|h| h.key_id.and_then(|id| o.vault.ssh_key(id)))
                    .filter(|k| !expand_home(&key_file(&o.ssh_dir, &k.name)).exists())
                    .map(|k| k.name.clone())
                    .collect();
                v.sort();
                v.dedup();
                v
            };
            let (new_text, error) = match config::apply_block(&old, &block) {
                Ok(t) => (t, None),
                Err(e) => (old.clone(), Some(e.to_string())),
            };
            let managed = old.lines().skip_while(|l| !l.trim_start().starts_with(config::BEGIN)).take_while(|l| !l.trim_start().starts_with(config::END)).count();
            let other_lines = old.lines().count().saturating_sub(managed + usize::from(managed > 0));
            o.hosts.write = Some(WriteForm {
                lines: diff::diff(&old, &new_text, 3),
                pending: o.hosts.pending.clone(),
                path,
                new_text,
                other_lines,
                missing_keys,
                backup: true,
                error,
            });
        }
        Act::ConfirmWrite => {
            let Some(o) = app.open_mut() else { return };
            let Some(f) = o.hosts.write.take() else { return };
            match config::write(&f.path, &f.new_text, f.backup) {
                Ok(()) => {
                    let n = f.pending.total();
                    refresh(o, now, true);
                    let mut desc = format!("{} written to {}", plural(n, "change"), shown(&o.ssh_dir, &f.path));
                    if f.backup {
                        desc.push_str(&format!("; the old file is at {}.wardlight.bak", shown(&o.ssh_dir, &f.path)));
                    }
                    ui.toast(Toast::new("Config written").description(desc).success());
                }
                Err(e) => {
                    o.hosts.write = Some(WriteForm { error: Some(e.to_string()), ..f });
                }
            }
        }
    }
}
