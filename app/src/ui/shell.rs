//! Sidebar and status bar.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Align, Color, Ease, Rect, Sides, TextRole, Token, Ui, vec2};

use super::{Fit, kit};
use crate::state::{App, Section};

fn cmd() -> &'static str {
    if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" }
}

/// One navigation row: a 3-px accent bar when selected, icon, label, hint.
#[allow(clippy::too_many_arguments)]
fn nav_row(ui: &mut Ui, key: &str, icon: &str, label: &str, hint: &str, selected: bool, rail: bool, mono_label: bool) -> bool {
    let id = ui.make_id(("nav", key));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.18, Ease::Out);
    let sel = ui.fade(id, 1, selected, 0.16, 0.16, Ease::Out);
    let bar = ui.spring(id, 2, if selected { 18.0 } else { 0.0 }, ui.motion().snappy);
    let acc = ui.color(Token::Accent);
    let hov = ui.color(Token::Hover);
    let height = if mono_label { 28.0 } else { 32.0 };
    ui.begin(
        Style {
            dir: Dir::Row,
            width: if rail { Size::Fixed(44.0) } else { Size::FILL },
            height: Size::Fixed(height),
            pad: Sides::xy(10.0, 0.0),
            gap: 10.0,
            align: Align::Center,
            ..Style::default()
        },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| {
            cx.painter.rrect(r, Corners::all(8.0), Color::TRANSPARENT.mix(hov, hover * (1.0 - sel)), 0.0, Color::TRANSPARENT);
            if bar > 0.5 {
                let x = if rail { r.min.x - 6.0 } else { r.min.x - 8.0 };
                let y = r.center().y - bar / 2.0;
                cx.painter.rrect(
                    Rect { min: vec2(x, y), max: vec2(x + 3.0, y + bar) },
                    Corners([0.0, 3.0, 3.0, 0.0]),
                    acc,
                    0.0,
                    Color::TRANSPARENT,
                );
            }
        })),
    );
    let fg = ui.color(Token::TextSecondary).mix(ui.color(Token::Foreground), sel.max(hover));
    if !icon.is_empty() {
        let ic = ui.color(Token::TextMuted).mix(acc, sel);
        ui.icon_leaf(icon, 16.0, ic);
    }
    if !rail {
        if mono_label {
            let mut st = ui.text_style(TextRole::Mono);
            st.size = 12.0;
            st.line_height = 16.0;
            ui.text_leaf(label.to_owned(), st, fg, false, true, Style { width: Size::FILL, ..Style::default() });
        } else {
            let st = ui.text_style(TextRole::BodyStrong);
            ui.text_leaf(label.to_owned(), st, fg, false, true, Style { width: Size::FILL, ..Style::default() });
        }
        if !hint.is_empty() {
            let c = ui.color(Token::TextMuted);
            kit::mono(ui, hint, 10.5, c);
        }
    }
    ui.end();
    ix.clicked
}

