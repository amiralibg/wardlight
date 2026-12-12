//! ⌘K (v2-palette): top-anchored command launcher for passwords, SSH hosts,
//! SSH keys and actions.
//!
//! ↑↓ move, ↵ open or run, ⌘C copy the password, ⌘T copy the code,
//! ⌘↵ open a host in the terminal, esc close.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::theme::Elevation;
use lumen_gpui::lumen_core::ui::{LayerPlace, Sense};
use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Color, Ease, Key, Rect, Sides, TextRole, Token, Ui, vec2};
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

enum ChipAct {
    Open,
    CopyPass,
    CopyCode,
    OpenTerminal,
}

struct Row {
    item: Item,
    group: &'static str,
    glyph: kit::Glyph<'static>,
    letter: String,
    title: String,
    sub: String,
    has_totp: bool,
}

/// (command id, label, shortcut key letter or empty)
const ACTIONS: &[(&str, &str, &str)] = &[
    ("new-entry", "New password", "N"),
    ("generate", "Generate a password", "G"),
    ("new-key", "Generate an SSH key", ""),
    ("import-key", "Import an SSH key", ""),
    ("new-host", "New SSH host", ""),
    ("write-config", "Write ~/.ssh/config", ""),
    ("export-backup", "Export a backup", ""),
    ("import-backup", "Import a backup or export", ""),
    ("go-passwords", "Go to Passwords", "1"),
    ("go-keys", "Go to SSH Keys", "2"),
    ("go-hosts", "Go to SSH Hosts", "3"),
    ("go-backups", "Go to Backups", "4"),
    ("go-settings", "Go to Settings", ","),
    ("check-updates", "Check for updates", ""),
    ("lock", "Lock vault", "L"),
];

fn rows(app: &App, q: &str) -> Vec<Row> {
    let Some(o) = app.open() else { return Vec::new() };
    let ql = q.trim().to_lowercase();
    let mut out = Vec::new();
    let mut idx = search::search(&o.vault.entries, q);
    if ql.is_empty() {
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
            has_totp: !e.totp.is_empty(),
        });
    }
    let hits = |s: &str| ql.is_empty() || s.to_lowercase().contains(&ql);
    for h in o.vault.ssh_hosts.iter().filter(|h| hits(&h.alias) || hits(&h.hostname) || h.tags.iter().any(|t| hits(t))).take(if ql.is_empty() { 2 } else { 4 }) {
        let target = if h.user.is_empty() { h.hostname.clone() } else { format!("{}@{}", h.user, h.hostname) };
        out.push(Row {
            item: Item::Host(h.id),
            group: "ssh hosts",
            glyph: kit::Glyph::Icon("server"),
            letter: String::new(),
            title: h.alias.clone(),
            sub: target,
            has_totp: false,
        });
    }
    for k in o.vault.ssh_keys.iter().filter(|k| hits(&k.name) || hits(&k.comment)).take(if ql.is_empty() { 2 } else { 4 }) {
        out.push(Row {
            item: Item::Key(k.id),
            group: "ssh keys",
            glyph: kit::Glyph::Icon("key-round"),
            letter: String::new(),
            title: k.name.clone(),
            sub: wardlight_ssh::keys::type_label(&k.public_key),
            has_totp: false,
        });
    }
    let pending = o.hosts.pending.total();
    for (id, label, key) in ACTIONS.iter().filter(|(_, l, _)| hits(l)) {
        let sub = if *id == "write-config" && pending > 0 {
            format!("{pending} pending")
        } else if key.is_empty() {
            String::new()
        } else {
            kit::cmd(key)
        };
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
        out.push(Row {
            item: Item::Action(id),
            group: "actions",
            glyph: kit::Glyph::Icon(icon),
            letter: String::new(),
            title: (*label).to_owned(),
            sub,
            has_totp: false,
        });
    }
    out
}

