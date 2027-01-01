//! The sidebar, and what floats over every screen: the clipboard countdown.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::theme::Elevation;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Align, Color, Ease, Justify, Mode, Rect, Sides, TextRole, Token, Ui, vec2};

use super::{Fit, kit};
use crate::state::{App, Section};

/// One navigation row: icon, label, and a number on the right.
#[allow(clippy::too_many_arguments)]
fn nav_row(ui: &mut Ui, key: &str, icon: &str, label: &str, right: &str, alert: bool, selected: bool, rail: bool) -> bool {
    let id = ui.make_id(("nav", key));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.18, Ease::Out);
    let sel = ui.fade(id, 1, selected, 0.14, 0.14, Ease::Out);
    let ink = ui.color(Token::TextSecondary);
    let sub = icon.is_empty();
    ui.begin(
        Style {
            dir: Dir::Row,
            width: if rail { Size::Fixed(40.0) } else { Size::FILL },
            height: Size::Fixed(if sub { 30.0 } else { 34.0 }),
            pad: Sides::xy(if rail { 0.0 } else { 10.0 }, 0.0),
            gap: 10.0,
            align: Align::Center,
            justify: if rail { Justify::Center } else { Justify::Start },
            ..Style::default()
        },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| {
            let fill = Color::TRANSPARENT.mix(ink.with_alpha(0.07), hover).mix(ink.with_alpha(0.16), sel);
            cx.painter.rrect(r, Corners::all(9.0), fill, 0.0, Color::TRANSPARENT);
        })),
    );
    let (fg, muted) = (ui.color(Token::Foreground), ui.color(Token::TextMuted));
    if !sub {
        ui.icon_leaf(icon, 17.0, muted.mix(fg, sel));
    }
    if !rail {
        let mut st = ui.text_style(if sub { TextRole::Body } else { TextRole::BodyStrong });
        st.size = 14.0;
        st.line_height = 18.0;
        ui.text_leaf(label.to_owned(), st, ink.mix(fg, sel.max(hover * 0.6)), false, true, Style { width: Size::FILL, ..Style::default() });
        if !right.is_empty() {
            let c = if alert { kit::lit_text(ui) } else { muted };
            kit::text(ui, right, if alert { TextRole::BodyStrong } else { TextRole::Body }, Some(13.0), c);
        }
    }
    ui.end();
    ix.clicked
}

/// The search field's look-alike that opens the palette.
fn find(ui: &mut Ui, rail: bool) -> bool {
    let id = ui.make_id("nav-search");
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.18, Ease::Out);
    let ink = ui.color(Token::TextSecondary);
    let muted = ui.color(Token::TextMuted);
    ui.begin(
        Style {
            dir: Dir::Row,
            width: if rail { Size::Fixed(40.0) } else { Size::FILL },
            height: Size::Fixed(34.0),
            pad: Sides::xy(if rail { 0.0 } else { 10.0 }, 0.0),
            gap: 10.0,
            align: Align::Center,
            justify: if rail { Justify::Center } else { Justify::Start },
            ..Style::default()
        },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(9.0), ink.with_alpha(0.07 + 0.05 * hover), 0.0, Color::TRANSPARENT))),
    );
    ui.icon_leaf("search", 15.0, ink);
    if !rail {
        kit::text(ui, "Search", TextRole::Body, Some(14.0), ink);
        ui.spacer();
        kit::small(ui, kit::cmd("K"), 12.5, muted);
    }
    ui.end();
    ix.clicked
}

