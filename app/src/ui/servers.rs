//! Servers as you see them: the map, the list, and one server's page. The
//! editor, dialogs and actions are in hosts.rs.

use std::collections::HashMap;

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Align, Color, Justify, Mode, Sides, TextRole, Token, Ui, vec2};
use uuid::Uuid;
use wardlight_ssh::launch::Terminal;
use wardlight_vault::{AgentRule, SshHost, Vault};

use super::hosts::{Act, target};
use super::kit::{self, Dot};
use super::scene::{self, Glass, Lamp, Ridge, Scene, Wire};
use super::{Fit, scene::ridge_colors};
use crate::live::{Reach, Status, duration};
use crate::state::Open;

/// What the screen knows about a server beyond the vault.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    pub status: Status,
    /// Its open tunnels.
    pub tunnels: usize,
    pub checking: bool,
}

impl Now {
    pub fn is_lit(&self) -> bool {
        self.status.is_live() || self.tunnels > 0
    }

    fn is_down(&self) -> bool {
        self.status.reach == Some(Reach::Down) && !self.is_lit() && !self.status.carrying
    }

    fn dot(&self) -> Dot {
        if self.is_lit() || self.status.carrying {
            Dot::Lit
        } else {
            match self.status.reach {
                Some(Reach::Up(_)) => Dot::Up,
                Some(Reach::Down) => Dot::Down,
                None => Dot::Unknown,
            }
        }
    }

    /// The few words beside a server's name.
    fn note(&self, h: &SshHost) -> String {
        if let Some(s) = self.status.session {
            duration(s)
        } else if self.tunnels > 0 {
            "Tunnel open".into()
        } else {
            match self.status.reach {
                Some(Reach::Up(ms)) => format!("{ms} ms"),
                Some(Reach::Down) => "No reply".into(),
                None if !h.jump_host.is_empty() => format!("Through {}", h.jump_host),
                None if self.checking => "Checking…".into(),
                None => String::new(),
            }
        }
    }
}

pub type Nows = HashMap<Uuid, Now>;

fn is_dusk(ui: &Ui) -> bool {
    ui.mode() == Mode::Light
}

/// Servers by group (the first tag), groups by name, the ungrouped last.
/// Inside a group the ones others go through come first.
fn groups<'a>(hosts: impl Iterator<Item = &'a SshHost>, v: &Vault) -> Vec<(String, Vec<&'a SshHost>)> {
    let is_jump = |h: &SshHost| v.ssh_hosts.iter().any(|o| o.jump_host == h.alias);
    let mut out: Vec<(String, Vec<&SshHost>)> = Vec::new();
    for h in hosts {
        let g = h.tags.first().cloned().unwrap_or_default();
        match out.iter_mut().find(|(n, _)| *n == g) {
            Some((_, l)) => l.push(h),
            None => out.push((g, vec![h])),
        }
    }
    out.sort_by_key(|(n, _)| (n.is_empty(), n.to_lowercase()));
    for (_, l) in &mut out {
        l.sort_by_key(|h| (!is_jump(h), !h.jump_host.is_empty(), h.alias.to_lowercase()));
    }
    out
}

/// Puts indices in the order the list shows them.
pub(super) fn sort(v: &Vault, idx: &mut [usize]) {
    let order: Vec<Uuid> = groups(idx.iter().map(|&i| &v.ssh_hosts[i]), v).into_iter().flat_map(|(_, l)| l).map(|h| h.id).collect();
    idx.sort_by_key(|&i| order.iter().position(|id| *id == v.ssh_hosts[i].id));
}

/// An address on a private network.
fn is_local(host: &str) -> bool {
    host.parse::<std::net::Ipv4Addr>().is_ok_and(|a| a.is_private()) || host.ends_with(".local")
}

fn group_title(name: &str, only: bool) -> String {
    if !name.is_empty() {
        kit::capital(name)
    } else if only {
        "All servers".into()
    } else {
        "No group".into()
    }
}

// ----------------------------------------------------------------------- map

/// Eases a lantern on and off.
fn ease(ui: &mut Ui, what: &str, id: Uuid, on: bool) -> f32 {
    let id = ui.make_id((what, id));
    let m = ui.motion().smooth;
    ui.spring(id, 0, if on { 1.0 } else { 0.0 }, m).clamp(0.0, 1.0)
}

