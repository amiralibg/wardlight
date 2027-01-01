//! Finding anything by typing: ⌘K inside the app, and the quick access window
//! that a global shortcut opens over whatever you're doing. Both list logins,
//! servers and keys; what Return does differs, and the foot of the panel says
//! what.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::theme::Elevation;
use lumen_gpui::lumen_core::ui::{LayerPlace, Sense};
use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Color, Ease, Justify, Key, Mode, Rect, Sides, TextRole, Token, Ui, vec2};
use uuid::Uuid;
use wardlight_vault::search;
use wardlight_vault::totp::Totp;

use super::brands::{self, Mark};
use super::kit::{self, Dot};
use super::scene;
use crate::browser::Front;
use crate::live::{Reach, duration};
use crate::state::{App, Section};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Entry(Uuid),
    Host(Uuid),
    Key(Uuid),
    Action(&'static str),
}

/// What was asked of the selected row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Return, or a click.
    Main,
    Connect,
    CopyPassword,
    CopyCode,
    CopyUser,
}

pub enum Lead {
    Tile(Option<Mark>),
    Dot(Dot),
    Icon(&'static str),
}

pub struct Row {
    pub item: Item,
    pub group: &'static str,
    pub lead: Lead,
    pub title: String,
    pub sub: String,
    /// `sub` is something you'd type.
    pub typed: bool,
    pub note: String,
    pub lit: bool,
    pub code: Option<Totp>,
    pub has_user: bool,
    /// The login for the site in front, drawn large.
    pub card: bool,
    /// What Return types into that site, if anything.
    pub fill: Option<&'static str>,
}

impl Row {
    fn height(&self) -> f32 {
        if self.card { CARD } else { ROW }
    }
}

/// (command id, label, shortcut key letter or empty)
const ACTIONS: &[(&str, &str, &str)] = &[
    ("new-entry", "New login", ""),
    ("new-host", "New server", ""),
    ("generate", "Generate a password", "G"),
    ("new-key", "Generate an SSH key", ""),
    ("import-key", "Import an SSH key", ""),
    ("write-config", "Use servers from any terminal", ""),
    ("export-backup", "Export a backup", ""),
    ("import-backup", "Import a backup or export", ""),
    ("go-passwords", "Go to Logins", "1"),
    ("go-hosts", "Go to Servers", "2"),
    ("go-keys", "Go to SSH keys", "3"),
    ("go-backups", "Go to Backups", "4"),
    ("go-settings", "Go to Settings", ","),
    ("go-integrations", "Extensions & apps setup", ""),
    ("check-updates", "Check for updates", ""),
    ("lock", "Lock", "L"),
];

pub const ROW: f32 = 44.0;
const CARD: f32 = 86.0;
const HEADING: f32 = 30.0;

/// `front` is the site in front, when quick access opens over a browser.
pub fn rows(app: &App, q: &str, quick: bool, front: Option<&Front>) -> Vec<Row> {
    let Some(o) = app.open() else { return Vec::new() };
    let ql = q.trim().to_lowercase();
    let hits = |s: &str| ql.is_empty() || s.to_lowercase().contains(&ql);
    let mut servers: Vec<(bool, Row)> = o
        .vault
        .ssh_hosts
        .iter()
        .filter(|h| hits(&h.alias) || hits(&h.hostname) || h.tags.iter().any(|t| hits(t)))
        .map(|h| {
            let st = app.live.status(h);
            let (dot, note) = match (st.session, st.reach) {
                (Some(s), _) => (Dot::Lit, duration(s)),
                (None, Some(Reach::Up(ms))) => (Dot::Up, format!("{ms} ms")),
                (None, Some(Reach::Down)) => (Dot::Down, "No reply".into()),
                (None, None) => (Dot::Unknown, String::new()),
            };
            let target = if h.user.is_empty() { h.hostname.clone() } else { format!("{}@{}", h.user, h.hostname) };
            let row = Row { item: Item::Host(h.id), group: "Servers", lead: Lead::Dot(dot), title: h.alias.clone(), sub: target, typed: true, note, lit: st.is_live(), code: None, has_user: false, card: false, fill: None };
            (!h.alias.to_lowercase().starts_with(&ql), row)
        })
        .collect();
    servers.sort_by(|a, b| (!a.1.lit, a.0, &a.1.title).cmp(&(!b.1.lit, b.0, &b.1.title)));
    let servers: Vec<Row> = servers.into_iter().map(|(_, r)| r).take(if !ql.is_empty() { 5 } else if front.is_some_and(|f| !f.logins.is_empty()) { 3 } else { 4 }).collect();
    let mut idx = search::search(&o.vault.entries, q);
    if ql.is_empty() {
        idx.sort_by_key(|&i| (!o.vault.entries[i].favorite, -o.vault.entries[i].updated_at));
    }
    let login = |e: &wardlight_vault::Entry, group: &'static str| {
            Row {
                item: Item::Entry(e.id),
                group,
                lead: Lead::Tile(brands::of(e)),
                title: e.title.clone(),
                sub: if e.username.is_empty() { e.domain().to_owned() } else { e.username.clone() },
                typed: false,
                note: String::new(),
                lit: false,
                code: Totp::parse(e.totp.expose()).ok().filter(|_| !e.totp.is_empty()),
                has_user: !e.username.is_empty(),
                card: false,
                fill: front.and_then(|f| f.fills(e)),
            }
    };
    let here: Vec<Uuid> = front.filter(|_| ql.is_empty()).map(|f| f.logins.clone()).unwrap_or_default();
    let group = if quick && ql.is_empty() { "Recent logins" } else { "Logins" };
    let logins: Vec<Row> = idx
        .iter()
        .map(|&i| &o.vault.entries[i])
        .filter(|e| !here.contains(&e.id))
        .take(if !ql.is_empty() { 7 } else if here.is_empty() { 5 } else { 3 })
        .map(|e| login(e, group))
        .collect();
    // Whichever starts with what was typed goes first.
    let server_first = ql.is_empty() == quick && (ql.is_empty() || servers.first().is_some_and(|r| r.title.to_lowercase().starts_with(&ql)));
    let server_first = server_first || (!ql.is_empty() && servers.first().is_some_and(|r| r.title.to_lowercase().starts_with(&ql)) && !logins.first().is_some_and(|r| r.title.to_lowercase().starts_with(&ql)));
    let mut out: Vec<Row> = here.iter().take(6).filter_map(|id| o.vault.entry(*id)).map(|e| login(e, "More for this site")).collect();
    if let Some(r) = out.first_mut() {
        (r.card, r.group) = (true, "");
    }
    if server_first {
        out.extend(servers);
        out.extend(logins);
    } else {
        out.extend(logins);
        out.extend(servers);
    }
    if !ql.is_empty() || !quick {
        out.extend(o.vault.ssh_keys.iter().filter(|k| hits(&k.name) || hits(&k.comment)).take(if ql.is_empty() { 2 } else { 4 }).map(|k| Row {
            item: Item::Key(k.id),
            group: "SSH keys",
            lead: Lead::Icon("key-round"),
            title: k.name.clone(),
            sub: wardlight_ssh::keys::type_label(&k.public_key),
            typed: false,
            note: String::new(),
            lit: false,
            code: None,
            has_user: false,
            card: false,
            fill: None,
        }));
    }
    if quick {
        return out;
    }
    for (id, label, key) in ACTIONS.iter().filter(|(_, l, _)| hits(l)) {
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
            group: "Actions",
            lead: Lead::Icon(icon),
            title: (*label).to_owned(),
            sub: String::new(),
            typed: false,
            note: if key.is_empty() { String::new() } else { kit::cmd(key) },
            lit: false,
            code: None,
            has_user: false,
            card: false,
            fill: None,
        });
    }
    out
}

