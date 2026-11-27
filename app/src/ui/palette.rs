//! ⌘K (v2-palette): one box for passwords, SSH hosts, SSH keys and actions.
//!
//! ↑↓ move, ↵ open or run, ⌘C copy the password, ⌘T copy the code,
//! ⌘↵ open a host in the terminal, esc close.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Color, Key, Sides, TextRole, Token, Ui};
use uuid::Uuid;
use wardlight_vault::search;
use wardlight_vault::totp::Totp;

use super::kit;
use crate::state::{App, Section};

#[derive(Clone)]
enum Item {
    Entry(Uuid),
    Host(Uuid),
    Key(Uuid),
    Action(&'static str),
}

struct Row {
    item: Item,
    group: &'static str,
    glyph: kit::Glyph<'static>,
    letter: String,
    title: String,
    sub: String,
}

/// (command id, label, shortcut hint)
const ACTIONS: &[(&str, &str, &str)] = &[
    ("new-entry", "New password", "⌘N"),
    ("generate", "Generate a password", "⌘G"),
    ("new-key", "Generate an SSH key", ""),
    ("import-key", "Import an SSH key", ""),
    ("new-host", "New SSH host", ""),
    ("write-config", "Write ~/.ssh/config", ""),
    ("export-backup", "Export a backup", ""),
    ("import-backup", "Import a backup or export", ""),
    ("go-passwords", "Go to Passwords", "⌘1"),
    ("go-keys", "Go to SSH Keys", "⌘2"),
    ("go-hosts", "Go to SSH Hosts", "⌘3"),
    ("go-backups", "Go to Backups", "⌘4"),
    ("go-settings", "Go to Settings", "⌘,"),
    ("check-updates", "Check for updates", ""),
    ("lock", "Lock vault", "⌘L"),
];

fn rows(app: &App, q: &str) -> Vec<Row> {
    let Some(o) = app.open() else { return Vec::new() };
    let ql = q.trim().to_lowercase();
    let mut out = Vec::new();
    let mut idx = search::search(&o.vault.entries, q);
    if ql.is_empty() {
        // Favorites first, then the most recently changed.
        idx.sort_by_key(|&i| (!o.vault.entries[i].favorite, -o.vault.entries[i].updated_at));
    }
    for &i in idx.iter().take(if ql.is_empty() { 4 } else { 6 }) {
        let e = &o.vault.entries[i];
        let letter = e.title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "·".into());
        out.push(Row {
            item: Item::Entry(e.id),
            group: "passwords",
            glyph: kit::Glyph::Letter(""),
            letter,
            title: e.title.clone(),
            sub: if e.username.is_empty() { e.domain().to_owned() } else { e.username.clone() },
        });
    }
    let hits = |s: &str| ql.is_empty() || s.to_lowercase().contains(&ql);
    for h in o.vault.ssh_hosts.iter().filter(|h| hits(&h.alias) || hits(&h.hostname) || h.tags.iter().any(|t| hits(t))).take(if ql.is_empty() { 2 } else { 4 }) {
        let target = if h.user.is_empty() { h.hostname.clone() } else { format!("{}@{}", h.user, h.hostname) };
        out.push(Row { item: Item::Host(h.id), group: "ssh hosts", glyph: kit::Glyph::Icon("server"), letter: String::new(), title: h.alias.clone(), sub: target });
    }
    for k in o.vault.ssh_keys.iter().filter(|k| hits(&k.name) || hits(&k.comment)).take(if ql.is_empty() { 2 } else { 4 }) {
        out.push(Row {
            item: Item::Key(k.id),
            group: "ssh keys",
            glyph: kit::Glyph::Icon("key-round"),
            letter: String::new(),
            title: k.name.clone(),
            sub: wardlight_ssh::keys::type_label(&k.public_key),
        });
    }
    let pending = o.hosts.pending.total();
    for (id, label, hint) in ACTIONS.iter().filter(|(_, l, _)| hits(l)) {
        let sub = if *id == "write-config" && pending > 0 { format!("{pending} pending") } else { (*hint).to_owned() };
        let icon = match *id {
            "generate" => "wand-sparkles",
            "write-config" => "terminal",
            "lock" => "lock",
            "check-updates" => "download",
            id if id.starts_with("go-") => "arrow-right",
            id if id.contains("backup") => "archive",
            id if id.contains("key") => "key-round",
            id if id.contains("host") => "server",
            _ => "plus",
        };
        out.push(Row { item: Item::Action(id), group: "actions", glyph: kit::Glyph::Icon(icon), letter: String::new(), title: (*label).to_owned(), sub });
    }
    out
}