struct Laid {
    scene: Scene,
    /// The server each lamp stands for (`None`: this computer).
    who: Vec<Option<Uuid>>,
    labels: Vec<(f32, String)>,
    height: f32,
}

fn lay_out(ui: &mut Ui, v: &Vault, hosts: &[&SshHost], nows: &Nows, w: f32, h: f32, over: Option<Uuid>) -> Laid {
    let dusk = is_dusk(ui);
    let mut groups = groups(hosts.iter().copied(), v);
    let only = groups.len() == 1;
    // The front hill also holds this computer: what's on the same network
    // belongs there, or else what's reached directly.
    let near = |l: &[&SshHost]| {
        let direct = l.iter().filter(|h| h.jump_host.is_empty());
        (direct.clone().filter(|h| is_local(&h.hostname)).count(), direct.count())
    };
    if let Some(i) = groups.iter().enumerate().max_by_key(|(_, (_, l))| near(l)).map(|(i, _)| i) {
        let g = groups.remove(i);
        groups.push(g);
    }
    let left = (w * 0.17).clamp(96.0, 190.0);
    let per_row = (((w - left - 60.0) / 150.0) as usize).max(1);
    let mut rows: Vec<(Option<String>, Vec<&SshHost>)> = Vec::new();
    for (name, list) in &groups {
        for (i, chunk) in list.chunks(per_row).enumerate() {
            rows.push(((i == 0).then(|| group_title(name, only)), chunk.to_vec()));
        }
    }
    let n = rows.len().max(1);
    let (top, bottom) = (250.0, 210.0);
    let step = if n > 1 { ((h - top - bottom) / (n - 1) as f32).clamp(182.0, 290.0) } else { 0.0 };
    let height = (top + step * (n - 1) as f32 + bottom).max(h);
    let first = if n == 1 { h * 0.56 } else { top.max(height - bottom - step * (n - 1) as f32) };
    let ground = if dusk { ui.color(Token::Surface) } else { Color::hex(0x0D111D) };
    let ridges: Vec<Ridge> = (0..n)
        .map(|i| {
            let (a, b) = ridge_colors(dusk, i, n, ground);
            Ridge { y: first + step * i as f32, roll: 19.0 - 2.0 * (i % 3) as f32, len: 190.0 + 36.0 * (i % 4) as f32, phase: 0.6 + 1.7 * i as f32, top: a, bottom: b }
        })
        .collect();
    let mut lamps = vec![Lamp {
        x: left,
        ridge: n - 1,
        post: 0.0,
        size: 1.25,
        glass: Glass::Mac { on: true },
        lit: 0.0,
        reach: 0.0,
        name: if cfg!(target_os = "macos") { "This Mac".into() } else { "This computer".into() },
        sub: String::new(),
        hover: 0.0,
    }];
    let mut who = vec![None];
    let mut labels = Vec::new();
    for (r, (label, list)) in rows.iter().enumerate() {
        if let Some(l) = label {
            labels.push((ridges[r].at(36.0) - 30.0, l.clone()));
        }
        // Leave room for this computer on its hill, and stagger the others.
        let from = if r + 1 == n { left + 130.0 } else { left + 120.0 + 40.0 * (r % 2) as f32 };
        let gap = ((w - from - 70.0) / list.len() as f32).min(400.0);
        for (i, h) in list.iter().enumerate() {
            let now = nows.get(&h.id).copied().unwrap_or_default();
            let down = now.is_down();
            let via = now.status.carrying && !now.is_lit();
            let lit = ease(ui, "lit", h.id, now.is_lit() || now.status.carrying);
            lamps.push(Lamp {
                x: from + gap * (i as f32 + 0.5),
                ridge: r,
                // Uneven posts keep a wire from running through its neighbours.
                post: 62.0 + 24.0 * (i % 2) as f32 + if now.is_lit() { 8.0 } else { 0.0 },
                size: 1.0 + 0.3 * if via { 0.3 } else { lit },
                glass: if down { Glass::Broken } else { Glass::Lantern },
                lit,
                reach: if via { 0.5 } else { 1.15 },
                name: h.alias.clone(),
                sub: if via { "On the way".into() } else { now.note(h) },
                hover: if over == Some(h.id) { 1.0 } else { 0.0 },
            });
            who.push(Some(h.id));
        }
    }
    let at = |alias: &str| hosts.iter().find(|h| h.alias == alias).and_then(|h| who.iter().position(|w| *w == Some(h.id)));
    let wires = hosts
        .iter()
        .filter_map(|h| {
            let to = who.iter().position(|w| *w == Some(h.id))?;
            let from = if h.jump_host.is_empty() { 0 } else { at(&h.jump_host)? };
            Some(Wire { from, to, lit: lamps[to].lit, broken: lamps[to].glass == Glass::Broken, sag: 18.0 })
        })
        .collect();
    Laid { scene: Scene { sky: scene::sky(dusk), dusk, stars: if dusk { 0 } else { 70 }, star_depth: 0.3, ridges, lamps, wires }, who, labels, height }
}