fn row(ui: &mut Ui, r: &Row, on: bool, n: usize) -> bool {
    let id = ui.make_id(("pal-row", n, r.title.as_str()));
    let ix = ui.interact(id, Sense::CLICK, false);
    let ink = ui.color(Token::TextSecondary);
    let fill = if on { ink.with_alpha(0.16) } else if ix.hovered { ink.with_alpha(0.07) } else { Color::TRANSPARENT };
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, height: Size::Fixed(ROW), pad: Sides::xy(12.0, 0.0), gap: 12.0, align: Align::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, rect| cx.painter.rrect(rect, Corners::all(10.0), fill, 0.0, Color::TRANSPARENT))),
    );
    ui.row().width(28.0).justify(Justify::Center).align(Align::Center).show(|ui| match &r.lead {
        Lead::Tile(m) => brands::tile_of(ui, *m, &r.title, 28.0),
        Lead::Dot(d) => kit::dot(ui, *d),
        Lead::Icon(i) => {
            ui.icon_leaf(i, 17.0, ink);
        }
    });
    let (fg, muted) = (ui.color(Token::Foreground), ui.color(Token::TextMuted));
    kit::text(ui, r.title.clone(), TextRole::BodyStrong, Some(14.0), fg);
    let mut st = ui.text_style(if r.typed { TextRole::Mono } else { TextRole::Body });
    (st.size, st.line_height) = (12.5, 17.0);
    ui.text_leaf(r.sub.clone(), st, ink, false, true, Style { width: Size::FILL, ..Style::default() });
    if let Some(t) = &r.code {
        let (code, left) = t.now();
        let shown = if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code };
        kit::code(ui, shown, 14.5, if on { fg } else { ink });
        let core = kit::core(ui);
        kit::tick_ring(ui, 22.0, left as f32 / t.period as f32 * 30.0, core, None, 0.0);
    }
    if !r.note.is_empty() {
        let c = if r.lit { kit::lit_text(ui) } else { muted };
        kit::text(ui, r.note.clone(), if r.lit { TextRole::BodyStrong } else { TextRole::Body }, Some(13.0), c);
    }
    ui.end();
    ix.clicked
}