/// Draws `title`, highlighting the first case-insensitive match of `query` in accent color.
fn highlighted_title(ui: &mut Ui, title: &str, query: &str) {
    let fg = ui.color(Token::Foreground);
    let acc = ui.color(Token::Accent);
    let st = ui.text_style(TextRole::Body);
    let q = query.trim();
    if !q.is_empty()
        && let Some(pos) = title.to_lowercase().find(&q.to_lowercase())
    {
        let end = (pos + q.len()).min(title.len());
        if title.is_char_boundary(pos) && title.is_char_boundary(end) {
            ui.row().align(Align::Center).show(|ui| {
                if pos > 0 {
                    ui.text_leaf(title[..pos].to_owned(), st, fg, false, false, Style::default());
                }
                let mut bold = st;
                bold.weight = 600;
                ui.text_leaf(title[pos..end].to_owned(), bold, acc, false, false, Style::default());
                if end < title.len() {
                    ui.text_leaf(title[end..].to_owned(), st, fg, false, false, Style::default());
                }
            });
            return;
        }
    }
    ui.text_leaf(title.to_owned(), st, fg, false, true, Style::default());
}

fn row(ui: &mut Ui, r: &Row, query: &str, on: bool, n: usize) -> Option<ChipAct> {
    let id = ui.make_id(("pal-row", n, r.title.as_str()));
    let ix = ui.interact(id, Sense::CLICK, false);
    let acc = ui.color(Token::Accent);
    let fill = if on { acc.with_alpha(0.11) } else if ix.hovered { ui.color(Token::Hover) } else { Color::TRANSPARENT };
    let mut chip_act = None;
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, height: Size::Fixed(40.0), pad: Sides::xy(14.0, 0.0), gap: 10.0, align: Align::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, rect| {
            cx.painter.rect(rect, fill);
            if on {
                cx.painter.rect(Rect { min: rect.min, max: vec2(rect.min.x + 2.5, rect.max.y) }, acc);
            }
        })),
    );
    match r.glyph {
        kit::Glyph::Icon(i) => kit::ring_glyph(ui, "", Some(i), 26.0, if on { 1.0 } else { 0.0 }),
        kit::Glyph::Letter(_) => kit::ring_glyph(ui, &r.letter, None, 26.0, if on { 1.0 } else { 0.0 }),
    }
    highlighted_title(ui, &r.title, query);
    let muted = ui.color(Token::TextMuted);
    let mut ms = ui.text_style(TextRole::Mono);
    ms.size = 11.5;
    ms.line_height = 16.0;
    let is_action = matches!(r.item, Item::Action(_));
    if is_action {
        ui.spacer();
        if !r.sub.is_empty() {
            ui.text_leaf(r.sub.clone(), ms, muted, false, false, Style::default());
        }
    } else {
        ui.text_leaf(r.sub.clone(), ms, muted, false, true, Style { width: Size::FILL, ..Style::default() });
    }
    if on {
        ui.row().gap(6).align(Align::Center).show(|ui| match r.item {
            Item::Entry(_) => {
                if kit::key_chip(ui, "↵", "open", false) {
                    chip_act = Some(ChipAct::Open);
                }
                if kit::key_chip(ui, &kit::cmd("C"), "copy", false) {
                    chip_act = Some(ChipAct::CopyPass);
                }
                if r.has_totp && kit::key_chip(ui, &kit::cmd("T"), "code", false) {
                    chip_act = Some(ChipAct::CopyCode);
                }
            }
            Item::Host(_) => {
                if kit::key_chip(ui, "↵", "open", false) {
                    chip_act = Some(ChipAct::Open);
                }
                if kit::key_chip(ui, &kit::cmd("↵"), "terminal", false) {
                    chip_act = Some(ChipAct::OpenTerminal);
                }
            }
            Item::Key(_) => {
                if kit::key_chip(ui, "↵", "open", false) {
                    chip_act = Some(ChipAct::Open);
                }
            }
            Item::Action(_) => {
                if kit::key_chip(ui, "↵", "run", false) {
                    chip_act = Some(ChipAct::Open);
                }
            }
        });
    }
    ui.end();
    chip_act.or_else(|| ix.clicked.then_some(ChipAct::Open))
}