fn label_styles(ui: &Ui) -> (lumen_text::TextStyle, lumen_text::TextStyle) {
    let mut a = ui.text_style(TextRole::BodyStrong);
    (a.size, a.line_height) = (13.5, 18.0);
    let mut b = ui.text_style(TextRole::Body);
    (b.size, b.line_height) = (12.5, 17.0);
    (a, b)
}

/// A page title that stays readable over the scene.
fn title(ui: &mut Ui, s: &str) {
    let fg = ui.color(Token::Foreground);
    kit::text(ui, s, TextRole::Heading1, Some(26.0), fg);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn map(ui: &mut Ui, o: &mut Open, fit: Fit, tunnels_open: &[(Uuid, String, u16)], nows: &Nows, set_up: bool, hosts: &[usize], acts: &mut Vec<Act>) {
    let list: Vec<&SshHost> = hosts.iter().map(|&i| &o.vault.ssh_hosts[i]).collect();
    let id = ui.make_id("server-map");
    let ix = ui.interact(id, Sense::CLICK, false);
    let (w, h) = (ui.screen_size().x - fit.sidebar(), ui.screen_size().y);
    let mut laid = lay_out(ui, &o.vault, &list, nows, w, h, None);
    let pointer = ui.pointer().filter(|_| ix.hovered).map(|p| p - ix.rect.min);
    let over = pointer.and_then(|p| (1..laid.who.len()).find(|&i| laid.scene.hit(i).contains(p)));
    if let Some(i) = over {
        laid.scene.lamps[i].hover = 1.0;
        if ix.clicked
            && let Some(id) = laid.who[i]
        {
            acts.push(Act::Select(id));
        }
    }
    let (name, sub) = label_styles(ui);
    let muted = ui.color(Token::TextSecondary);
    let mut group = name;
    group.size = 13.0;
    let Laid { scene, labels, height, .. } = laid;
    let title_text = o.hosts.tag.as_ref().map_or_else(|| "Servers".into(), |t| kit::capital(t));
    ui.scroll("server-map-scroll").show(|ui| {
        ui.begin(
            Style { width: Size::FILL, height: Size::Fixed(height), pad: Sides { left: 36.0, right: 28.0, top: 22.0, bottom: 24.0 }, ..Style::default() },
            Some(id),
            Sense::CLICK,
            if over.is_some() { CursorIcon::Pointer } else { CursorIcon::Default },
            false,
            Some(Box::new(move |cx, r| {
                scene.paint(cx, r, &name, &sub);
                for (y, l) in &labels {
                    let g = cx.galley(l, &group);
                    cx.painter.text(cx.text, &g, vec2(r.min.x + 36.0, r.min.y + y), muted);
                }
            })),
        );
        ui.row().fill_width().gap(10).align(Align::Center).show(|ui| {
            title(ui, &title_text);
            ui.spacer();
            let mut map = true;
            if kit::segmented(ui, &mut map, &[(true, "Map"), (false, "List")]) && !map {
                acts.push(Act::ShowMap(false));
            }
            if kit::icon_button_in(ui, "map-new", "plus", "New server", true) {
                acts.push(Act::New);
            }
        });
        ui.spacer();
        ui.row().fill_width().gap(12).wrap().show(|ui| {
            if !set_up {
                dock(ui, "setup", None, "Use them from any terminal", "Add these servers to your SSH config", |ui| {
                    if kit::button(ui, "map-setup", None, "Set up", "W", false, false) {
                        acts.push(Act::Write);
                    }
                });
            }
            for h in list.iter().filter(|h| nows.get(&h.id).is_some_and(|n| n.status.is_live())) {
                let secs = nows[&h.id].status.session.unwrap_or(0);
                dock(ui, &format!("s/{}", h.id), Some(Dot::Lit), &h.alias, &format!("Session open {}", duration(secs)), |_| {});
            }
            for (id, name, port) in tunnels_open {
                dock(ui, &format!("t/{id}"), Some(Dot::Lit), name, &format!("localhost:{port}"), |ui| {
                    let mut on = true;
                    ui.scope(("dock-tunnel", *id), |ui| {
                        if ui.switch("", &mut on).changed() {
                            acts.push(Act::Tunnel(*id, false));
                        }
                    });
                });
            }
        });
        ui.end();
    });
}

/// Something that's open, along the bottom of the map.
fn dock(ui: &mut Ui, key: &str, light: Option<Dot>, title: &str, sub: &str, actions: impl FnOnce(&mut Ui)) {
    let _ = key;
    let (fill, line) = (ui.color(Token::SurfaceRaised).with_alpha(0.92), ui.color(Token::Border));
    ui.begin(
        Style { dir: Dir::Row, height: Size::Fixed(58.0), pad: Sides { left: 14.0, right: 14.0, top: 0.0, bottom: 0.0 }, gap: 12.0, align: Align::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(14.0), fill, 1.0, line))),
    );
    if let Some(d) = light {
        kit::dot(ui, d);
    }
    let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
    ui.column().gap(1).show(|ui| {
        kit::text(ui, title, TextRole::BodyStrong, Some(13.5), fg);
        kit::small(ui, sub, 12.5, sec);
    });
    actions(ui);
    ui.end();
}