/// The login for the site in front: what Return does, in the light.
fn card(ui: &mut Ui, r: &Row, on: bool) -> bool {
    let id = ui.make_id("pal-card");
    let ix = ui.interact(id, Sense::CLICK, false);
    let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
    let dark = ui.mode() == Mode::Dark;
    let base = ui.color(Token::SurfaceRaised).over(sec.with_alpha(if on { 0.13 } else if ix.hovered { 0.07 } else { 0.03 }));
    let warm = if on { if dark { 0.5 } else { 0.62 } } else { 0.0 };
    let line = ui.color(Token::BorderSubtle);
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, height: Size::Fixed(CARD), pad: Sides::xy(18.0, 0.0), gap: 16.0, align: Align::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, rect| {
            cx.painter.rrect(rect, Corners::all(13.0), base, 0.0, Color::TRANSPARENT);
            // Faded out by the time it reaches the rounded corner.
            scene::glow(cx.painter, vec2(rect.max.x - 185.0, rect.max.y - 10.0), 300.0, 150.0, warm, |v| vec2(v.x.clamp(rect.min.x, rect.max.x), v.y.clamp(rect.min.y, rect.max.y)));
            cx.painter.rrect(rect, Corners::all(13.0), Color::TRANSPARENT, 1.0, line);
        })),
    );
    if let Lead::Tile(m) = &r.lead {
        brands::tile_of(ui, *m, &r.title, 46.0);
    }
    ui.column().fill_width().gap(1).show(|ui| {
        let mut st = ui.text_style(TextRole::BodyStrong);
        (st.size, st.line_height) = (16.5, 22.0);
        ui.text_leaf(r.title.clone(), st, fg, false, true, Style { width: Size::FILL, ..Style::default() });
        let mut st = ui.text_style(TextRole::Body);
        (st.size, st.line_height) = (13.5, 18.0);
        ui.text_leaf(r.sub.clone(), st, sec, false, true, Style { width: Size::FILL, ..Style::default() });
    });
    if let Some(t) = &r.code {
        let (code, left) = t.now();
        let shown = if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code };
        kit::code(ui, shown, 25.0, fg);
        let core = kit::core(ui);
        kit::tick_ring(ui, 32.0, left as f32 / t.period as f32 * 30.0, core, None, 0.0);
    }
    let go = kit::button(ui, "pal-card-go", None, r.fill.unwrap_or("Copy"), "↵", on, false);
    ui.end();
    ix.clicked || go
}