pub fn view(ui: &mut Ui, app: &mut App, run_command: fn(&mut App, &str, f64)) {
    let id = ui.make_id("wardlight-palette");
    let scrim_id = id.with("scrim");
    let mo = ui.motion();
    if app.palette && (ui.key_pressed(Key::Escape) || ui.clicked_id(scrim_id)) {
        app.palette = false;
    }
    let open = app.palette;
    let t = ui.fade(id, 0, open, mo.layer_in * 1.4, mo.fade_out * 1.2, Ease::Out);
    if !open {
        app.palette_query.clear();
        app.palette_sel = 0;
        app.palette_focus = 2;
        if t <= 0.0 {
            return;
        }
        return;
    }
    let rows = rows(app, &app.palette_query.clone());
    let n = rows.len();
    if app.palette_sel >= n {
        app.palette_sel = n.saturating_sub(1);
    }
    let mut chosen: Option<(usize, ChipAct)> = None;
    let mut q = std::mem::take(&mut app.palette_query);
    let sel = app.palette_sel;
    let mut focus = app.palette_focus;

    let scrim = ui.color(Token::Scrim);
    let fill = ui.color(Token::SurfaceRaised);
    let border = ui.color(Token::Border);
    let line = ui.color(Token::BorderSubtle);
    let shadows = Elevation::Level3.shadows(ui.theme.darkness(), ui.color(Token::ShadowInk));
    let top_pad = (ui.screen_size().y * 0.13).clamp(48.0, 120.0);
    let radius = 14.0;

    // Count group headings to size the scroll region tightly to actual content.
    let mut groups = 0usize;
    let mut prev = "";
    for r in &rows {
        if r.group != prev {
            prev = r.group;
            groups += 1;
        }
    }
    let content_h = if n == 0 { 52.0 } else { n as f32 * 40.0 + groups as f32 * 30.0 + 10.0 };
    let list_h = content_h.min(390.0);

    ui.layer(LayerPlace::Screen, vec2(0.0, 0.0), t, Some(scrim_id), |ui| {
        if let Some(root) = ui.layer_root_building() {
            let st = ui.node_style(root);
            st.align = Align::Center;
            st.pad = Sides { left: 16.0, right: 16.0, top: top_pad, bottom: 24.0 };
            ui.set_paint(root, Box::new(move |cx, r| cx.painter.rect(r, scrim)));
        }
        ui.begin(
            Style { width: Size::FILL, max: vec2(640.0, f32::INFINITY), ..Style::default() },
            Some(id.with("panel")),
            Sense::HOVER,
            CursorIcon::Default,
            true,
            Some(Box::new(move |cx, r| {
                cx.painter.shadows(r, Corners::all(radius), &shadows);
                cx.painter.rrect(r, Corners::all(radius), fill, 1.0, border);
            })),
        );
        // Frameless top search bar with `>` prompt and live result count.
        ui.begin(
            Style { dir: Dir::Row, width: Size::FILL, height: Size::Fixed(48.0), pad: Sides::xy(16.0, 0.0), gap: 10.0, align: Align::Center, ..Style::default() },
            None,
            Sense::NONE,
            CursorIcon::Default,
            false,
            Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: vec2(r.min.x, r.max.y - 1.0), max: r.max }, line))),
        );
        let acc = ui.color(Token::Accent);
        let muted = ui.color(Token::TextMuted);
        kit::mono(ui, "›", 18.0, acc);
        let r = ui.text_input(&mut q).placeholder("Go to anything, run any action").fill_width().id("palette-q").show();
        if focus > 0 {
            ui.request_focus(r.id);
            focus -= 1;
            ui.request_repaint_after(0.0);
        }
        let count = if n == 1 { "1 result".to_owned() } else { format!("{n} results") };
        kit::mono(ui, count, 11.0, muted);
        ui.end();

        // Scrollable result groups.
        ui.scroll("palette-rows").height(list_h).show(|ui| {
            ui.column().fill_width().pad(Sides { left: 0.0, right: 0.0, top: 4.0, bottom: 6.0 }).show(|ui| {
                let mut last = "";
                for (i, r) in rows.iter().enumerate() {
                    if r.group != last {
                        last = r.group;
                        let c = ui.color(Token::TextMuted);
                        ui.row().pad(Sides { left: 16.0, right: 16.0, top: 10.0, bottom: 4.0 }).show(|ui| kit::mono(ui, r.group.to_uppercase(), 10.0, c));
                    }
                    if let Some(act) = row(ui, r, &q, i == sel, i) {
                        chosen = Some((i, act));
                    }
                }
                if rows.is_empty() {
                    let muted = ui.color(Token::TextMuted);
                    ui.row().pad(Sides::xy(16.0, 14.0)).show(|ui| kit::mono(ui, "nothing matches", 12.0, muted));
                }
            });
        });

        // Full-bleed footer bar.
        ui.begin(
            Style { dir: Dir::Row, width: Size::FILL, height: Size::Fixed(32.0), pad: Sides::xy(16.0, 0.0), gap: 12.0, align: Align::Center, ..Style::default() },
            None,
            Sense::NONE,
            CursorIcon::Default,
            false,
            Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line))),
        );
        let muted = ui.color(Token::TextMuted);
        let copy_hint = format!("{} copy", kit::cmd("C"));
        let code_hint = format!("{} code", kit::cmd("T"));
        for t in ["↑↓ move", "↵ open", copy_hint.as_str(), code_hint.as_str(), "esc close"] {
            kit::mono(ui, t, 10.5, muted);
        }
        ui.spacer();
        kit::mono(ui, "title, user, url, tag, host", 10.5, muted);
        ui.end();

        ui.end();
    });

    app.palette_query = q;
    app.palette_focus = focus;
    if app.palette_query.trim() != app.palette_last {
        app.palette_last = app.palette_query.trim().to_owned();
        app.palette_sel = 0;
    }
    if ui.key_pressed(Key::ArrowDown) && n > 0 {
        app.palette_sel = (app.palette_sel + 1) % n;
        let sid = ui.scroll_id("palette-rows");
        ui.scroll_to(sid, (app.palette_sel as f32 * 40.0 - 140.0).max(0.0));
    }
    if ui.key_pressed(Key::ArrowUp) && n > 0 {
        app.palette_sel = (app.palette_sel + n - 1) % n;
        let sid = ui.scroll_id("palette-rows");
        ui.scroll_to(sid, (app.palette_sel as f32 * 40.0 - 140.0).max(0.0));
    }
    let cmd_enter = ui.modifiers().command() && ui.key_down(Key::Enter);
    if ui.key_pressed(Key::Enter) && !cmd_enter {
        chosen = Some((app.palette_sel, ChipAct::Open));
    }
    let current = rows.get(app.palette_sel).map(|r| r.item.clone());
    let now = ui.time();
    if let Some(Item::Entry(id)) = &current {
        let e = app.open().and_then(|o| o.vault.entry(*id).cloned());
        if ui.shortcut_pressed('c')
            && let Some(e) = &e
        {
            copy(ui, app, e.password.expose(), "password");
            return;
        }
        if ui.shortcut_pressed('t')
            && let Some(code) = e.as_ref().and_then(|e| Totp::parse(e.totp.expose()).ok()).map(|t| t.now().0)
        {
            copy(ui, app, &code, "code");
            return;
        }
    }
    if cmd_enter && let Some(Item::Host(id)) = &current {
        open_terminal(app, *id);
        return;
    }
    let Some((i, act)) = chosen else { return };
    let Some(r) = rows.get(i) else { return };
    match (act, &r.item) {
        (ChipAct::CopyPass, Item::Entry(id)) => {
            if let Some(e) = app.open().and_then(|o| o.vault.entry(*id).cloned()) {
                copy(ui, app, e.password.expose(), "password");
            }
        }
        (ChipAct::CopyCode, Item::Entry(id)) => {
            if let Some(code) = app.open().and_then(|o| o.vault.entry(*id)).and_then(|e| Totp::parse(e.totp.expose()).ok()).map(|t| t.now().0) {
                copy(ui, app, &code, "code");
            }
        }
        (ChipAct::OpenTerminal, Item::Host(id)) => open_terminal(app, *id),
        (_, item) => {
            app.palette = false;
            match item {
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
    }
}

fn open_terminal(app: &mut App, id: Uuid) {
    if let Some(o) = app.open_mut() {
        o.section = Section::SshHosts;
        o.hosts.selected = Some(id);
    }
    app.palette = false;
    app.terminal_request = Some(id);
}

fn copy(ui: &mut Ui, app: &mut App, value: &str, what: &str) {
    if value.is_empty() {
        return;
    }
    match app.copy(value, what) {
        Ok(()) => {
            app.palette = false;
            let title = format!("{} copied", what[..1].to_uppercase() + &what[1..]);
            let toast = if app.settings.clipboard_clear_s > 0 {
                Toast::new(title).description(format!("Clears from the clipboard in {} s.", app.settings.clipboard_clear_s))
            } else {
                Toast::new(title)
            };
            ui.toast(toast);
        }
        Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
    }
}