// ---------------------------------------------------------------------- list

pub(super) fn list(ui: &mut Ui, o: &mut Open, nows: &Nows, fit: Fit, translucent: bool, idx: &[usize], acts: &mut Vec<Act>) {
    let width = fit.list();
    kit::list_column(ui, width, translucent, |ui| {
        ui.row().fill_width().pad(Sides { left: 10.0, right: 2.0, top: 0.0, bottom: 8.0 }).gap(2).align(Align::Center).show(|ui| {
            let fg = ui.color(Token::Foreground);
            let title = o.hosts.tag.as_ref().map_or_else(|| "Servers".into(), |t| kit::capital(t));
            kit::text(ui, title, TextRole::Heading2, Some(20.0), fg);
            ui.spacer();
            if fit != Fit::Narrow && kit::icon_button(ui, "hosts-map", "map", "Show the map") {
                acts.push(Act::ShowMap(true));
            }
            if kit::icon_button(ui, "hosts-import", "file-down", "Import from your SSH config") {
                acts.push(Act::Import);
            }
            if kit::icon_button(ui, "hosts-new", "plus", "New server") {
                acts.push(Act::New);
            }
        });
        let total = o.vault.ssh_hosts.len();
        let results = (!o.hosts.query.is_empty()).then_some(idx.len());
        if total > 8 || !o.hosts.query.is_empty() {
            ui.row().fill_width().pad(Sides::xy(2.0, 0.0)).show(|ui| {
                ui.search_field(&mut o.hosts.query).placeholder(format!("Filter {total} servers")).results(results).cmd_key('f').fill_width().id("hosts-search");
            });
        }
        let now = ui.time();
        if let Some(since) = o.lights.update(2, o.vault.ssh_hosts.is_empty(), now) {
            ui.column().fill().justify(Justify::Center).align(Align::Center).show(|ui| kit::lighting(ui, since, kit::WardCore::Icon("server"), "Server added"));
            return;
        }
        if idx.is_empty() {
            ui.column().fill().justify(Justify::Center).align(Align::Center).pad(Sides::xy(20.0, 28.0)).show(|ui| {
                if total == 0 {
                    kit::empty_actions(ui, 132.0, kit::WardCore::Icon("server"), "No servers yet", "Add one, or bring in the hosts your SSH config already has.", |ui| {
                        if kit::key_chip(ui, &kit::cmd("N"), "new server", true) {
                            acts.push(Act::New);
                        }
                        if kit::key_chip(ui, "I", "import", false) {
                            acts.push(Act::Import);
                        }
                    });
                } else {
                    kit::empty_actions(ui, 92.0, kit::WardCore::Icon("search"), "Nothing matches", "Search looks at names, addresses, users and groups.", |ui| {
                        if kit::key_chip(ui, "", "clear", false) {
                            acts.push(Act::ClearFilter);
                        }
                    });
                }
            });
            return;
        }
        let shown: Vec<&SshHost> = idx.iter().map(|&i| &o.vault.ssh_hosts[i]).collect();
        let lit = |h: &&&SshHost| nows.get(&h.id).is_some_and(Now::is_lit);
        let open: Vec<&SshHost> = shown.iter().filter(lit).copied().collect();
        let rest = groups(shown.iter().filter(|h| !lit(h)).copied(), &o.vault);
        let only = rest.len() == 1 && open.is_empty();
        let mut all: Vec<(String, Vec<&SshHost>)> = Vec::new();
        if !open.is_empty() {
            all.push(("Connected".into(), open));
        }
        all.extend(rest.into_iter().map(|(n, l)| (group_title(&n, only), l)));
        if o.hosts.scroll_to_selected {
            o.hosts.scroll_to_selected = false;
            if let Some(sel) = o.hosts.selected
                && let Some(pos) = all.iter().flat_map(|(_, l)| l).position(|h| h.id == sel)
            {
                kit::scroll_into_view(ui, "hosts-list", ("host", sel), pos, 54.0);
            }
        }
        let mut n = 0;
        ui.scroll("hosts-list").show(|ui| {
            ui.column().fill_width().gap(1).pad(Sides { left: 0.0, right: 0.0, top: 0.0, bottom: 12.0 }).show(|ui| {
                for (g, list) in &all {
                    kit::list_group(ui, g, "");
                    for h in list {
                        let now = nows.get(&h.id).copied().unwrap_or_default();
                        let appear = kit::appear(ui, o.hosts.shown_at, n);
                        n += 1;
                        let note = now.note(h);
                        let color = if now.is_lit() {
                            kit::lit_text(ui)
                        } else if now.is_down() {
                            ui.color(Token::Danger)
                        } else {
                            ui.color(Token::TextMuted)
                        };
                        let on = o.hosts.selected == Some(h.id);
                        if kit::item_row(ui, ("host", h.id), |ui| kit::dot(ui, now.dot()), &h.alias, &target(h), true, (!note.is_empty()).then_some((note.as_str(), color)), on, appear) {
                            acts.push(Act::Select(h.id));
                        }
                    }
                }
            });
        });
    });
}