fn list_height(rows: &[Row]) -> f32 {
    if rows.is_empty() {
        return 96.0;
    }
    let named = |g: &str| !g.is_empty();
    let groups = usize::from(named(rows[0].group)) + rows.windows(2).filter(|w| w[0].group != w[1].group && named(w[1].group)).count();
    rows.iter().map(Row::height).sum::<f32>() + groups as f32 * HEADING + if rows[0].card { 16.0 } else { 10.0 }
}

/// What the keys do for the selected row, main action first.
fn legend(r: &Row, quick: bool, terminal: &str) -> Vec<(String, String)> {
    let c = |k: &str| kit::cmd(k);
    let s = |a: String, b: &str| (a, b.to_owned());
    match r.item {
        Item::Entry(_) => {
            let mut v = vec![s("↵".into(), r.fill.unwrap_or(if quick { "Copy password" } else { "Open" }))];
            if !quick || r.fill.is_some() {
                v.push(s(c("C"), "Copy password"));
            }
            if r.code.is_some() {
                v.push(s(c("T"), "Copy code"));
            }
            if r.has_user {
                v.push(s(c("U"), "Copy username"));
            }
            v
        }
        Item::Host(_) if quick => vec![("↵".into(), format!("Connect in {terminal}")), s(c("C"), "Copy command")],
        Item::Host(_) => vec![s("↵".into(), "Open"), (c("↵"), format!("Connect in {terminal}")), s(c("C"), "Copy command")],
        Item::Key(_) => vec![s("↵".into(), if quick { "Copy public key" } else { "Open" })],
        Item::Action(_) => vec![s("↵".into(), "Run")],
    }
}