pub fn sidebar(ui: &mut Ui, app: &mut App, fit: Fit) {
    if fit == Fit::Narrow {
        return;
    }
    let rail = fit == Fit::Medium;
    let Some(o) = app.open() else { return };
    let section = o.section;
    let counts = |s: Section| match s {
        Section::Passwords => o.vault.entries.len(),
        Section::SshKeys => o.vault.ssh_keys.len(),
        Section::SshHosts => o.vault.ssh_hosts.len(),
        _ => 0,
    };
    let _ = counts;
    let folders: Vec<(String, usize)> = o
        .vault
        .all_folders()
        .into_iter()
        .map(|f| {
            let n = o.vault.entries.iter().filter(|e| e.folder.as_deref() == Some(f.as_str())).count();
            (f, n)
        })
        .collect();
    let mut tags: Vec<(String, usize)> =
        o.vault.entries.iter().flat_map(|e| e.tags.iter().cloned()).fold(Vec::new(), |mut acc: Vec<(String, usize)>, t| {
            match acc.iter_mut().find(|(n, _)| *n == t) {
                Some(x) => x.1 += 1,
                None => acc.push((t, 1)),
            }
            acc
        });
    tags.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let (sel_folder, sel_tag) = (o.pw.folder.clone(), o.pw.tag.clone());
    let mut host_tags: Vec<(String, usize)> = Vec::new();
    for t in o.vault.ssh_hosts.iter().flat_map(|h| h.tags.iter()) {
        match host_tags.iter_mut().find(|(n, _)| n == t) {
            Some(x) => x.1 += 1,
            None => host_tags.push((t.clone(), 1)),
        }
    }
    host_tags.sort_by(|a, b| a.0.cmp(&b.0));
    let sel_host_tag = o.hosts.tag.clone();
    let mut pick_host_tag: Option<Option<String>> = None;

    let width = if rail { 60.0 } else { 212.0 };
    let mut go: Option<Section> = None;
    let mut pick_folder: Option<Option<String>> = None;
    let mut pick_tag: Option<Option<String>> = None;
    ui.column().width(width).fill_height().pad(Sides { left: if rail { 6.0 } else { 8.0 }, right: if rail { 6.0 } else { 8.0 }, top: 12.0, bottom: 10.0 }).gap(1).show(|ui| {
        for s in Section::ALL {
            let hint = format!("{}{}", cmd(), s.shortcut());
            if nav_row(ui, s.slug(), s.icon(), s.name(), &hint, s == section, rail, false) {
                go = Some(s);
            }
        }
        if rail {
            return;
        }
        let has_sub = (section == Section::SshHosts && !host_tags.is_empty())
            || (section == Section::Passwords && (!folders.is_empty() || !tags.is_empty()));
        if !has_sub {
            return;
        }
        ui.scroll("sidebar-sub").show(|ui| {
            ui.column().fill_width().gap(1).show(|ui| {
                if section == Section::SshHosts && !host_tags.is_empty() {
                    kit::group_label(ui, "Tags");
                    for (t, n) in &host_tags {
                        let on = sel_host_tag.as_deref() == Some(t.as_str());
                        if nav_row(ui, &format!("host-tag/{t}"), "", &format!("#{t}"), &n.to_string(), on, false, true) {
                            pick_host_tag = Some(if on { None } else { Some(t.clone()) });
                        }
                    }
                }
                if section == Section::Passwords {
                    if !folders.is_empty() {
                        kit::group_label(ui, "Folders");
                        for (f, n) in &folders {
                            let on = sel_folder.as_deref() == Some(f.as_str());
                            if nav_row(ui, &format!("folder/{f}"), "", &format!("{f}/"), &n.to_string(), on, false, true) {
                                pick_folder = Some(if on { None } else { Some(f.clone()) });
                            }
                        }
                    }
                    if !tags.is_empty() {
                        kit::group_label(ui, "Tags");
                        for (t, n) in &tags {
                            let on = sel_tag.as_deref() == Some(t.as_str());
                            if nav_row(ui, &format!("tag/{t}"), "", &format!("#{t}"), &n.to_string(), on, false, true) {
                                pick_tag = Some(if on { None } else { Some(t.clone()) });
                            }
                        }
                    }
                }
            });
        });
    });
    if let Some(o) = app.open_mut() {
        if let Some(s) = go {
            o.section = s;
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
}

fn ago(ms: i64) -> String {
    let s = (wardlight_vault::time::now_ms() - ms).max(0) / 1000;
    match s {
        0..=9 => "just now".into(),
        10..=59 => format!("{s}s ago"),
        60..=3599 => format!("{}m ago", s / 60),
        _ => format!("{}h ago", s / 3600),
    }
}

/// Compact bottom section bar when the sidebar hides on narrow windows.
pub fn narrow_nav(ui: &mut Ui, app: &mut App, fit: Fit) {
    if fit != Fit::Narrow {
        return;
    }
    let Some(section) = app.open().map(|o| o.section) else { return };
    let line = ui.color(Token::BorderSubtle);
    let acc = ui.color(Token::Accent);
    let mut go = None;
    ui.begin(
        Style {
            dir: Dir::Row,
            width: Size::FILL,
            height: Size::Fixed(46.0),
            pad: Sides::xy(6.0, 4.0),
            gap: 2.0,
            align: Align::Center,
            ..Style::default()
        },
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
        let hov = ui.color(Token::Hover);
        let sel_bg = acc.with_alpha(0.12);
        let short = match s {
            Section::Passwords => "Logins",
            Section::SshKeys => "Keys",
            Section::SshHosts => "Hosts",
            Section::Backups => "Backups",
            Section::Settings => "Settings",
        };
        ui.begin(
            Style {
                dir: Dir::Column,
                width: Size::FILL,
                height: Size::FILL,
                gap: 2.0,
                align: Align::Center,
                justify: lumen_gpui::lumen_core::Justify::Center,
                ..Style::default()
            },
            Some(id),
            Sense::CLICK,
            CursorIcon::Pointer,
            false,
            Some(Box::new(move |cx, r| {
                let fill = if on { sel_bg } else { Color::TRANSPARENT.mix(hov, hover) };
                cx.painter.rrect(r, Corners::all(8.0), fill, 0.0, Color::TRANSPARENT);
            })),
        );
        let ic = if on { acc } else { ui.color(Token::TextMuted) };
        let fg = if on { ui.color(Token::Foreground) } else { ui.color(Token::TextMuted) };
        ui.icon_leaf(s.icon(), 15.0, ic);
        kit::mono(ui, short, 9.5, fg);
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
    }
}

/// The bottom bar: vault state on the left, clipboard and auto-lock countdowns on the right.
pub fn status_bar(ui: &mut Ui, app: &mut App, fit: Fit) {
    let line = ui.color(Token::BorderSubtle);
    let muted = ui.color(Token::TextMuted);
    let ok = ui.color(Token::Success);
    let bad = ui.color(Token::Danger);
    let core = kit::core(ui);
    let Some(o) = app.open() else { return };
    let narrow = fit == Fit::Narrow;
    let total_items = o.vault.entries.len() + o.vault.ssh_keys.len() + o.vault.ssh_hosts.len();
    let left = if narrow {
        match &o.save_error {
            Some(_) => "save failed".into(),
            None => format!("{total_items} items"),
        }
    } else {
        format!(
            "{} · {total_items} items · {}",
            app.file.path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            match &o.save_error {
                Some(e) => format!("not saved: {e}"),
                None => format!("saved {}", ago(o.saved_at)),
            }
        )
    };
    let save_failed = o.save_error.is_some();
    let ssh_pending = o.hosts.pending.total();
    let next_backup = app.next_backup_at();
    let update_ver = match &app.updater.status {
        crate::update::Status::Available(r) if !app.updater.dialog => Some(r.version.clone()),
        _ => None,
    };
    let clip = app.clip.status();
    let lock_in = app.lock_in();
    let mut open_ssh_write = false;
    ui.begin(
        Style {
            dir: Dir::Row,
            width: Size::FILL,
            height: Size::Fixed(28.0),
            pad: Sides::xy(12.0, 0.0),
            gap: if narrow { 10.0 } else { 14.0 },
            align: Align::Center,
            ..Style::default()
        },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line))),
    );
    kit::status_dot(ui, if save_failed { bad } else { ok });
    kit::mono(ui, left, 11.0, if save_failed { bad } else { muted });
    if app.demo && !narrow {
        kit::mono(ui, "demo vault", 11.0, core);
    }
    ui.spacer();
    if let Some(v) = update_ver
        && kit::key_chip(ui, "", &format!("Wardlight {v} available · update"), true)
    {
        app.updater.dialog = true;
    }
    if ssh_pending > 0 && !narrow {
        let id = ui.make_id("status-ssh-pending");
        let ix = ui.interact(id, Sense::CLICK, false);
        let hover = ui.fade(id, 0, ix.hovered, 0.08, 0.16, Ease::Out);
        let hov = ui.color(Token::Hover);
        ui.begin(
            Style { dir: Dir::Row, height: Size::Fixed(20.0), pad: Sides::xy(6.0, 0.0), align: Align::Center, ..Style::default() },
            Some(id),
            Sense::CLICK,
            CursorIcon::Pointer,
            false,
            Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(4.0), Color::TRANSPARENT.mix(hov, hover), 0.0, Color::TRANSPARENT))),
        );
        kit::mono(ui, format!("~/.ssh/config: {ssh_pending} pending"), 11.0, core);
        ui.end();
        if ix.clicked {
            open_ssh_write = true;
        }
    }
    if !narrow && let Some(t) = next_backup {
        let label = if t <= wardlight_vault::time::now_ms() { "backing up".to_owned() } else { format!("next backup {}", super::backups::when(t)) };
        kit::mono(ui, label, 11.0, muted);
    }
    if let Some(c) = clip {
        let fg = ui.color(Token::TextSecondary);
        if !narrow {
            kit::mono(ui, format!("{} on clipboard", c.what), 11.0, fg);
        }
        let track = ui.color(Token::Track);
        let frac = c.remaining;
        ui.leaf(
            Style::default(),
            vec2(if narrow { 48.0 } else { 72.0 }, 8.0),
            None,
            Sense::NONE,
            CursorIcon::Default,
            Some(Box::new(move |cx, r| {
                cx.painter.rect(r, track);
                let w = (r.width() * frac).round();
                kit::dither(cx.painter, Rect { min: r.min, max: vec2(r.min.x + w, r.max.y) }, core);
            })),
        );
        kit::mono(ui, format!("{}s", c.secs_left), 11.0, fg);
        ui.request_repaint_after(0.25);
    }
    if let Some(d) = lock_in {
        let s = d.as_secs();
        let label = if s < 60 {
            format!("auto-lock 0:{s:02}")
        } else {
            let mins = s.div_ceil(60);
            format!("auto-lock {mins}m")
        };
        kit::mono(ui, label, 11.0, muted);
        // Tick per second only in the final minute; otherwise once per minute to keep idle CPU near zero.
        ui.request_repaint_after(if s < 60 { 1.0 } else { (s % 60).max(1) as f64 });
    }
    ui.end();
    if open_ssh_write && let Some(o) = app.open_mut() {
        o.section = Section::SshHosts;
        o.hosts.auto_write = true;
    }
}