fn row(ui: &mut Ui, r: &Row, on: bool, n: usize) -> bool {
    let id = ui.make_id(("pal-row", n, r.title.as_str()));
    let ix = ui.interact(id, Sense::CLICK, false);
    let fill = if on { ui.color(Token::Accent).with_alpha(0.12) } else if ix.hovered { ui.color(Token::Hover) } else { Color::TRANSPARENT };
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, pad: Sides::xy(10.0, 6.0), gap: 10.0, align: Align::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, rect| cx.painter.rrect(rect, Corners::all(8.0), fill, 0.0, Color::TRANSPARENT))),
    );
    match r.glyph {
        kit::Glyph::Icon(i) => kit::ring_glyph(ui, "", Some(i), 26.0, if on { 1.0 } else { 0.0 }),
        kit::Glyph::Letter(_) => kit::ring_glyph(ui, &r.letter, None, 26.0, if on { 1.0 } else { 0.0 }),
    }
    let fg = ui.color(Token::Foreground);
    let st = ui.text_style(TextRole::Body);
    ui.text_leaf(r.title.clone(), st, fg, false, true, Style::default());
    let muted = ui.color(Token::TextMuted);
    let mut ms = ui.text_style(TextRole::Mono);
    ms.size = 11.5;
    ms.line_height = 16.0;
    let is_action = matches!(r.item, Item::Action(_));
    let sub_w = if is_action { Size::Hug } else { Size::FILL };
    if is_action {
        ui.spacer();
    }
    ui.text_leaf(r.sub.clone(), ms, muted, false, true, Style { width: sub_w, ..Style::default() });
    if on {
        ui.row().gap(6).align(Align::Center).show(|ui| match r.item {
            Item::Entry(_) => {
                kit::key_chip(ui, "↵", "open", false);
                kit::key_chip(ui, &kit::cmd("C"), "copy", false);
                kit::key_chip(ui, &kit::cmd("T"), "code", false);
            }
            Item::Host(_) => {
                kit::key_chip(ui, "↵", "open", false);
                kit::key_chip(ui, &kit::cmd("↵"), "terminal", false);
            }
            Item::Key(_) => {
                kit::key_chip(ui, "↵", "open", false);
            }
            Item::Action(_) => {
                kit::key_chip(ui, "↵", "run", false);
            }
        });
    }
    ui.end();
    ix.clicked
}