pub fn sidebar(ui: &mut Ui, app: &mut App, fit: Fit) {
    if fit == Fit::Narrow {
        return;
    }
    let rail = fit == Fit::Medium;
    let fix = app.health_count();
    let update = match &app.updater.status {
        crate::update::Status::Available(r) if !app.updater.dialog => Some(r.version.clone()),
        _ => None,
    };
    let lock_in = app.lock_in();
    let auto = app.settings.auto_lock_min;
    let demo = app.demo;
    let Some(o) = app.open() else { return };
    let section = o.section;
    let folders: Vec<(String, usize)> = o
        .vault
        .all_folders()
        .into_iter()
        .map(|f| (f.clone(), o.vault.entries.iter().filter(|e| e.folder.as_deref() == Some(f.as_str())).count()))
        .collect();
    let count = |tags: &mut dyn Iterator<Item = &String>| {
        let mut v: Vec<(String, usize)> = Vec::new();
        for t in tags {
            match v.iter_mut().find(|(n, _)| n == t) {
                Some(x) => x.1 += 1,
                None => v.push((t.clone(), 1)),
            }
        }
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v
    };
    let tags = count(&mut o.vault.entries.iter().flat_map(|e| e.tags.iter()));
    let host_tags = count(&mut o.vault.ssh_hosts.iter().flat_map(|h| h.tags.iter()));
    let (sel_folder, sel_tag, sel_host_tag) = (o.pw.folder.clone(), o.pw.tag.clone(), o.hosts.tag.clone());
    let save_error = o.save_error.clone();
    let n = |s: Section| match s {
        Section::Passwords => o.vault.entries.len(),
        Section::SshHosts => o.vault.ssh_hosts.len(),
        Section::SshKeys => o.vault.ssh_keys.len(),
        _ => 0,
    };
    let counts: Vec<(Section, usize)> = Section::NAV.iter().map(|s| (*s, n(*s))).collect();

    let mut go: Option<Section> = None;
    let (mut palette, mut lock, mut open_update, mut show_fix) = (false, false, false, false);
    let mut pick_folder: Option<Option<String>> = None;
    let mut pick_tag: Option<Option<String>> = None;
    let mut pick_host_tag: Option<Option<String>> = None;
    // Room for the window's own buttons.
    let top = if app.mac_chrome { 50.0 } else { 14.0 };
    let pad = if rail { Sides { left: 26.0, right: 26.0, top, bottom: 14.0 } } else { Sides { left: 12.0, right: 12.0, top, bottom: 12.0 } };
    ui.column().width(fit.sidebar()).fill_height().pad(pad).gap(1).show(|ui| {
        palette = find(ui, rail);
        ui.row().height(12.0).show(|_| {});
        for (s, n) in &counts {
            let right = if *n > 0 { n.to_string() } else { String::new() };
            if nav_row(ui, s.slug(), s.icon(), s.name(), &right, false, *s == section, rail) {
                go = Some(*s);
            }
        }
        if fix > 0 && nav_row(ui, "health", "activity", "Health", &format!("{fix} to fix"), true, false, rail) {
            show_fix = true;
        }
        ui.column().fill().show(|ui| {
            if rail {
                return;
            }
            ui.scroll("sidebar-sub").show(|ui| {
                ui.column().fill_width().gap(1).show(|ui| {
                    let group = |ui: &mut Ui, title: &str, kind: &str, items: &[(String, usize)], sel: &Option<String>, pick: &mut Option<Option<String>>| {
                        if items.is_empty() {
                            return;
                        }
                        kit::group_label(ui, title);
                        for (t, n) in items {
                            let on = sel.as_deref() == Some(t.as_str());
                            if nav_row(ui, &format!("{kind}/{t}"), "", &kit::capital(t), &n.to_string(), false, on, false) {
                                *pick = Some(if on { None } else { Some(t.clone()) });
                            }
                        }
                    };
                    match section {
                        Section::SshHosts => group(ui, "Groups", "host-tag", &host_tags, &sel_host_tag, &mut pick_host_tag),
                        Section::Passwords => {
                            group(ui, "Folders", "folder", &folders, &sel_folder, &mut pick_folder);
                            group(ui, "Tags", "tag", &tags, &sel_tag, &mut pick_tag);
                        }
                        _ => {}
                    }
                });
            });
        });
        if let Some(e) = &save_error
            && !rail
        {
            kit::note(ui, "triangle-alert", format!("Not saved: {e}"), true);
        }
        if let Some(v) = &update {
            if rail {
                open_update = kit::icon_button(ui, "update", "download", &format!("Wardlight {v} is out"));
            } else if nav_row(ui, "update", "download", "Update", v, true, false, false) {
                open_update = true;
            }
        }
        if rail {
            lock = lock_ring(ui, lock_in.map(|d| d.as_secs_f32() / (auto.max(1) * 60) as f32));
            if kit::icon_button(ui, "settings", "sliders-horizontal", "Settings") {
                go = Some(Section::Settings);
            }
            return;
        }
        ui.row().fill_width().gap(10).pad(Sides { left: 4.0, right: 0.0, top: 8.0, bottom: 0.0 }).align(Align::Center).show(|ui| {
            lock = lock_ring(ui, lock_in.map(|d| d.as_secs_f32() / (auto.max(1) * 60) as f32));
            let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
            ui.column().fill_width().show(|ui| {
                kit::text(ui, if demo { "Demo vault" } else { "Unlocked" }, TextRole::BodyStrong, Some(13.0), fg);
                let left = match lock_in.map(|d| d.as_secs()) {
                    None => "Stays open".to_owned(),
                    Some(s) if s < 60 => format!("Locks in {s} s"),
                    Some(s) => format!("Locks in {} min", s.div_ceil(60)),
                };
                kit::small(ui, left, 12.5, sec);
            });
            if kit::icon_button(ui, "settings", "sliders-horizontal", "Settings") {
                go = Some(Section::Settings);
            }
        });
    });
    if let Some(d) = lock_in {
        // By the second in the last minute, by the minute before.
        let s = d.as_secs();
        ui.request_repaint_after(if s < 60 { 1.0 } else { (s % 60).max(1) as f64 });
    }
    if palette {
        app.palette = true;
    }
    if open_update {
        app.updater.dialog = true;
    }
    if lock {
        app.lock();
        return;
    }
    let Some(o) = app.open_mut() else { return };
    if let Some(s) = go {
        // Servers again, from a server: back to the map.
        if s == Section::SshHosts && o.section == Section::SshHosts {
            o.hosts.map = true;
        }
        o.section = s;
    }
    if show_fix {
        o.section = Section::Passwords;
        o.pw.filter = 3;
        o.pw.folder = None;
        o.pw.tag = None;
    }
    if let Some(f) = pick_folder {
        o.pw.folder = f;
        o.pw.tag = None;
    }
    if let Some(t) = pick_tag {
        o.pw.tag = t;
        o.pw.folder = None;
    }
    if let Some(t) = pick_host_tag {
        o.hosts.tag = t;
        o.hosts.shown_at = 0.0;
    }
}