/// The panel's inside: search, results, and what the keys do. Returns what
/// was chosen. `quick` is the search field's hint in quick access.
#[allow(clippy::too_many_arguments)]
pub fn panel(ui: &mut Ui, q: &mut String, focus: &mut u8, sel: &mut usize, rows: &[Row], max_list: f32, quick: Option<&str>, terminal: &str) -> Option<(usize, Choice)> {
    let mut chosen = None;
    let line = ui.color(Token::BorderSubtle);
    let (sec, muted) = (ui.color(Token::TextSecondary), ui.color(Token::TextMuted));
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, height: Size::Fixed(58.0), pad: Sides::xy(18.0, 0.0), gap: 10.0, align: Align::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: vec2(r.min.x, r.max.y - 1.0), max: r.max }, line))),
    );
    ui.icon_leaf("search", 18.0, sec);
    let r = ui.text_input(q).placeholder(quick.unwrap_or("Search logins, servers and actions")).bare().fill_width().id("palette-q").show();
    if *focus > 0 {
        ui.request_focus(r.id);
        *focus -= 1;
        ui.request_repaint_after(0.0);
    }
    ui.end();
    let carded = rows.first().is_some_and(|r| r.card);
    ui.scroll("palette-rows").height(list_height(rows).min(max_list)).show(|ui| {
        ui.column().fill_width().pad(Sides { left: 8.0, right: 8.0, top: if carded { 8.0 } else { 2.0 }, bottom: 8.0 }).show(|ui| {
            let mut last = "";
            for (i, r) in rows.iter().enumerate() {
                if r.group != last && !r.group.is_empty() {
                    last = r.group;
                    ui.row().height(HEADING).pad(Sides { left: 12.0, right: 12.0, top: 8.0, bottom: 0.0 }).align(Align::Center).show(|ui| kit::text(ui, r.group, TextRole::BodyStrong, Some(12.5), muted));
                }
                if if r.card { card(ui, r, i == *sel) } else { row(ui, r, i == *sel, i) } {
                    *sel = i;
                    chosen = Some((i, Choice::Main));
                }
            }
            if rows.is_empty() {
                ui.column().fill_width().height(86.0).align(Align::Center).justify(Justify::Center).show(|ui| {
                    kit::text(ui, format!("Nothing called “{}”", q.trim()), TextRole::Body, Some(14.0), sec);
                });
            }
        });
    });
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, height: Size::Fixed(44.0), pad: Sides::xy(20.0, 0.0), gap: 20.0, align: Align::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line))),
    );
    if let Some(r) = rows.get(*sel) {
        let (fg, lit) = (ui.color(Token::Foreground), kit::lit_text(ui));
        for (i, (key, what)) in legend(r, quick.is_some(), terminal).into_iter().enumerate() {
            let (a, b) = if i == 0 { (lit, lit) } else { (fg, sec) };
            ui.row().gap(7).align(Align::Center).show(|ui| {
                kit::text(ui, key, TextRole::BodyStrong, Some(13.0), a);
                kit::text(ui, what, if i == 0 { TextRole::BodyStrong } else { TextRole::Body }, Some(13.0), b);
            });
        }
    }
    ui.end();
    if rows.iter().any(|r| r.code.is_some()) {
        ui.request_repaint_after(1.0);
    }
    let n = rows.len();
    let step = if ui.key_pressed(Key::ArrowDown) { 1 } else if ui.key_pressed(Key::ArrowUp) { n.wrapping_sub(1) } else { 0 };
    if step != 0 && n > 0 {
        *sel = (*sel + step) % n;
        let sid = ui.scroll_id("palette-rows");
        let above: f32 = rows[..*sel].iter().map(Row::height).sum();
        ui.scroll_to(sid, (above - max_list * 0.4).max(0.0));
    }
    let cmd_enter = ui.modifiers().command() && ui.key_down(Key::Enter);
    let key = if cmd_enter {
        Some(Choice::Connect)
    } else if ui.key_pressed(Key::Enter) {
        Some(Choice::Main)
    } else {
        [('c', Choice::CopyPassword), ('t', Choice::CopyCode), ('u', Choice::CopyUser)].into_iter().find(|(c, _)| ui.shortcut_pressed(*c)).map(|(_, a)| a)
    };
    if let Some(a) = key
        && *sel < n
    {
        chosen = Some((*sel, a));
    }
    chosen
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
        return;
    }
    let rows = rows(app, &app.palette_query.clone(), false, None);
    app.palette_sel = app.palette_sel.min(rows.len().saturating_sub(1));
    let mut q = std::mem::take(&mut app.palette_query);
    let (mut sel, mut focus) = (app.palette_sel, app.palette_focus);
    let terminal = app.settings.terminal.terminal().resolve().name();
    let scrim = ui.color(Token::Scrim);
    let fill = ui.color(Token::SurfaceRaised);
    let border = ui.color(Token::Border);
    let shadows = Elevation::Level3.shadows(ui.theme.darkness(), ui.color(Token::ShadowInk));
    let top_pad = (ui.screen_size().y * 0.13).clamp(48.0, 120.0);
    let mut chosen = None;
    ui.layer(LayerPlace::Screen, vec2(0.0, 0.0), t, Some(scrim_id), |ui| {
        if let Some(root) = ui.layer_root_building() {
            let st = ui.node_style(root);
            st.align = Align::Center;
            st.pad = Sides { left: 16.0, right: 16.0, top: top_pad, bottom: 24.0 };
            ui.set_paint(root, Box::new(move |cx, r| cx.painter.rect(r, scrim)));
        }
        ui.begin(
            Style { width: Size::FILL, max: vec2(680.0, f32::INFINITY), ..Style::default() },
            Some(id.with("panel")),
            Sense::HOVER,
            CursorIcon::Default,
            true,
            Some(Box::new(move |cx, r| {
                cx.painter.shadows(r, Corners::all(16.0), &shadows);
                cx.painter.rrect(r, Corners::all(16.0), fill, 1.0, border);
            })),
        );
        chosen = panel(ui, &mut q, &mut focus, &mut sel, &rows, 420.0, None, terminal);
        ui.end();
    });
    if q.trim() != app.palette_last {
        app.palette_last = q.trim().to_owned();
        sel = 0;
    }
    (app.palette_query, app.palette_sel, app.palette_focus) = (q, sel, focus);
    let Some((i, choice)) = chosen else { return };
    let Some(item) = rows.get(i).map(|r| r.item) else { return };
    if copy(app, item, choice).map(|r| report(ui, app, r)).is_some() {
        app.palette = false;
        return;
    }
    let now = ui.time();
    app.palette = false;
    match item {
        Item::Host(id) if choice == Choice::Connect => app.terminal_request = Some(id),
        Item::Action(cmd) => return run_command(app, cmd, now),
        _ => {}
    }
    show(app, item);
}

