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
                let x = r.min.x - 8.0;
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
    tags.truncate(6);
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
    ui.column().width(width).fill_height().pad(Sides { left: 8.0, right: 8.0, top: 12.0, bottom: 10.0 }).gap(1).show(|ui| {
        for s in Section::ALL {
            let hint = format!("{}{}", cmd(), s.shortcut());
            if nav_row(ui, s.slug(), s.icon(), s.name(), &hint, s == section, rail, false) {
                go = Some(s);
            }
        }
        if !rail && section == Section::SshHosts && !host_tags.is_empty() {
            kit::group_label(ui, "Tags");
            for (t, n) in &host_tags {
                let on = sel_host_tag.as_deref() == Some(t.as_str());
                if nav_row(ui, &format!("host-tag/{t}"), "", &format!("#{t}"), &n.to_string(), on, false, true) {
                    pick_host_tag = Some(if on { None } else { Some(t.clone()) });
                }
            }
        }
        if rail || section != Section::Passwords {
            return;
        }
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

/// The bottom bar: vault state on the left, clipboard and auto-lock countdowns on the right.
pub fn status_bar(ui: &mut Ui, app: &mut App) {
    let line = ui.color(Token::BorderSubtle);
    let muted = ui.color(Token::TextMuted);
    let ok = ui.color(Token::Success);
    let bad = ui.color(Token::Danger);
    let core = kit::core(ui);
    let Some(o) = app.open() else { return };
    let left = format!(
        "{} · {} items · {}",
        app.file.path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        o.vault.entries.len() + o.vault.ssh_keys.len() + o.vault.ssh_hosts.len(),
        match &o.save_error {
            Some(e) => format!("not saved: {e}"),
            None => format!("saved {}", ago(o.saved_at)),
        }
    );
    let save_failed = o.save_error.is_some();
    let ssh_pending = o.hosts.pending.total();
    let next_backup = app.next_backup_at();
    let update_ver = match &app.updater.status {
        crate::update::Status::Available(r) if !app.updater.dialog => Some(r.version.clone()),
        _ => None,
    };
    let clip = app.clip.status();
    let lock_in = app.lock_in();
    ui.begin(
        Style {
            dir: Dir::Row,
            width: Size::FILL,
            height: Size::Fixed(28.0),
            pad: Sides::xy(14.0, 0.0),
            gap: 18.0,
            align: Align::Center,
            ..Style::default()
        },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line))),
    );
    kit::mono(ui, "●", 10.0, if save_failed { bad } else { ok });
    kit::mono(ui, left, 11.0, if save_failed { bad } else { muted });
    if app.demo {
        kit::mono(ui, "demo vault", 11.0, core);
    }
    ui.spacer();
    if let Some(v) = update_ver
        && kit::key_chip(ui, "", &format!("Wardlight {v} available · update"), true)
    {
        app.updater.dialog = true;
    }
    if ssh_pending > 0 {
        kit::mono(ui, format!("~/.ssh/config: {ssh_pending} pending"), 11.0, core);
    }
    if let Some(t) = next_backup {
        let label = if t <= wardlight_vault::time::now_ms() { "backing up".to_owned() } else { format!("next backup {}", super::backups::when(t)) };
        kit::mono(ui, label, 11.0, muted);
    }
    if let Some(c) = clip {
        let fg = ui.color(Token::TextSecondary);
        kit::mono(ui, format!("{} on clipboard", c.what), 11.0, fg);
        let track = ui.color(Token::Track);
        let frac = c.remaining;
        ui.leaf(
            Style::default(),
            vec2(72.0, 8.0),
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
        kit::mono(ui, format!("auto-lock {}:{:02}", s / 60, s % 60), 11.0, muted);
        ui.request_repaint_after(1.0);
    }
    ui.end();
}