pub fn view(ui: &mut Ui, app: &mut App, run_command: fn(&mut App, &str, f64)) {
    if !app.palette {
        app.palette_query.clear();
        app.palette_sel = 0;
        app.palette_focus = 2;
        return;
    }
    let rows = rows(app, &app.palette_query.clone());
    let n = rows.len();
    if app.palette_sel >= n {
        app.palette_sel = n.saturating_sub(1);
    }
    let mut open = true;
    let mut chosen: Option<usize> = None;
    let mut q = std::mem::take(&mut app.palette_query);
    let sel = app.palette_sel;
    let mut focus = app.palette_focus;
    ui.dialog("palette", &mut open).width(640.0).show(|ui| {
        ui.column().fill_width().gap(6).show(|ui| {
            let r = ui.text_input(&mut q).placeholder("Go to anything, run any action").icon("search").fill_width().id("palette-q").show();
            if focus > 0 {
                ui.request_focus(r.id);
                focus -= 1;
                ui.request_repaint_after(0.0);
            }
            ui.scroll("palette-rows").height((n as f32 * 40.0 + 90.0).min(420.0)).show(|ui| {
                ui.column().fill_width().gap(1).show(|ui| {
                    let mut last = "";
                    for (i, r) in rows.iter().enumerate() {
                        if r.group != last {
                            last = r.group;
                            kit::group_label(ui, r.group);
                        }
                        if row(ui, r, i == sel, i) {
                            chosen = Some(i);
                        }
                    }
                    if rows.is_empty() {
                        let muted = ui.color(Token::TextMuted);
                        ui.row().pad(Sides::xy(10.0, 12.0)).show(|ui| kit::mono(ui, "nothing matches", 12.0, muted));
                    }
                });
            });
            let muted = ui.color(Token::TextMuted);
            ui.row().fill_width().gap(14).pad(Sides { left: 4.0, right: 4.0, top: 4.0, bottom: 0.0 }).show(|ui| {
                for t in ["↑↓ move", "↵ run", "⌘C copy password", "⌘T code", "esc close"] {
                    kit::mono(ui, t, 11.0, muted);
                }
            });
        });
    });
    app.palette_query = q;
    app.palette_focus = focus;
    if app.palette_query.trim() != app.palette_last {
        app.palette_last = app.palette_query.trim().to_owned();
        app.palette_sel = 0;
    }
    if ui.key_pressed(Key::ArrowDown) && n > 0 {
        app.palette_sel = (app.palette_sel + 1) % n;
    }
    if ui.key_pressed(Key::ArrowUp) && n > 0 {
        app.palette_sel = (app.palette_sel + n - 1) % n;
    }
    let cmd_enter = ui.modifiers().command() && ui.key_down(Key::Enter);
    if ui.key_pressed(Key::Enter) && !cmd_enter {
        chosen = Some(app.palette_sel);
    }
    let current = rows.get(app.palette_sel).map(|r| r.item.clone());
    if !open {
        app.palette = false;
        return;
    }
    let now = ui.time();
    if let Some(Item::Entry(id)) = &current {
        let e = app.open().and_then(|o| o.vault.entry(*id).cloned());
        if ui.shortcut_pressed('c')
            && let Some(e) = &e
        {
            copy(ui, app, e.password.expose(), "password");
        }
        if ui.shortcut_pressed('t')
            && let Some(code) = e.as_ref().and_then(|e| Totp::parse(e.totp.expose()).ok()).map(|t| t.now().0)
        {
            copy(ui, app, &code, "code");
        }
    }
    if cmd_enter && let Some(Item::Host(id)) = &current {
        if let Some(o) = app.open_mut() {
            o.section = Section::SshHosts;
            o.hosts.selected = Some(*id);
        }
        app.palette = false;
        app.terminal_request = Some(*id);
        return;
    }
    let Some(i) = chosen else { return };
    let Some(r) = rows.get(i) else { return };
    app.palette = false;
    match &r.item {
        Item::Entry(id) => {
            if let Some(o) = app.open_mut() {
                o.section = Section::Passwords;
                o.pw.folder = None;
                o.pw.tag = None;
                o.pw.query.clear();
                o.pw.selected = Some(*id);
                o.pw.detail = true;
            }
        }
        Item::Host(id) => {
            if let Some(o) = app.open_mut() {
                o.section = Section::SshHosts;
                o.hosts.selected = Some(*id);
                o.hosts.detail = true;
            }
        }
        Item::Key(id) => {
            if let Some(o) = app.open_mut() {
                o.section = Section::SshKeys;
                o.keys.selected = Some(*id);
                o.keys.detail = true;
            }
        }
        Item::Action(cmd) => run_command(app, cmd, now),
    }
}

fn copy(ui: &mut Ui, app: &mut App, value: &str, what: &str) {
    if value.is_empty() {
        return;
    }
    match app.copy(value, what) {
        Ok(()) => {
            app.palette = false;
            ui.toast(Toast::new(format!("{} copied", what[..1].to_uppercase() + &what[1..])).description("Cleared from the clipboard in a moment."));
        }
        Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
    }
}