/// The ward in the corner: its ticks are the time left. Click to lock.
fn lock_ring(ui: &mut Ui, left: Option<f32>) -> bool {
    let id = ui.make_id("lock-ring");
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.18, Ease::Out);
    let track = ui.color(Token::Border);
    let (light, ink) = (kit::core(ui), ui.color(Token::TextSecondary).mix(ui.color(Token::Foreground), hover));
    let lit = (left.unwrap_or(1.0) * 30.0).ceil();
    ui.leaf(
        Style::default(),
        vec2(38.0, 38.0),
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        Some(Box::new(move |cx, r| {
            let c = r.center();
            for i in 0..30 {
                let a = i as f32 / 30.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let d = vec2(a.cos(), a.sin());
                cx.painter.polyline(&[c + d * 13.5, c + d * 17.5], 1.7, if (i as f32) < lit { light } else { track });
            }
            kit::paint_mark(cx.painter, c, 18.0 / 64.0, ink, light, 1.0);
        })),
    );
    kit::tip(ui, id, "Lock now", Some(kit::cmd("L")));
    ix.clicked
}

/// Compact bottom section bar when the sidebar hides on narrow windows.
pub fn narrow_nav(ui: &mut Ui, app: &mut App, fit: Fit) {
    if fit != Fit::Narrow {
        return;
    }
    let Some(section) = app.open().map(|o| o.section) else { return };
    let line = ui.color(Token::BorderSubtle);
    let mut go = None;
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, height: Size::Fixed(54.0), pad: Sides::xy(8.0, 5.0), gap: 2.0, align: Align::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line))),
    );
    for s in Section::ALL {
        let on = s == section;
        let id = ui.make_id(("narrow-nav", s.slug()));
        let ix = ui.interact(id, Sense::CLICK, false);
        let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.18, Ease::Out);
        let ink = ui.color(Token::TextSecondary);
        ui.begin(
            Style { dir: Dir::Column, width: Size::FILL, height: Size::FILL, gap: 2.0, align: Align::Center, justify: Justify::Center, ..Style::default() },
            Some(id),
            Sense::CLICK,
            CursorIcon::Pointer,
            false,
            Some(Box::new(move |cx, r| {
                cx.painter.rrect(r, Corners::all(9.0), ink.with_alpha(if on { 0.16 } else { 0.07 * hover }), 0.0, Color::TRANSPARENT);
            })),
        );
        let fg = if on { ui.color(Token::Foreground) } else { ui.color(Token::TextMuted) };
        ui.icon_leaf(s.icon(), 17.0, fg);
        kit::text(ui, if s == Section::SshKeys { "Keys" } else { s.name() }, TextRole::Body, Some(11.5), fg);
        ui.end();
        if ix.clicked {
            go = Some(s);
        }
    }
    ui.end();
    if let (Some(s), Some(o)) = (go, app.open_mut()) {
        o.section = s;
        o.pw.detail = false;
        o.keys.detail = false;
        o.hosts.detail = false;
        o.hosts.map = false;
    }
}