// ---------------------------------------------------------------------- page

/// A section on a server's page.
fn section(ui: &mut Ui, title: &str, add: Option<(&str, &str)>) -> bool {
    let fg = ui.color(Token::Foreground);
    let mut clicked = false;
    ui.row().fill_width().height(34.0).align(Align::Center).show(|ui| {
        kit::text(ui, title, TextRole::BodyStrong, Some(15.0), fg);
        ui.spacer();
        if let Some((id, hint)) = add {
            clicked = kit::icon_button(ui, id, "plus", hint);
        }
    });
    clicked
}

/// A row with a hairline above it.
fn line(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    let c = ui.color(Token::BorderSubtle);
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, min: vec2(0.0, 52.0), pad: Sides::xy(0.0, 8.0), gap: 12.0, align: Align::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rect(lumen_gpui::lumen_core::Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, c))),
    );
    f(ui);
    ui.end();
}

fn two_lines(ui: &mut Ui, a: &str, b: &str, typed: bool) {
    let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
    ui.column().fill_width().gap(1).show(|ui| {
        kit::text(ui, a, TextRole::BodyStrong, Some(14.0), fg);
        if typed {
            kit::code(ui, b, 12.5, sec);
        } else {
            kit::small(ui, b, 12.5, sec);
        }
    });
}

/// The way to a server: the hosts it goes through, itself last.
fn route<'a>(v: &'a Vault, h: &'a SshHost) -> Vec<&'a SshHost> {
    let mut way = vec![h];
    while let Some(j) = v.ssh_hosts.iter().find(|x| x.alias == way[way.len() - 1].jump_host) {
        if way.iter().any(|w| w.id == j.id) || way.len() == 4 {
            break;
        }
        way.push(j);
    }
    way.reverse();
    way
}

const HEADER: f32 = 330.0;

