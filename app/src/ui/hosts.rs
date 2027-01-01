//! Servers: the editor, the dialogs and every action. What they look like is
//! in servers.rs.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Key, Rect, Sides, TextRole, Token, Ui, vec2};
use std::path::Path;

use uuid::Uuid;
use wardlight_ssh::config::{self, Identity, Pending};
use wardlight_ssh::diff::{self, Op};
use wardlight_ssh::launch;
use wardlight_vault::{AgentRule, SshHost, Tunnel};

use super::keys::{expand_home, key_file, tilde};
use super::{Fit, kit, servers};
use crate::state::{App, ConfigCache, HostDraft, HostImport, Open, Section, TunnelDraft, WriteForm};

pub(super) enum Act {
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
    ClearFilter,
    ShowMap(bool),
    Recheck,
    /// Switch a tunnel on or off.
    Tunnel(Uuid, bool),
    NewTunnel,
    SaveTunnel,
    RemoveTunnel(Uuid),
    NewCommand,
    SaveCommand,
    RemoveCommand(usize),
    RunCommand(usize),
    CopySudo,
    CopyText(String),
    /// Connect without touching the SSH config.
    ConnectOnce,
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

/// How `ssh` uses a host's linked vault key: through our agent, or from the
/// key's file when the agent isn't running and you exported it.
fn identity_for(o: &Open, h: &SshHost) -> Option<Identity> {
    let k = h.key_id.and_then(|id| o.vault.ssh_key(id))?;
    if let Some(socket) = &o.agent_socket
        && k.agent != AgentRule::Off
    {
        let public = crate::agent::public_file(&o.ssh_dir, &o.vault, k.id)?;
        return Some(Identity::Agent { socket: tilde(socket), public: tilde(&public) });
    }
    let shown = key_file(&o.ssh_dir, &k.name);
    expand_home(&shown).exists().then_some(Identity::File(shown))
}

fn block(o: &Open) -> String {
    config::render_block(&o.vault.ssh_hosts, |h| identity_for(o, h))
}

/// Has the person let Wardlight write its block to the SSH config?
fn is_set_up(o: &Open) -> bool {
    o.hosts.config.as_ref().and_then(|c| c.text.as_ref().ok()).is_some_and(|t| config::has_block(t))
}

/// Keeps Wardlight's block in the SSH config in step with the vault, once
/// it's there. Only lines between its markers change.
pub fn keep_config(o: &mut Open) {
    refresh(o, 0.0, true);
    if !is_set_up(o) {
        return;
    }
    let _ = crate::agent::write_public_files(&o.ssh_dir, &o.vault);
    if o.hosts.pending.total() == 0 {
        return;
    }
    let Some(ConfigCache { path, text: Ok(old), .. }) = &o.hosts.config else { return };
    // A broken block stays as it is; the write dialog explains it.
    if let Ok(new) = config::apply_block(old, &block(o)) {
        let _ = config::write(path, &new, false);
    }
    refresh(o, 0.0, true);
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
    servers::sort(&o.vault, &mut idx);
    idx
}

pub(super) fn target(h: &SshHost) -> String {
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
    launch::ssh_args(h, identity_for(o, h).as_ref(), in_config && current)
}

pub(super) fn command_line(o: &Open, h: &SshHost) -> String {
    launch::command_line(&command(o, h))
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
        o.hosts.map = false;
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

fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

fn editor(ui: &mut Ui, o: &mut Open, fit: Fit, acts: &mut Vec<Act>) {
    let narrow = fit == Fit::Narrow;
    let mut keys: Vec<(Option<Uuid>, String)> = vec![(None, "None, use a key file or ssh's own keys".into())];
    keys.extend(o.vault.ssh_keys.iter().map(|k| (Some(k.id), format!("{} ({})", k.name, wardlight_ssh::keys::type_label(&k.public_key)))));
    let aliases: Vec<String> = o.vault.ssh_hosts.iter().map(|h| h.alias.clone()).collect();
    let mut logins: Vec<(Option<Uuid>, String)> = vec![(None, "None".into())];
    logins.extend(o.vault.entries.iter().map(|e| (Some(e.id), if e.username.is_empty() { e.title.clone() } else { format!("{} ({})", e.title, e.username) })));
    logins[1..].sort_by_key(|(_, l)| l.to_lowercase());
    let Some(d) = o.hosts.draft.as_mut() else { return };
    kit::panel(ui, |ui| {
        ui.scroll("host-edit").show(|ui| {
            let side = if narrow { 16.0 } else { 40.0 };
            let pad = Sides { left: side, right: side, top: 18.0, bottom: 28.0 };
            kit::panel_column(ui, 760.0, pad, |ui| {
                ui.column().fill_width().gap(14).show(|ui| {
                    ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                        let fg = ui.color(Token::Foreground);
                        kit::text(ui, if d.is_new { "New server" } else { "Edit server" }, TextRole::Heading2, None, fg);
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
                        .label("Name")
                        .placeholder("prod-api")
                        .helper("What you'd type after ssh. No spaces.")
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
                            ui.text_input(&mut d.host.hostname).label("Address").placeholder("10.20.0.14").mono().fill_width().id("host-hostname");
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
                    let opts: Vec<(Option<Uuid>, &str)> = logins.iter().map(|(id, l)| (*id, l.as_str())).collect();
                    ui.select(&mut d.host.login_id, &opts).label("sudo password from the login").fill_width().show();
                    ui.text_area(&mut d.options).label("Other options").placeholder("ServerAliveInterval 30").rows(2, 8).fill_width();
                    ui.tag_input(&mut d.host.tags).label("Groups").placeholder("production").lowercase(true);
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
        .description("It's removed from the vault and from Wardlight's part of your SSH config.")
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
        .description("Your changes to this server haven't been saved.")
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
                                    kit::text(ui, h.alias.clone(), TextRole::BodyStrong, Some(14.0), fg);
                                    kit::code(ui, target(h), 12.0, muted);
                                });
                                if *exists {
                                    let core = kit::core(ui);
                                    {
                                        let _ = core;
                                        let c = kit::lit_text(ui);
                                        kit::small(ui, "Already here", 12.5, c)
                                    };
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

/// Lets any terminal use the servers: the first time, and for a look later.
fn write_dialog(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let ssh_dir = o.ssh_dir.clone();
    let scratch = config::home().map(|h| h.join(".ssh")).as_deref() != Some(ssh_dir.as_path());
    let first = !is_set_up(o);
    let agent = o.agent_socket.is_some();
    let connecting = o.hosts.then_connect.and_then(|id| o.vault.ssh_host(id)).map(|h| h.alias.clone());
    let Some(f) = o.hosts.write.as_mut() else { return };
    let mut open = true;
    let title = if first { "Use your servers from any terminal".to_owned() } else { format!("Update {}", shown(&ssh_dir, &f.path)) };
    let mut desc = format!("Wardlight adds these lines to {} and keeps them in step with the vault. Your other {} stay as they are.", shown(&ssh_dir, &f.path), plural(f.other_lines, "line"));
    if scratch {
        desc.push_str(" This is the demo's own copy, not your real one.");
    }
    ui.dialog("host-write", &mut open).title(title).description(desc).width(760.0).show(|ui| {
        ui.column().fill_width().gap(14).show(|ui| {
            ui.scroll("host-write-diff").height((f.lines.len() as f32 * 19.0 + 14.0).min(360.0)).show(|ui| diff_view(ui, &f.lines));
            if !f.missing_keys.is_empty() && !agent {
                kit::note(
                    ui,
                    "triangle-alert",
                    format!("The SSH agent is off, so ssh can't use {}. Turn it on in Settings.", f.missing_keys.join(", ")),
                    false,
                );
            }
            if let Some(e) = &f.error {
                kit::note(ui, "triangle-alert", e.clone(), true);
            }
            ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                ui.checkbox(format!("Keep a copy at {}.wardlight.bak", shown(&ssh_dir, &f.path)), &mut f.backup);
                ui.spacer();
                match &connecting {
                    Some(_) => {
                        if kit::key_chip(ui, "", "just this once", false) {
                            acts.push(Act::ConnectOnce);
                        }
                    }
                    None => {
                        if kit::key_chip(ui, "esc", "cancel", false) {
                            ui.close_layer();
                        }
                    }
                }
                let yes = connecting.as_ref().map_or_else(|| if first { "set up".to_owned() } else { "update".into() }, |a| format!("set up and connect to {a}"));
                if f.pending.total() > 0 && f.error.is_none() && kit::key_chip(ui, "↵", &yes, true) {
                    acts.push(Act::ConfirmWrite);
                }
            });
        });
    });
    if open && ui.key_pressed(Key::Enter) && f.pending.total() > 0 && f.error.is_none() {
        acts.push(Act::ConfirmWrite);
    }
    if !open {
        o.hosts.write = None;
        o.hosts.then_connect = None;
    }
}

fn tunnel_dialog(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let server = o.hosts.selected.and_then(|id| o.vault.ssh_host(id)).map(|h| h.alias.clone()).unwrap_or_default();
    let Some(d) = o.hosts.tunnel.as_mut() else { return };
    let mut open = true;
    ui.dialog("tunnel", &mut open)
        .title("New tunnel")
        .description(format!("A port on this computer that leads to one {server} can reach."))
        .width(460.0)
        .show(|ui| {
            ui.column().fill_width().gap(14).show(|ui| {
                let r = ui.text_input(&mut d.name).label("Name").placeholder("Postgres").error(d.error.clone()).fill_width().id("tunnel-name").show();
                if d.focus > 0 {
                    ui.request_focus(r.id);
                    d.focus -= 1;
                    ui.request_repaint_after(0.0);
                }
                ui.text_input(&mut d.remote).label("On the server").placeholder("5432").helper("A port, or address:port for another machine it can reach.").mono().fill_width().id("tunnel-remote");
                let same = d.remote.trim().rsplit(':').next().unwrap_or("").to_owned();
                ui.text_input(&mut d.local).label("On this computer").placeholder(if same.is_empty() { "5432".to_owned() } else { same }).helper("Leave empty for the same port.").mono().fill_width().id("tunnel-local");
                ui.row().fill_width().gap(8).show(|ui| {
                    ui.spacer();
                    if kit::key_chip(ui, "esc", "cancel", false) {
                        ui.close_layer();
                    }
                    if kit::key_chip(ui, "↵", "add tunnel", true) {
                        acts.push(Act::SaveTunnel);
                    }
                });
            });
        });
    if open && ui.key_pressed(Key::Enter) {
        acts.push(Act::SaveTunnel);
    }
    if !open {
        o.hosts.tunnel = None;
    }
}

fn command_dialog(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let Some((text, focus)) = o.hosts.command.as_mut() else { return };
    let mut open = true;
    ui.dialog("command", &mut open).title("New saved command").description("Runs on the server, in your terminal.").width(520.0).show(|ui| {
        ui.column().fill_width().gap(14).show(|ui| {
            let r = ui.text_input(text).label("Command").placeholder("docker compose ps").mono().fill_width().id("command-text").show();
            if *focus > 0 {
                ui.request_focus(r.id);
                *focus -= 1;
                ui.request_repaint_after(0.0);
            }
            ui.row().fill_width().gap(8).show(|ui| {
                ui.spacer();
                if kit::key_chip(ui, "esc", "cancel", false) {
                    ui.close_layer();
                }
                if kit::key_chip(ui, "↵", "add command", true) {
                    acts.push(Act::SaveCommand);
                }
            });
        });
    });
    if open && ui.key_pressed(Key::Enter) {
        acts.push(Act::SaveCommand);
    }
    if !open {
        o.hosts.command = None;
    }
}

/// `5432`, `10.0.0.7:5432` or `[::1]:5432` → host and port.
fn parse_remote(s: &str) -> Option<(String, u16)> {
    let s = s.trim();
    let (host, port) = match s.rsplit_once(':') {
        Some((h, p)) => (h.trim_matches(['[', ']']), p),
        None => ("localhost", s),
    };
    let port: u16 = port.parse().ok().filter(|p| *p > 0)?;
    (!host.is_empty() && !host.contains(char::is_whitespace)).then(|| (host.to_owned(), port))
}

pub fn view(ui: &mut Ui, app: &mut App, fit: Fit) {
    let hints = app.settings.key_hints;
    let translucent = app.applied_translucent;
    let mut acts = Vec::new();
    if let Some(id) = app.terminal_request.take() {
        acts.push(Act::Select(id));
        acts.push(Act::Terminal);
    }
    let now = ui.time();
    let terminal = app.settings.terminal.terminal().resolve();
    // What's happening with each server right now.
    let mut nows = servers::Nows::new();
    let mut open_tunnels: Vec<(Uuid, String, u16)> = Vec::new();
    if let Some(o) = app.open() {
        for h in &o.vault.ssh_hosts {
            let up: Vec<_> = h.tunnels.iter().filter(|t| app.tunnels.is_open(t.id)).collect();
            open_tunnels.extend(up.iter().map(|t| (t.id, t.name.clone(), t.local_port)));
            nows.insert(h.id, servers::Now { status: app.live.status(h), tunnels: up.len(), checking: app.live.is_checking(h.id) });
        }
    }
    {
        let Some(o) = app.open_mut() else { return };
        if o.hosts.shown_at == 0.0 {
            o.hosts.shown_at = now;
        }
        refresh(o, now, false);
        if let Some(rx) = &o.hosts.launching {
            match rx.try_recv() {
                Ok(Ok(())) | Err(std::sync::mpsc::TryRecvError::Disconnected) => o.hosts.launching = None,
                Ok(Err(e)) => {
                    o.hosts.launching = None;
                    ui.toast(Toast::new(format!("Couldn't open {}", terminal.name())).description(e).danger());
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.request_repaint_after(0.1),
            }
        }
        if std::mem::take(&mut o.hosts.auto_write) {
            acts.push(Act::Write);
        }
        let idx = visible(o);
        if o.hosts.selected.is_none_or(|s| o.vault.ssh_host(s).is_none()) && o.hosts.draft.as_ref().is_none_or(|d| !d.is_new) {
            o.hosts.selected = idx.first().map(|&i| o.vault.ssh_hosts[i].id);
        }
        let editing = o.hosts.draft.is_some();
        let map = o.hosts.map && !editing && fit != Fit::Narrow && !idx.is_empty();
        let show_list = fit != Fit::Narrow || !o.hosts.detail;
        let show_page = fit != Fit::Narrow || o.hosts.detail;
        if map {
            let set_up = is_set_up(o);
            servers::map(ui, o, fit, &open_tunnels, &nows, set_up, &idx, &mut acts);
        } else {
            let ids: Vec<Uuid> = open_tunnels.iter().map(|t| t.0).collect();
            ui.row().fill().show(|ui| {
                if show_list {
                    servers::list(ui, o, &nows, fit, translucent, &idx, &mut acts);
                }
                if show_page {
                    if editing {
                        editor(ui, o, fit, &mut acts);
                    } else {
                        servers::page(ui, o, &nows, &ids, terminal, fit, hints, &mut acts);
                    }
                }
            });
        }
        let dialog = o.hosts.import.is_some() || o.hosts.write.is_some() || o.hosts.tunnel.is_some() || o.hosts.command.is_some();
        import_dialog(ui, o, &mut acts);
        write_dialog(ui, o, &mut acts);
        tunnel_dialog(ui, o, &mut acts);
        command_dialog(ui, o, &mut acts);
        if !editing && !dialog {
            let order: Vec<Uuid> = idx.iter().map(|&i| o.vault.ssh_hosts[i].id).collect();
            let pos = o.hosts.selected.and_then(|s| order.iter().position(|id| *id == s));
            let step = [(Key::ArrowDown, 1isize), (Key::ArrowUp, -1)].into_iter().find(|(k, _)| ui.shortcut(*k)).map(|(_, d)| d);
            if let (Some(d), false) = (step, map) {
                let next = pos.map_or(0, |p| (p as isize + d).clamp(0, order.len() as isize - 1) as usize);
                if let Some(id) = order.get(next) {
                    o.hosts.scroll_to_selected = true;
                    acts.push(Act::Select(*id));
                }
            }
            if !map && ui.shortcut(Key::Enter) {
                acts.push(Act::Terminal);
            }
            for (key, act) in [('e', Act::Edit), ('c', Act::CopyCommand)] {
                if !map && ui.shortcut(Key::Char(key)) {
                    acts.push(act);
                }
            }
            for (key, act) in [('w', Act::Write), ('i', Act::Import), ('m', Act::ShowMap(!map))] {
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

/// Opens a terminal off the UI thread: macOS may stop to ask about it.
fn launch(app: &mut App, args: Vec<String>) {
    let terminal = app.settings.terminal.terminal();
    let Some(o) = app.open_mut() else { return };
    if let Err(e) = crate::agent::write_public_files(&o.ssh_dir, &o.vault) {
        eprintln!("wardlight: couldn't write the public keys: {e}");
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(launch::open_in_terminal(&args, terminal));
    });
    o.hosts.launching = Some(rx);
}

/// Connects without the servers screen (quick access). False when the SSH
/// config has to be set up first: that dialog is waiting in the window.
pub fn connect(app: &mut App, id: Uuid) -> bool {
    let Some(o) = app.open_mut() else { return true };
    refresh(o, 0.0, true);
    let Some(h) = o.vault.ssh_host(id).cloned() else { return true };
    if !is_set_up(o) && (h.key_id.is_some() || !h.jump_host.is_empty()) {
        o.section = Section::SshHosts;
        o.hosts.map = false;
        app.terminal_request = Some(id);
        return false;
    }
    let args = command(o, &h);
    launch(app, args);
    true
}

/// Changes the selected server and saves.
fn change(app: &mut App, f: impl FnOnce(&mut SshHost)) {
    let Some(o) = app.open_mut() else { return };
    let Some(id) = o.hosts.selected else { return };
    if let Some(h) = o.vault.ssh_hosts.iter_mut().find(|h| h.id == id) {
        f(h);
        h.updated_at = wardlight_vault::time::now_ms();
    }
    app.persist();
}

fn apply(ui: &mut Ui, app: &mut App, act: Act, now: f64) {
    let selected: Option<SshHost> = app.open().and_then(|o| o.hosts.selected.and_then(|s| o.vault.ssh_host(s).cloned()));
    match act {
        Act::Select(id) => {
            if let Some(o) = app.open_mut() {
                o.hosts.selected = Some(id);
                o.hosts.detail = true;
                o.hosts.map = false;
            }
        }
        Act::ShowMap(on) => {
            if let Some(o) = app.open_mut() {
                o.hosts.map = on;
                o.hosts.shown_at = now;
            }
            app.settings.server_map = on;
            app.save_settings();
        }
        Act::Recheck => {
            if let Some(h) = selected {
                app.live.recheck(&h);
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
            let Some(o) = app.open_mut() else { return };
            // A vault key or a jump host needs the SSH config: set it up
            // once, right where it's first useful.
            if !is_set_up(o) && (h.key_id.is_some() || !h.jump_host.is_empty()) {
                o.hosts.then_connect = Some(h.id);
                apply(ui, app, Act::Write, now);
                return;
            }
            let args = command(o, &h);
            launch(app, args);
        }
        Act::ConnectOnce => {
            let Some(o) = app.open_mut() else { return };
            o.hosts.write = None;
            o.hosts.then_connect = None;
            let Some(h) = selected else { return };
            let args = command(o, &h);
            launch(app, args);
        }
        Act::RunCommand(i) => {
            let Some(h) = selected else { return };
            let (Some(o), Some(c)) = (app.open(), h.commands.get(i)) else { return };
            let mut args = command(o, &h);
            // A terminal for the command, so that things like `top` work.
            args.insert(1, "-t".into());
            args.push(c.clone());
            launch(app, args);
        }
        Act::NewCommand => {
            if let Some(o) = app.open_mut() {
                o.hosts.command = Some((String::new(), 2));
            }
        }
        Act::SaveCommand => {
            let Some((text, _)) = app.open_mut().and_then(|o| o.hosts.command.take()) else { return };
            let text = text.trim().to_owned();
            if !text.is_empty() {
                change(app, |h| h.commands.push(text));
            }
        }
        Act::RemoveCommand(i) => change(app, |h| {
            if i < h.commands.len() {
                h.commands.remove(i);
            }
        }),
        Act::NewTunnel => {
            if let Some(o) = app.open_mut() {
                o.hosts.tunnel = Some(TunnelDraft { focus: 2, ..TunnelDraft::default() });
            }
        }
        Act::SaveTunnel => {
            let Some(o) = app.open_mut() else { return };
            let Some(d) = o.hosts.tunnel.as_mut() else { return };
            let name = d.name.trim().to_owned();
            let Some((remote_host, remote_port)) = parse_remote(&d.remote) else {
                d.error = Some("The server side must be a port, or address:port.".into());
                return;
            };
            let local = d.local.trim();
            let local_port = if local.is_empty() { Some(remote_port) } else { local.parse::<u16>().ok().filter(|p| *p > 0) };
            let Some(local_port) = local_port else {
                d.error = Some("The local port must be a number from 1 to 65535.".into());
                return;
            };
            let name = if name.is_empty() { format!("Port {remote_port}") } else { name };
            o.hosts.tunnel = None;
            change(app, |h| h.tunnels.push(Tunnel { id: Uuid::new_v4(), name, local_port, remote_host, remote_port }));
        }
        Act::RemoveTunnel(id) => {
            app.tunnels.close(id);
            change(app, |h| h.tunnels.retain(|t| t.id != id));
        }
        Act::Tunnel(id, on) => {
            if !on {
                app.tunnels.close(id);
                return;
            }
            let Some(o) = app.open() else { return };
            let Some((h, t)) = o.vault.ssh_hosts.iter().find_map(|h| h.tunnels.iter().find(|t| t.id == id).map(|t| (h, t))) else { return };
            let (args, t) = (command(o, h), t.clone());
            let _ = crate::agent::write_public_files(&o.ssh_dir, &o.vault);
            if let Err(e) = app.tunnels.open(id, args, &t) {
                ui.toast(Toast::new(format!("Couldn't open {}", t.name)).description(e).danger());
            }
        }
        Act::CopyText(t) => match app.copy_plain(&t) {
            Ok(()) => ui.toast(Toast::new("Copied").description(t)),
            Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
        },
        Act::CopySudo => {
            let Some(pw) = selected.and_then(|h| h.login_id).and_then(|id| app.open()?.vault.entry(id).map(|e| e.password.clone())) else { return };
            match app.copy(pw.expose(), "sudo password") {
                Ok(()) => {
                    if let Some(o) = app.open_mut() {
                        o.hosts.copied = Some(("sudo", now));
                    }
                }
                Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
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
            for (h, on, _) in f.found {
                if !on {
                    continue;
                }
                n += 1;
                match o.vault.ssh_hosts.iter_mut().find(|x| x.alias == h.alias) {
                    Some(slot) => *slot = h.replacing(slot),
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
                    let _ = crate::agent::write_public_files(&o.ssh_dir, &o.vault);
                    refresh(o, now, true);
                    let mut desc = format!("{} written to {}", plural(n, "change"), shown(&o.ssh_dir, &f.path));
                    if f.backup {
                        desc.push_str(&format!("; the old file is at {}.wardlight.bak", shown(&o.ssh_dir, &f.path)));
                    }
                    if o.hosts.then_connect.take().is_some() {
                        apply(ui, app, Act::Terminal, now);
                    } else {
                        ui.toast(Toast::new("Your terminals can use these servers now").description(desc).success());
                    }
                }
                Err(e) => {
                    o.hosts.write = Some(WriteForm { error: Some(e.to_string()), ..f });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_remote;

    #[test]
    fn remote_ends_of_tunnels() {
        let p = |s| parse_remote(s).map(|(h, p)| format!("{h} {p}"));
        assert_eq!(p(" 5432 ").as_deref(), Some("localhost 5432"));
        assert_eq!(p("10.0.0.7:80").as_deref(), Some("10.0.0.7 80"));
        assert_eq!(p("[::1]:80").as_deref(), Some("::1 80"));
        for bad in ["", "db", "db:", ":80", "0", "70000", "a b:80"] {
            assert_eq!(p(bad), None, "{bad}");
        }
    }
}