/// "Password copied", with a ring that runs out when the clipboard clears.
pub fn clipboard(ui: &mut Ui, app: &App) {
    let Some(c) = app.clip.status() else { return };
    ui.request_repaint_after(0.5);
    let screen = ui.screen_size();
    let (w, h) = (286.0, 60.0);
    let bottom = if app.narrow { 78.0 } else { 24.0 };
    let at = Rect::from_xywh(screen.x - w - 24.0, screen.y - h - bottom, w, h);
    let (fill, line) = (ui.color(Token::InverseSurface), ui.color(Token::Border));
    let (fg, sub) = (ui.color(Token::InverseForeground), ui.color(Token::InverseForeground).with_alpha(0.72));
    let shadow = Elevation::Level3.shadows(if ui.mode() == Mode::Dark { 1.0 } else { 0.0 }, ui.color(Token::ShadowInk));
    let (lit, light, track) = ((c.remaining * 30.0).ceil(), Color::hex(0xFFB547), ui.color(Token::InverseForeground).with_alpha(0.22));
    let title = format!("{} copied", kit::capital(&c.what));
    let text = format!("Cleared from the clipboard in {} s", c.secs_left);
    let mut a = ui.text_style(TextRole::BodyStrong);
    (a.size, a.line_height) = (13.5, 18.0);
    let mut b = ui.text_style(TextRole::Body);
    (b.size, b.line_height) = (12.5, 17.0);
    let paint = move |cx: &mut lumen_gpui::lumen_core::ui::PaintCx, _: Rect| {
        cx.painter.shadows(at, Corners::all(14.0), &shadow);
        cx.painter.rrect(at, Corners::all(14.0), fill, 1.0, line);
        let c = vec2(at.min.x + 30.0, at.center().y);
        for i in 0..30 {
            let t = i as f32 / 30.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let d = vec2(t.cos(), t.sin());
            cx.painter.polyline(&[c + d * 9.5, c + d * 14.0], 1.8, if (i as f32) < lit { light } else { track });
        }
        for (s, st, col, y) in [(&title, &a, fg, 12.0), (&text, &b, sub, 31.0)] {
            let g = cx.galley(s, st);
            cx.painter.text(cx.text, &g, vec2(at.min.x + 56.0, at.min.y + y), col);
        }
    };
    // Above everything on the page.
    ui.leaf(Style::default(), vec2(0.0, 0.0), None, Sense::NONE, CursorIcon::Default, Some(Box::new(move |cx, _| cx.defer(at, Box::new(paint)))));
}