fn header_scene(ui: &mut Ui, v: &Vault, h: &SshHost, nows: &Nows, w: f32) -> Scene {
    let dusk = is_dusk(ui);
    let now = nows.get(&h.id).copied().unwrap_or_default();
    let lit = ease(ui, "lit", h.id, now.is_lit());
    let down = now.is_down();
    let ground = ui.color(Token::Surface);
    let ((a, b), (c, d)) = (ridge_colors(dusk, 0, 2, ground), ridge_colors(dusk, 1, 2, ground));
    // No reply: the sky turns.
    let mut sky = scene::sky(dusk);
    if down {
        let to = if dusk { [0xC3A9B4, 0xE0CCD2, 0xF3DDD3] } else { [0x120D14, 0x211823, 0x3A262D] };
        for (s, t) in sky.iter_mut().zip(to) {
            *s = s.mix(Color::hex(t), 0.85);
        }
    }
    let way = route(v, h);
    let side = (w * 0.15).clamp(70.0, 130.0);
    let gap = (w - side * 2.0 - 30.0) / way.len() as f32;
    let mut lamps = vec![Lamp {
        x: side,
        ridge: 1,
        post: 0.0,
        size: 1.15,
        glass: Glass::Mac { on: lit > 0.5 },
        lit: 0.0,
        reach: 0.0,
        name: if cfg!(target_os = "macos") { "This Mac".into() } else { "This computer".into() },
        sub: String::new(),
        hover: 0.0,
    }];
    for (i, s) in way.iter().enumerate() {
        let last = i + 1 == way.len();
        let n = nows.get(&s.id).copied().unwrap_or_default();
        lamps.push(Lamp {
            x: side + gap * (i + 1) as f32,
            ridge: 1,
            post: if last { 92.0 } else { 70.0 },
            size: if last { 1.5 } else { 1.1 },
            glass: if last && down || n.is_down() { Glass::Broken } else { Glass::Lantern },
            lit,
            reach: if last { 1.1 } else { 0.5 },
            name: s.alias.clone(),
            sub: match n.status.reach {
                Some(Reach::Up(ms)) => format!("{ms} ms"),
                Some(Reach::Down) if !n.is_lit() => "No reply".into(),
                _ => String::new(),
            },
            hover: 0.0,
        });
    }
    let wires = (1..lamps.len()).map(|i| Wire { from: i - 1, to: i, lit, broken: lamps[i].glass == Glass::Broken, sag: 20.0 }).collect();
    Scene {
        sky,
        dusk,
        stars: if dusk { 0 } else { 40 },
        star_depth: 0.4,
        ridges: vec![
            Ridge { y: HEADER - 104.0, roll: 13.0, len: 150.0, phase: 1.1, top: a, bottom: b },
            Ridge { y: HEADER - 76.0, roll: 10.0, len: 170.0, phase: 3.4, top: c, bottom: d },
        ],
        lamps,
        wires,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn page(ui: &mut Ui, o: &mut Open, nows: &Nows, open_tunnels: &[Uuid], terminal: Terminal, fit: Fit, hints: bool, acts: &mut Vec<Act>) {
    let Some(h) = o.hosts.selected.and_then(|id| o.vault.ssh_host(id)).cloned() else {
        kit::panel(ui, |ui| {
            ui.column().fill().justify(Justify::Center).align(Align::Center).pad(Sides::xy(32.0, 32.0)).show(|ui| {
                kit::empty(ui, 92.0, kit::WardCore::Icon("server"), if o.vault.ssh_hosts.is_empty() { "Your servers, one key away" } else { "Nothing selected" }, if o.vault.ssh_hosts.is_empty() { "Keys stay in the vault. ssh asks Wardlight, and Wardlight asks you." } else { "Pick a server from the list." });
            });
        });
        return;
    };
    let narrow = fit == Fit::Narrow;
    let now = nows.get(&h.id).copied().unwrap_or_default();
    let launching = o.hosts.launching.is_some();
    let side = if narrow { 18.0 } else { 36.0 };
    kit::panel(ui, |ui| {
        ui.scroll("host-detail").show(|ui| {
            let id = ui.make_id("server-header");
            let w = fit.page(ui);
            let scene = header_scene(ui, &o.vault, &h, nows, w);
            let (name, sub) = label_styles(ui);
            ui.begin(
                Style { width: Size::FILL, height: Size::Fixed(HEADER), pad: Sides { left: side, right: side.min(28.0), top: if narrow { 42.0 } else { 22.0 }, bottom: 0.0 }, ..Style::default() },
                Some(id),
                Sense::NONE,
                CursorIcon::Default,
                false,
                Some(Box::new(move |cx, r| scene.paint(cx, r, &name, &sub))),
            );
            ui.row().fill_width().gap(10).show(|ui| {
                if narrow && kit::icon_button_in(ui, "host-back", "chevron-left", "All servers", true) {
                    acts.push(Act::Back);
                }
                ui.column().fill_width().gap(2).show(|ui| {
                    title(ui, &h.alias);
                    let sec = ui.color(Token::TextSecondary);
                    kit::code(ui, target(&h), 13.0, sec);
                    let (text, color) = if let Some(s) = now.status.session {
                        (format!("Connected for {}", duration(s)).replace("for just now", "just now"), kit::lit_text(ui))
                    } else if now.tunnels > 0 {
                        ("Tunnel open".into(), kit::lit_text(ui))
                    } else if now.is_down() {
                        ("No reply".into(), ui.color(Token::Danger))
                    } else if now.checking {
                        ("Checking…".into(), sec)
                    } else {
                        (String::new(), sec)
                    };
                    if !text.is_empty() {
                        kit::text(ui, text, TextRole::BodyStrong, Some(13.5), color);
                    }
                });
                let done = kit::is_copied(ui, o.hosts.copied, "cmd");
                if kit::icon_button_in(ui, "host-copy", if done { "check" } else { "copy" }, "Copy the ssh command", true) {
                    acts.push(Act::CopyCommand);
                }
                if kit::icon_button_in(ui, "host-edit", "pencil", "Edit", true) {
                    acts.push(Act::Edit);
                }
                if now.is_down() && kit::button(ui, "host-retry", None, "Check again", "", false, false) {
                    acts.push(Act::Recheck);
                }
                let label = if launching {
                    "Opening…".to_owned()
                } else if now.status.is_live() {
                    "New session".into()
                } else {
                    "Connect".into()
                };
                if kit::button(ui, "host-connect", None, &label, if hints { "↵" } else { "" }, true, false) && !launching {
                    acts.push(Act::Terminal);
                }
            });
            ui.end();

            ui.column().fill_width().pad(Sides { left: side, right: side, top: 4.0, bottom: 28.0 }).show(|ui| {
                let left = |ui: &mut Ui, acts: &mut Vec<Act>| {
                    if section(ui, "Tunnels", Some(("tunnel-new", "Add a tunnel"))) {
                        acts.push(Act::NewTunnel);
                    }
                    if h.tunnels.is_empty() {
                        line(ui, |ui| {
                            let sec = ui.color(Token::TextSecondary);
                            kit::wrap_text(ui, "Reach a database or a dashboard on this server as if it ran on this computer.", 13.5, sec);
                        });
                    }
                    for t in &h.tunnels {
                        line(ui, |ui| {
                            let remote = if t.remote_host == "localhost" { t.remote_port.to_string() } else { format!("{}:{}", t.remote_host, t.remote_port) };
                            two_lines(ui, &t.name, &format!("localhost:{} → {remote}", t.local_port), true);
                            let on = open_tunnels.contains(&t.id);
                            if on && kit::icon_button(ui, ("tunnel-copy", t.id), "copy", "Copy the local address") {
                                acts.push(Act::CopyText(format!("localhost:{}", t.local_port)));
                            }
                            if !on && kit::icon_button(ui, ("tunnel-rm", t.id), "trash-2", "Remove") {
                                acts.push(Act::RemoveTunnel(t.id));
                            }
                            let mut want = on;
                            ui.scope(("tunnel", t.id), |ui| {
                                if ui.switch("", &mut want).changed() {
                                    acts.push(Act::Tunnel(t.id, want));
                                }
                            });
                        });
                    }
                    ui.row().height(14.0).show(|_| {});
                    if section(ui, "Saved commands", Some(("command-new", "Add a command"))) {
                        acts.push(Act::NewCommand);
                    }
                    if h.commands.is_empty() {
                        line(ui, |ui| {
                            let sec = ui.color(Token::TextSecondary);
                            kit::wrap_text(ui, "Keep what you always type there, and run it with one click.", 13.5, sec);
                        });
                    }
                    for (i, c) in h.commands.iter().enumerate() {
                        line(ui, |ui| {
                            let fg = ui.color(Token::Foreground);
                            ui.column().fill_width().show(|ui| kit::code(ui, c.clone(), 13.0, fg));
                            if kit::icon_button(ui, ("command-rm", i), "trash-2", "Remove") {
                                acts.push(Act::RemoveCommand(i));
                            }
                            if kit::icon_button(ui, ("command-run", i), "play", &format!("Run in {}", terminal.name())) {
                                acts.push(Act::RunCommand(i));
                            }
                        });
                    }
                };
                let right = |ui: &mut Ui, acts: &mut Vec<Act>| {
                    section(ui, "Sign-in", None);
                    let key = h.key_id.and_then(|id| o.vault.ssh_key(id));
                    line(ui, |ui| {
                        let sec = ui.color(Token::TextSecondary);
                        ui.icon_leaf(if key.is_some() { "fingerprint" } else { "key-round" }, 19.0, sec);
                        match key {
                            Some(k) => {
                                let how = match (o.agent_socket.is_some(), k.agent) {
                                    (false, _) => "The SSH agent is off",
                                    (_, AgentRule::Ask) => "Asks you once per app, until you lock",
                                    (_, AgentRule::Each) => "Asks you every time",
                                    (_, AgentRule::Always) => "Used without asking while unlocked",
                                    (_, AgentRule::Off) => "Kept out of the SSH agent",
                                };
                                two_lines(ui, &k.name, how, false);
                                if kit::icon_button(ui, "host-key", "chevron-right", "Open the key") {
                                    acts.push(Act::GoKey(k.id));
                                }
                            }
                            None => match &h.identity_file {
                                Some(f) => two_lines(ui, "Key file", f, true),
                                None => two_lines(ui, "ssh’s own keys", "Edit to use one from the vault", false),
                            },
                        }
                    });
                    if let Some(e) = h.login_id.and_then(|id| o.vault.entry(id)) {
                        line(ui, |ui| {
                            let sec = ui.color(Token::TextSecondary);
                            ui.icon_leaf("lock", 18.0, sec);
                            two_lines(ui, "sudo password", &format!("From the login “{}”", e.title), false);
                            let done = kit::is_copied(ui, o.hosts.copied, "sudo");
                            if kit::icon_button(ui, "host-sudo", if done { "check" } else { "copy" }, "Copy") {
                                acts.push(Act::CopySudo);
                            }
                        });
                    }
                    if !h.options.is_empty() {
                        ui.row().height(14.0).show(|_| {});
                        section(ui, "SSH options", None);
                        for (k, v) in &h.options {
                            line(ui, |ui| two_lines(ui, k, v, true));
                        }
                    }
                };
                if narrow || w < 640.0 {
                    left(ui, acts);
                    ui.row().height(18.0).show(|_| {});
                    right(ui, acts);
                } else {
                    ui.row().fill_width().gap(44).show(|ui| {
                        ui.column().width(((w - side * 2.0 - 44.0) * 0.57).round()).show(|ui| left(ui, acts));
                        ui.column().fill_width().show(|ui| right(ui, acts));
                    });
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(alias: &str, jump: &str, tag: &str) -> SshHost {
        SshHost { alias: alias.into(), jump_host: jump.into(), tags: if tag.is_empty() { vec![] } else { vec![tag.into()] }, ..SshHost::default() }
    }

    #[test]
    fn routes_follow_jumps_and_stop_at_loops() {
        let v = Vault { ssh_hosts: vec![h("a", "", ""), h("b", "a", ""), h("c", "b", ""), h("x", "y", ""), h("y", "x", ""), h("z", "gone", "")], ..Vault::default() };
        let r = |a: &str| route(&v, v.ssh_hosts.iter().find(|h| h.alias == a).unwrap()).iter().map(|h| h.alias.clone()).collect::<Vec<_>>();
        assert_eq!(r("c"), ["a", "b", "c"]);
        assert_eq!(r("x"), ["y", "x"]);
        assert_eq!(r("z"), ["z"]);
    }

    #[test]
    fn groups_put_jump_hosts_first_and_ungrouped_last() {
        let v = Vault { ssh_hosts: vec![h("db", "gate", "prod"), h("api", "gate", "prod"), h("misc", "", ""), h("gate", "", "prod"), h("nas", "", "home")], ..Vault::default() };
        let g = groups(v.ssh_hosts.iter(), &v);
        let names: Vec<(String, Vec<&str>)> = g.iter().map(|(n, l)| (n.clone(), l.iter().map(|h| h.alias.as_str()).collect())).collect();
        assert_eq!(names, [("home".into(), vec!["nas"]), ("prod".into(), vec!["gate", "api", "db"]), (String::new(), vec!["misc"])]);
    }
}