/// Goes to an item's page.
pub fn show(app: &mut App, item: Item) {
    let Some(o) = app.open_mut() else { return };
    match item {
        Item::Entry(id) => {
            o.section = Section::Passwords;
            o.pw.folder = None;
            o.pw.tag = None;
            o.pw.filter = 0;
            o.pw.query.clear();
            o.pw.selected = Some(id);
            o.pw.detail = true;
            o.pw.scroll_to_selected = true;
        }
        Item::Host(id) => {
            o.section = Section::SshHosts;
            o.hosts.tag = None;
            o.hosts.query.clear();
            o.hosts.selected = Some(id);
            o.hosts.detail = true;
            o.hosts.map = false;
        }
        Item::Key(id) => {
            o.section = Section::SshKeys;
            o.keys.selected = Some(id);
            o.keys.detail = true;
        }
        Item::Action(_) => {}
    }
}

/// Copies what the choice asks for, if it's a copy: `Ok` names it.
pub fn copy(app: &mut App, item: Item, choice: Choice) -> Option<Result<&'static str, String>> {
    let o = app.open()?;
    let (value, what, secret) = match (item, choice) {
        (Item::Entry(id), c) => {
            let e = o.vault.entry(id)?;
            match c {
                Choice::CopyPassword => (e.password.expose().to_owned(), "password", true),
                Choice::CopyCode => (Totp::parse(e.totp.expose()).ok()?.now().0, "code", true),
                Choice::CopyUser => (e.username.clone(), "username", true),
                _ => return None,
            }
        }
        (Item::Host(id), Choice::CopyPassword) => (super::hosts::command_line(o, o.vault.ssh_host(id)?), "command", false),
        (Item::Key(id), Choice::CopyPassword) => (o.vault.ssh_key(id)?.public_key.clone(), "public key", false),
        _ => return None,
    };
    if value.is_empty() {
        return None;
    }
    let r = if secret { app.copy(&value, what) } else { app.copy_plain(&value) };
    Some(r.map(|()| what))
}

fn report(ui: &mut Ui, app: &App, r: Result<&'static str, String>) {
    match r {
        // The countdown in the corner covers secrets.
        Ok(what) if app.clip.status().is_none() => ui.toast(Toast::new(format!("{} copied", kit::capital(what)))),
        Ok(_) => {}
        Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
    }
}
