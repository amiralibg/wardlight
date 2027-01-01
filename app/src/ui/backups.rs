//! Backups: encrypted export, plain export behind a confirm, import from a
//! backup / Bitwarden / CSV with a review step (merge or replace), and
//! scheduled backups with a timeline.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Color, Ease, Justify, Key, Rect, Sides, TextRole, Token, Ui, vec2};
use wardlight_vault::backup::{self, BackupPayload};
use wardlight_vault::import::{self, ColumnMap, FIELDS};
use wardlight_vault::merge::{self, ItemKind, Side};
use wardlight_vault::{KdfParams, Vault, export};
use zeroize::Zeroizing;

use super::keys::tilde;
use super::{Fit, kit};
use crate::state::{App, BackupExport, ImportFlow, ImportSource, ImportStep, Open, PickFor, PickKind, PickRequest, Section, TimelineItem};

const VERSION: &str = env!("CARGO_PKG_VERSION");

enum Act {
    Export,
    SubmitExport,
    Import,
    OpenFile(PathBuf),
    ToggleSchedule,
    ChooseDir,
    SubmitPassword,
    ColumnsDone,
    Confirm,
    CancelImport,
}

/// "today 09:12", "yesterday 09:10", "nov 23 09:11", "2025-11-23".
pub fn when(ms: i64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(t) = Local.timestamp_millis_opt(ms).single() else { return String::new() };
    let now = Local::now();
    let days = now.date_naive().signed_duration_since(t.date_naive()).num_days();
    match days {
        0 => t.format("today %H:%M").to_string(),
        1 => t.format("yesterday %H:%M").to_string(),
        _ if t.year() == now.year() => t.format("%b %-d %H:%M").to_string().to_lowercase(),
        _ => t.format("%Y-%m-%d").to_string(),
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

fn items(v: &Vault) -> usize {
    v.entries.len() + v.ssh_keys.len() + v.ssh_hosts.len()
}

pub fn start_import(app: &mut App) {
    let dir = Some(app.backup_dir()).filter(|d| d.exists());
    app.pick = Some(
        PickRequest::new(PickFor::BackupImport, PickKind::Open, "Import a backup or an export")
            .dir(dir)
            .filter("Backups and exports", &["wardlight", "ward", "json", "csv"]),
    );
    if let Some(o) = app.open_mut() {
        o.section = Section::Backups;
    }
}

pub fn start_export(app: &mut App) {
    if let Some(o) = app.open_mut() {
        o.section = Section::Backups;
        o.backups.export = Some(BackupExport {
            kind: 0,
            password: Zeroizing::default(),
            confirm: Zeroizing::default(),
            plain_ok: false,
            error: None,
            job: None,
            ready: None,
        });
    }
}

/// Reads the scheduled backups in `dir` (newest first) and counts what's in
/// each one that opens with this vault's key.
fn refresh_timeline(o: &mut Open, dir: &Path, now: f64) {
    if o.backups.timeline_read_at.is_some_and(|t| now - t < 10.0) {
        return;
    }
    let files = backup::list_auto_backups(dir).unwrap_or_default();
    let old = std::mem::take(&mut o.backups.timeline);
    o.backups.timeline = files
        .into_iter()
        .rev()
        .map(|path| {
            if let Some(t) = old.iter().find(|t| t.path == path) {
                return TimelineItem { path, at: t.at, items: t.items };
            }
            let bytes = std::fs::read(&path).unwrap_or_default();
            let payload = backup::open_with_session(&bytes, &o.session).ok();
            let at = payload
                .as_ref()
                .map(|p| p.manifest.created_at)
                .filter(|&t| t > 0)
                .or_else(|| {
                    std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64)
                })
                .unwrap_or(0);
            TimelineItem { items: payload.map(|p| items(&p.vault)), path, at }
        })
        .collect();
    o.backups.timeline_read_at = Some(now);
}

/// A rounded dashed drop target. Returns true when clicked.
fn drop_zone(ui: &mut Ui) -> bool {
    let id = ui.make_id("backup-drop");
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.2, Ease::Out);
    let line = ui.color(Token::Border).mix(ui.color(Token::Accent), hover);
    let fill = Color::TRANSPARENT.mix(ui.color(Token::Hover), hover);
    ui.begin(
        Style { width: Size::FILL, pad: Sides::xy(16.0, 22.0), gap: 4.0, align: Align::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| {
            let rad = 10.0;
            cx.painter.rrect(r, Corners::all(rad), fill, 0.0, Color::TRANSPARENT);
            let (dash, gap, w) = (6.0, 4.0, 1.25);
            let mut x = r.min.x + rad;
            let x_end = r.max.x - rad;
            while x < x_end {
                let x1 = (x + dash).min(x_end);
                cx.painter.rect(Rect { min: vec2(x, r.min.y), max: vec2(x1, r.min.y + w) }, line);
                cx.painter.rect(Rect { min: vec2(x, r.max.y - w), max: vec2(x1, r.max.y) }, line);
                x += dash + gap;
            }
            let mut y = r.min.y + rad;
            let y_end = r.max.y - rad;
            while y < y_end {
                let y1 = (y + dash).min(y_end);
                cx.painter.rect(Rect { min: vec2(r.min.x, y), max: vec2(r.min.x + w, y1) }, line);
                cx.painter.rect(Rect { min: vec2(r.max.x - w, y), max: vec2(r.max.x, y1) }, line);
                y += dash + gap;
            }
            // Subtle rounded corner arcs joining the dashed edges.
            let corners = [
                (vec2(r.min.x + rad, r.min.y + rad), std::f32::consts::PI, 1.5 * std::f32::consts::PI),
                (vec2(r.max.x - rad, r.min.y + rad), 1.5 * std::f32::consts::PI, std::f32::consts::TAU),
                (vec2(r.max.x - rad, r.max.y - rad), 0.0, std::f32::consts::FRAC_PI_2),
                (vec2(r.min.x + rad, r.max.y - rad), std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
            ];
            let inset = rad - w * 0.5;
            for (c, a0, a1) in corners {
                let pts: Vec<_> = (0..=6)
                    .map(|i| {
                        let a = a0 + (a1 - a0) * (i as f32 / 6.0);
                        c + vec2(a.cos() * inset, a.sin() * inset)
                    })
                    .collect();
                cx.painter.polyline(&pts, w, line);
            }
        })),
    );
    let (fg, muted) = (ui.color(Token::Foreground), ui.color(Token::TextMuted));
    ui.icon_leaf("file", 20.0, muted);
    kit::text(ui, "Drop a backup here", TextRole::BodyStrong, None, fg);
    kit::small(ui, "A .wardlight backup, Bitwarden .json or .csv", 11.0, muted);
    ui.end();
    ix.clicked
}

fn left(ui: &mut Ui, o: &mut Open, app_settings: &crate::config::BackupSchedule, dir: &Path, fit: Fit, translucent: bool, acts: &mut Vec<Act>) {
    let width = fit.list();
    kit::list_column(ui, width, translucent, |ui| {
        ui.row().fill_width().pad(Sides { left: 10.0, right: 2.0, top: 0.0, bottom: 10.0 }).gap(2).align(Align::Center).show(|ui| {
            let fg = ui.color(Token::Foreground);
            kit::text(ui, "Backups", TextRole::Heading2, Some(20.0), fg);
            ui.spacer();
            if kit::icon_button(ui, "backup-import", "file-down", "Import") {
                acts.push(Act::Import);
            }
            if kit::icon_button(ui, "backup-export", "file-up", "Export") {
                acts.push(Act::Export);
            }
        });
        ui.column().fill_width().pad(Sides::xy(8.0, 0.0)).gap(12).show(|ui| {
            if drop_zone(ui) {
                acts.push(Act::Import);
            }
            let line = ui.color(Token::BorderSubtle);
            ui.begin(
                Style { dir: Dir::Row, width: Size::FILL, pad: Sides::xy(2.0, 12.0), gap: 10.0, align: Align::Center, ..Style::default() },
                None,
                Sense::NONE,
                CursorIcon::Default,
                false,
                Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line))),
            );
            ui.column().fill_width().gap(2).show(|ui| {
                let fg = ui.color(Token::Foreground);
                let every = match app_settings.every_hours {
                    24 => "Daily backup".to_owned(),
                    168 => "Weekly backup".to_owned(),
                    h => format!("Backup every {h} h"),
                };
                kit::text(ui, every, TextRole::BodyStrong, None, fg);
                let dir_id = ui.make_id("backup-dir-inline");
                let dir_ix = ui.interact(dir_id, Sense::CLICK, false);
                let hover = ui.fade(dir_id, 0, dir_ix.hovered, 0.08, 0.16, Ease::Out);
                let muted = ui.color(Token::TextMuted).mix(ui.color(Token::Accent), hover);
                ui.begin(
                    Style { dir: Dir::Row, width: Size::FILL, gap: 4.0, align: Align::Center, ..Style::default() },
                    Some(dir_id),
                    Sense::CLICK,
                    CursorIcon::Pointer,
                    false,
                    None,
                );
                let mut st = ui.text_style(TextRole::Body);
                st.size = 12.5;
                st.line_height = 17.0;
                ui.text_leaf(format!("The last {}, in {}", app_settings.keep, tilde(dir)), st, muted, false, true, Style { width: Size::FILL, ..Style::default() });
                ui.end();
                if dir_ix.clicked {
                    acts.push(Act::ChooseDir);
                }
            });
            let mut on = app_settings.enabled;
            if ui.switch("", &mut on).changed() {
                acts.push(Act::ToggleSchedule);
            }
            ui.end();
            if let Some(e) = &o.backups.auto_error {
                kit::note(ui, "triangle-alert", format!("The last scheduled backup failed: {e}"), true);
            }
        });
        kit::group_label(ui, "Timeline");
        let importing = o.backups.import.as_ref().map(|f| f.path.clone());
        ui.scroll("backup-timeline").show(|ui| {
            ui.column().fill_width().gap(2).show(|ui| {
                if let Some(p) = &importing
                    && !o.backups.timeline.iter().any(|t| &t.path == p)
                {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    timeline_row(ui, &name, "Importing", true);
                }
                if o.backups.timeline.is_empty() {
                    let muted = ui.color(Token::TextMuted);
                    ui.row().pad(Sides::xy(10.0, 6.0)).show(|ui| {
                        kit::wrap_text(ui, if app_settings.enabled { "None yet. The first one runs in a moment." } else { "Turn on scheduled backups to see them here." }, 11.5, muted);
                    });
                }
                for t in &o.backups.timeline {
                    let on = importing.as_ref() == Some(&t.path);
                    let label = when(t.at);
                    let right = if on { "Importing".to_owned() } else { t.items.map(|n| plural(n, "item")).unwrap_or_else(|| "?".into()) };
                    if timeline_row(ui, &label, &right, on) {
                        acts.push(Act::OpenFile(t.path.clone()));
                    }
                }
            });
        });
    });
}

fn timeline_row(ui: &mut Ui, label: &str, right: &str, on: bool) -> bool {
    let id = ui.make_id(("timeline", label));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.2, Ease::Out);
    let sel = ui.color(Token::Accent).with_alpha(0.10);
    let fill = Color::TRANSPARENT.mix(ui.color(Token::Hover), hover).mix(sel, if on { 1.0 } else { 0.0 });
    let (dot, muted) = (ui.color(Token::Accent), ui.color(Token::TextMuted));
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, pad: Sides::xy(10.0, 8.0), gap: 10.0, align: Align::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(8.0), fill, 0.0, Color::TRANSPARENT))),
    );
    ui.leaf(
        Style::default(),
        vec2(8.0, 8.0),
        None,
        Sense::NONE,
        CursorIcon::Default,
        Some(Box::new(move |cx, r| {
            if on {
                cx.painter.circle(r.center(), 4.0, dot, 0.0, Color::TRANSPARENT);
            } else {
                cx.painter.circle(r.center(), 3.25, Color::TRANSPARENT, 1.5, muted);
            }
        })),
    );
    let fg = if on { ui.color(Token::Foreground) } else { ui.color(Token::TextSecondary) };
    let mut st = ui.text_style(TextRole::Body);
    st.size = 13.5;
    st.line_height = 18.0;
    ui.text_leaf(label.to_owned(), st, fg, false, true, Style { width: Size::FILL, ..Style::default() });
    kit::small(ui, right, 12.0, fg);
    ui.end();
    ix.clicked
}

/// The right panel when nothing is being imported.
fn overview(ui: &mut Ui, o: &Open, next: Option<i64>, file: &Path, acts: &mut Vec<Act>, hints: bool) {
    let written_at = o.backups.written_at;
    let kh = |s: &'static str| if hints { s } else { "" };
    kit::panel(ui, |ui| {
        ui.scroll("backup-overview").show(|ui| {
            kit::panel_column(ui, 780.0, Sides { left: 40.0, right: 40.0, top: 28.0, bottom: 28.0 }, |ui| {
                ui.column().fill_width().align(Align::Center).gap(4).pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 20.0 }).show(|ui| {
                    // "Backup written": the ring fills green once, then settles.
                    let t = written_at.map(|w| (ui.time() - w) as f32).filter(|t| *t < 1.8);
                    let fg = ui.color(Token::Foreground);
                    if let Some(t) = t {
                        let p = if ui.reduced_motion() { 1.0 } else { (t / 0.6).min(1.0) };
                        let ok = ui.color(Token::Success);
                        kit::ward(ui, 132.0, p * 30.0, ok, 1.0, kit::WardCore::Keyhole);
                        ui.request_repaint_after(1.0 / 60.0);
                        ui.row().pad(Sides { left: 0.0, right: 0.0, top: 10.0, bottom: 0.0 }).show(|ui| kit::text(ui, "Backup written", TextRole::Heading1, None, fg));
                    } else {
                        kit::ring_glyph(ui, "", Some("archive"), 62.0, 1.0);
                        ui.row().pad(Sides { left: 0.0, right: 0.0, top: 10.0, bottom: 0.0 }).show(|ui| kit::text(ui, "Your vault", TextRole::Heading1, None, fg));
                    }
                    let muted = ui.color(Token::TextMuted);
                    kit::small(ui, format!("{}, {}", file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), plural(items(&o.vault), "item")), 12.0, muted);
                });
                let (fg, muted) = (ui.color(Token::Foreground), ui.color(Token::TextMuted));
                let last = o.backups.timeline.first().map(|t| when(t.at));
                kit::kv_row(ui, "last backup", |ui| kit::small(ui, last.unwrap_or_else(|| "None yet".into()), 13.0, fg), |_| {});
                kit::kv_row(
                    ui,
                    "next backup",
                    |ui| match next {
                        Some(t) => kit::small(ui, if t <= wardlight_vault::time::now_ms() { "In a moment".to_owned() } else { when(t) }, 13.0, fg),
                        None => kit::small(ui, "Scheduled backups are off", 13.0, muted),
                    },
                    |_| {},
                );
                kit::kv_row(
                    ui,
                    "export",
                    |ui| kit::wrap_text(ui, "An encrypted .wardlight file, or plain JSON / CSV for moving to another app", 12.0, muted),
                    |ui| {
                        if kit::key_chip(ui, kh("X"), "export…", true) {
                            acts.push(Act::Export);
                        }
                    },
                );
                kit::kv_row(
                    ui,
                    "import",
                    |ui| kit::wrap_text(ui, "A Wardlight backup, a Bitwarden JSON export, or a CSV from a browser or password manager", 12.0, muted),
                    |ui| {
                        if kit::key_chip(ui, kh("I"), "import…", false) {
                            acts.push(Act::Import);
                        }
                    },
                );
                kit::kv_row(
                    ui,
                    "on disk",
                    |ui| kit::wrap_text(ui, format!("Every save keeps the last three versions next to the vault ({}.bak1 … .bak3)", file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()), 12.0, muted),
                    |_| {},
                );
            });
        });
    });
}

fn steps(ui: &mut Ui, current: usize, labels: &[&str]) {
    let (acc, acc_fg, muted, fg, ok, border) = (
        ui.color(Token::Accent),
        ui.color(Token::AccentForeground),
        ui.color(Token::TextMuted),
        ui.color(Token::Foreground),
        ui.color(Token::Success),
        ui.color(Token::Border),
    );
    ui.row().fill_width().justify(Justify::Center).gap(10).align(Align::Center).show(|ui| {
        for (i, l) in labels.iter().enumerate() {
            if i > 0 {
                ui.leaf(Style::default(), vec2(28.0, 1.0), None, Sense::NONE, CursorIcon::Default, Some(Box::new(move |cx, r| cx.painter.rect(r, border))));
            }
            let (mark, badge_bg, badge_stroke, mark_fg) = if i < current {
                ("✓".to_owned(), ok.with_alpha(0.16), Color::TRANSPARENT, ok)
            } else if i == current {
                ((i + 1).to_string(), acc, Color::TRANSPARENT, acc_fg)
            } else {
                ((i + 1).to_string(), Color::TRANSPARENT, border, muted)
            };
            ui.begin(
                Style { width: Size::Fixed(20.0), height: Size::Fixed(20.0), align: Align::Center, justify: Justify::Center, ..Style::default() },
                None,
                Sense::NONE,
                CursorIcon::Default,
                false,
                Some(Box::new(move |cx, r| {
                    let sw = if badge_stroke.a > 0.0 { 1.0 } else { 0.0 };
                    cx.painter.circle(r.center(), 9.5, badge_bg, sw, badge_stroke);
                })),
            );
            kit::small(ui, mark, 10.5, mark_fg);
            ui.end();
            kit::small(ui, *l, 11.5, if i == current { fg } else { muted });
        }
    });
}

fn big_number(ui: &mut Ui, n: usize, label: &str, swatch: Option<Color>) {
    ui.column().fill_width().gap(6).pad(Sides { left: 0.0, right: 0.0, top: 16.0, bottom: 16.0 }).show(|ui| {
        let fg = ui.color(Token::Foreground);
        kit::text(ui, n.to_string(), TextRole::Mono, Some(34.0), fg);
        ui.row().gap(6).align(Align::Center).show(|ui| {
            let track = ui.color(Token::BorderSubtle);
            ui.leaf(
                Style::default(),
                vec2(9.0, 9.0),
                None,
                Sense::NONE,
                CursorIcon::Default,
                Some(Box::new(move |cx, r| match swatch {
                    Some(c) => kit::dither(cx.painter, r, c),
                    None => cx.painter.rect(r, track),
                })),
            );
            let muted = ui.color(Token::TextMuted);
            kit::small(ui, label, 11.0, muted);
        });
    });
}

fn import_panel(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let local_counts = items(&o.vault);
    let vault = o.vault.clone();
    let Some(f) = o.backups.import.as_mut() else { return };
    let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let source = f.source;
    let labels: &[&str] = match source {
        ImportSource::Wardlight => &["file", "password", "review"],
        ImportSource::Csv => &["file", "columns", "review"],
        ImportSource::Bitwarden => &["file", "review"],
    };
    let current = match &f.step {
        ImportStep::Password { .. } | ImportStep::Columns { .. } => 1,
        ImportStep::Review { .. } => labels.len() - 1,
    };
    kit::panel(ui, |ui| {
        ui.scroll("backup-import").show(|ui| {
            kit::panel_column(ui, 780.0, Sides { left: 40.0, right: 40.0, top: 14.0, bottom: 28.0 }, |ui| {
                ui.column().fill_width().gap(4).show(|ui| {
                steps(ui, current, labels);
                ui.column().fill_width().align(Align::Center).gap(4).pad(Sides { left: 0.0, right: 0.0, top: 18.0, bottom: 18.0 }).show(|ui| {
                    kit::ring_glyph(ui, "", Some("file"), 62.0, 1.0);
                    let fg = ui.color(Token::Foreground);
                    ui.row().pad(Sides { left: 0.0, right: 0.0, top: 10.0, bottom: 0.0 }).show(|ui| kit::text(ui, name.clone(), TextRole::Heading1, None, fg));
                    let muted = ui.color(Token::TextMuted);
                    let sub = match (&f.step, source) {
                        (ImportStep::Review { manifest: Some(m), .. }, _) if m.created_at > 0 => {
                            format!("Made {} by Wardlight {}, and it checks out", when(m.created_at), m.app_version)
                        }
                        (ImportStep::Review { .. }, ImportSource::Wardlight) => "A vault file, and it checks out".to_owned(),
                        (_, ImportSource::Wardlight) => "An encrypted Wardlight file".to_owned(),
                        (_, ImportSource::Bitwarden) => "Bitwarden export (unencrypted JSON)".to_owned(),
                        (_, ImportSource::Csv) => "CSV export".to_owned(),
                    };
                    kit::small(ui, sub, 12.0, muted);
                });
                match &mut f.step {
                    ImportStep::Password { password, error, job, focus, .. } => {
                        let busy = job.is_some();
                        let sec = ui.color(Token::TextSecondary);
                        kit::para(ui, "This backup was made with a different password: the backup password chosen when it was exported, or an old master password.", sec);
                        let r = ui.password_input(password).label("Backup password").error(error.clone()).disabled(busy).fill_width().id("backup-pass").show();
                        if *focus > 0 {
                            ui.request_focus(r.id.with("edit"));
                            *focus -= 1;
                            ui.request_repaint_after(0.0);
                        }
                        ui.row().fill_width().gap(8).align(Align::Center).pad(Sides { left: 0.0, right: 0.0, top: 12.0, bottom: 0.0 }).show(|ui| {
                            if busy {
                                let core = kit::core(ui);
                                let now = ui.time();
                                kit::tick_ring(ui, 24.0, ((now * 24.0) % 30.0) as f32, core, None, 0.0);
                                let c = ui.color(Token::TextSecondary);
                                kit::small(ui, "Opening…", 12.0, c);
                                ui.request_repaint_after(1.0 / 30.0);
                            }
                            ui.spacer();
                            if kit::key_chip(ui, "esc", "cancel", false) {
                                acts.push(Act::CancelImport);
                            }
                            if !busy && kit::key_chip(ui, "↵", "open", true) {
                                acts.push(Act::SubmitPassword);
                            }
                        });
                    }
                    ImportStep::Columns { table, map } => {
                        let sec = ui.color(Token::TextSecondary);
                        kit::para(ui, format!("{} rows. Check which column holds what; the guesses come from the header row.", table.rows.len()), sec);
                        let opts: Vec<(Option<usize>, String)> =
                            std::iter::once((None, "—".to_owned())).chain(table.headers.iter().enumerate().map(|(i, h)| (Some(i), h.clone()))).collect();
                        let opt_refs: Vec<(Option<usize>, &str)> = opts.iter().map(|(v, l)| (*v, l.as_str())).collect();
                        ui.column().fill_width().gap(8).pad(Sides { left: 0.0, right: 0.0, top: 8.0, bottom: 0.0 }).show(|ui| {
                            for (i, field) in FIELDS.iter().enumerate() {
                                let mut v = map.get(i);
                                ui.row().fill_width().gap(12).align(Align::Center).show(|ui| {
                                    let muted = ui.color(Token::TextMuted);
                                    ui.column().width(110.0).show(|ui| kit::small(ui, *field, 12.5, muted));
                                    ui.column().fill_width().show(|ui| {
                                        if ui.select(&mut v, &opt_refs).fill_width().changed() {
                                            map.set(i, v);
                                        }
                                    });
                                    let sample = v.and_then(|c| table.rows.first().and_then(|r| r.get(c))).cloned().unwrap_or_default();
                                    let shown = if i == 2 && !sample.is_empty() { "•".repeat(8) } else { sample.chars().take(28).collect() };
                                    ui.column().width(180.0).show(|ui| kit::small(ui, shown, 11.5, muted));
                                });
                            }
                        });
                        if map.password.is_none() {
                            kit::note(ui, "triangle-alert", "Pick the password column to continue.", true);
                        }
                        ui.row().fill_width().gap(8).align(Align::Center).pad(Sides { left: 0.0, right: 0.0, top: 12.0, bottom: 0.0 }).show(|ui| {
                            ui.spacer();
                            if kit::key_chip(ui, "esc", "cancel", false) {
                                acts.push(Act::CancelImport);
                            }
                            if map.password.is_some() && kit::key_chip(ui, "↵", "review", true) {
                                acts.push(Act::ColumnsDone);
                            }
                        });
                    }
                    ImportStep::Review { incoming, plan, replace, skipped, .. } => {
                        let t = plan.total();
                        let line = ui.color(Token::BorderSubtle);
                        let (ok, core) = (ui.color(Token::Success), kit::core(ui));
                        ui.begin(
                            Style { dir: Dir::Row, width: Size::FILL, gap: 20.0, ..Style::default() },
                            None,
                            Sense::NONE,
                            CursorIcon::Default,
                            false,
                            Some(Box::new(move |cx, r| {
                                cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line);
                                cx.painter.rect(Rect { min: vec2(r.min.x, r.max.y - 1.0), max: r.max }, line);
                                for k in 1..3 {
                                    let x = r.min.x + r.width() * k as f32 / 3.0 - 10.0;
                                    cx.painter.rect(Rect { min: vec2(x, r.min.y), max: vec2(x + 1.0, r.max.y) }, line);
                                }
                            })),
                        );
                        let (new, changed, same) = if *replace { (items(incoming), 0, 0) } else { (t.new, t.changed, t.identical) };
                        big_number(ui, new, if *replace { "in the backup" } else { "new" }, Some(ok));
                        big_number(ui, changed, "changed", Some(core));
                        big_number(ui, same, "identical", None);
                        ui.end();
                        ui.row().fill_width().gap(12).align(Align::Center).pad(Sides { left: 0.0, right: 0.0, top: 16.0, bottom: 6.0 }).show(|ui| {
                            if source == ImportSource::Wardlight {
                                let mut mode = u8::from(*replace);
                                if kit::segmented(ui, &mut mode, &[(0, "Merge · newest wins"), (1, "Replace vault")]) {
                                    *replace = mode == 1;
                                }
                            }
                            let muted = ui.color(Token::TextMuted);
                            let note = if *replace {
                                format!("Your {} are swapped for the backup's. The vault you have now is backed up first.", plural(local_counts, "item"))
                            } else {
                                "Nothing is deleted. Replaced passwords go to history.".to_owned()
                            };
                            kit::wrap_text(ui, note, 11.5, muted);
                        });
                        if !*replace && !plan.conflicts.is_empty() {
                            conflicts(ui, plan, &vault);
                        }
                        if !skipped.is_empty() {
                            let muted = ui.color(Token::TextMuted);
                            ui.row().pad(Sides { left: 0.0, right: 0.0, top: 8.0, bottom: 0.0 }).show(|ui| {
                                kit::wrap_text(ui, format!("skipped {}: {}", plural(skipped.len(), "item"), skipped.iter().take(5).cloned().collect::<Vec<_>>().join("; ")), 11.5, muted);
                            });
                        }
                        let n = if *replace { items(incoming) } else { t.new + t.changed };
                        ui.row().fill_width().gap(8).align(Align::Center).pad(Sides { left: 0.0, right: 0.0, top: 18.0, bottom: 0.0 }).show(|ui| {
                            ui.spacer();
                            if kit::key_chip(ui, "esc", "cancel", false) {
                                acts.push(Act::CancelImport);
                            }
                            let label = if *replace { "replace vault".to_owned() } else if n == 0 { "nothing to merge".to_owned() } else { format!("merge {}", plural(n, "item")) };
                            if (n > 0 || *replace) && kit::key_chip(ui, "↵", &label, true) {
                                acts.push(Act::Confirm);
                            }
                        });
                    }
                }
                });
            });
        });
    });
}

fn conflicts(ui: &mut Ui, plan: &merge::MergePlan, vault: &Vault) {
    let (muted, fg, acc, core, line) = (ui.color(Token::TextMuted), ui.color(Token::Foreground), ui.color(Token::Accent), kit::core(ui), ui.color(Token::BorderSubtle));
    let row = |ui: &mut Ui, cells: [(String, Color, bool); 5]| {
        ui.begin(
            Style { dir: Dir::Row, width: Size::FILL, pad: Sides::xy(0.0, 9.0), gap: 12.0, align: Align::Center, ..Style::default() },
            None,
            Sense::NONE,
            CursorIcon::Default,
            false,
            Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: vec2(r.min.x, r.max.y - 1.0), max: r.max }, line))),
        );
        for (i, (text, color, mono)) in cells.into_iter().enumerate() {
            let w = [Size::FILL, Size::Fixed(74.0), Size::Fixed(98.0), Size::Fixed(98.0), Size::Fixed(74.0)][i];
            let min = if i == 0 { vec2(110.0, 0.0) } else { vec2(0.0, 0.0) };
            let mut st = ui.text_style(if mono { TextRole::Mono } else { TextRole::Body });
            if mono {
                st.size = 11.5;
                st.line_height = 16.0;
            }
            ui.text_leaf(text, st, color, false, true, Style { width: w, min, ..Style::default() });
        }
        ui.end();
    };
    ui.column().fill_width().pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 0.0 }).show(|ui| {
        row(ui, [("changed in both".into(), muted, true), ("kind".into(), muted, true), ("here".into(), muted, true), ("backup".into(), muted, true), ("keeps".into(), muted, true)]);
        for c in plan.conflicts.iter().take(30) {
            let kind = match c.kind {
                ItemKind::Entry => "password",
                ItemKind::SshKey => "ssh key",
                ItemKind::SshHost => "ssh host",
            };
            let (keeps, kc) = if c.winner == Side::Local { ("this vault", acc) } else { ("backup", core) };
            let _ = vault;
            row(ui, [
                (c.title.clone(), fg, false),
                (kind.into(), muted, false),
                (when(c.local_updated), muted, true),
                (when(c.incoming_updated), muted, true),
                (keeps.into(), kc, true),
            ]);
        }
    });
}

fn export_dialog(ui: &mut Ui, o: &mut Open, acts: &mut Vec<Act>) {
    let Some(f) = o.backups.export.as_mut() else { return };
    let busy = f.job.is_some() || f.ready.is_some();
    let mut open = true;
    ui.dialog("backup-export", &mut open)
        .title("Export the vault")
        .description("Everything: passwords, one-time codes, SSH keys and hosts.")
        .width(520.0)
        .dismissible(!busy)
        .show(|ui| {
            ui.column().fill_width().gap(12).show(|ui| {
                kit::segmented(ui, &mut f.kind, &[(0, "Encrypted"), (1, "Own password"), (2, "Plain JSON"), (3, "Plain CSV")]);
                let sec = ui.color(Token::TextSecondary);
                match f.kind {
                    0 => kit::para(ui, "A .wardlight file that opens with your master password. Scheduled backups are the same kind of file.", sec),
                    1 => {
                        kit::para(ui, "A .wardlight file with a password of its own, for keeping somewhere else or giving to future you.", sec);
                        ui.password_input(&mut f.password).label("Backup password").fill_width().id("bk-pass");
                        ui.row().gap(10).align(Align::Center).show(|ui| kit::strength_meter(ui, &f.password));
                        ui.password_input(&mut f.confirm).label("Confirm").fill_width().id("bk-confirm");
                    }
                    _ => {
                        kit::note(
                            ui,
                            "triangle-alert",
                            "Not encrypted. Anyone who can read the file sees every password, code secret and private SSH key. Use it to move to another app, then delete it.",
                            true,
                        );
                        ui.checkbox("I understand this file isn't encrypted", &mut f.plain_ok);
                    }
                }
                if let Some(e) = &f.error {
                    kit::note(ui, "triangle-alert", e.clone(), true);
                }
                ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                    if busy {
                        let core = kit::core(ui);
                        let now = ui.time();
                        kit::tick_ring(ui, 24.0, ((now * 24.0) % 30.0) as f32, core, None, 0.0);
                        let c = ui.color(Token::TextSecondary);
                        kit::small(ui, if f.ready.is_some() { "Choose where to save it" } else { "Encrypting…" }, 12.0, c);
                        ui.request_repaint_after(1.0 / 30.0);
                    }
                    ui.spacer();
                    if !busy && kit::key_chip(ui, "esc", "cancel", false) {
                        ui.close_layer();
                    }
                    let ready = f.kind < 2 || f.plain_ok;
                    if !busy && ready && kit::key_chip(ui, "↵", "export…", f.kind < 2) {
                        acts.push(Act::SubmitExport);
                    }
                });
            });
        });
    if open && !busy && ui.key_pressed(Key::Enter) {
        acts.push(Act::SubmitExport);
    }
    if !open {
        o.backups.export = None;
    }
}

pub fn view(ui: &mut Ui, app: &mut App, fit: Fit) {
    let hints = app.settings.key_hints;
    let translucent = app.applied_translucent;
    let now = ui.time();
    let mut acts = Vec::new();
    if let Some(Some(p)) = app.take_picked(PickFor::BackupImport) {
        acts.push(Act::OpenFile(p));
    }
    if let Some(answer) = app.take_picked(PickFor::BackupExport) {
        finish_export(ui, app, answer);
    }
    if let Some(Some(dir)) = app.take_picked(PickFor::BackupDir) {
        app.settings.backup.dir = Some(dir);
        app.settings.backup.last = None;
        app.save_settings();
        if let Some(o) = app.open_mut() {
            o.backups.timeline_read_at = None;
        }
    }
    poll_jobs(ui, app);
    let dir = app.backup_dir();
    let schedule = app.settings.backup.clone();
    let next = app.next_backup_at();
    let file = app.file.path().to_path_buf();
    {
        let Some(o) = app.open_mut() else { return };
        refresh_timeline(o, &dir, now);
        if std::mem::take(&mut o.backups.written) {
            o.backups.written_at = Some(now);
        }
        if o.backups.timeline_read_at.is_some() {
            ui.request_repaint_after(10.0);
        }
        let importing = o.backups.import.is_some();
        ui.row().fill().show(|ui| {
            if fit != Fit::Narrow || !importing {
                left(ui, o, &schedule, &dir, fit, translucent, &mut acts);
            }
            if fit != Fit::Narrow || importing {
                if importing {
                    import_panel(ui, o, &mut acts);
                } else {
                    overview(ui, o, next, &file, &mut acts, hints);
                }
            }
        });
        let dialog = o.backups.export.is_some();
        export_dialog(ui, o, &mut acts);
        if !dialog {
            if importing {
                if ui.key_pressed(Key::Escape) {
                    acts.push(Act::CancelImport);
                }
                if ui.key_pressed(Key::Enter) {
                    match o.backups.import.as_ref().map(|f| &f.step) {
                        Some(ImportStep::Password { .. }) => acts.push(Act::SubmitPassword),
                        Some(ImportStep::Columns { .. }) => acts.push(Act::ColumnsDone),
                        Some(ImportStep::Review { .. }) => acts.push(Act::Confirm),
                        None => {}
                    }
                }
            } else {
                if ui.shortcut(Key::Char('x')) {
                    acts.push(Act::Export);
                }
                if ui.shortcut(Key::Char('i')) {
                    acts.push(Act::Import);
                }
            }
        }
    }
    for a in acts {
        apply(ui, app, a);
    }
}

fn poll_jobs(ui: &mut Ui, app: &mut App) {
    let mut ready: Option<Zeroizing<Vec<u8>>> = None;
    let Some(o) = app.open_mut() else { return };
    if let Some(f) = o.backups.export.as_mut()
        && let Some(rx) = &f.job
    {
        match rx.try_recv() {
            Ok(Ok(bytes)) => {
                f.job = None;
                ready = Some(Zeroizing::new(bytes));
            }
            Ok(Err(e)) => {
                f.job = None;
                f.error = Some(e.to_string());
            }
            Err(mpsc::TryRecvError::Empty) => ui.request_repaint_after(0.1),
            Err(mpsc::TryRecvError::Disconnected) => f.job = None,
        }
    }
    let mut opened: Option<BackupPayload> = None;
    if let Some(flow) = o.backups.import.as_mut()
        && let ImportStep::Password { job: Some(rx), error, password, .. } = &mut flow.step
    {
        match rx.try_recv() {
            Ok(Ok(p)) => opened = Some(p),
            Ok(Err(e)) => {
                *error = Some(match e {
                    wardlight_vault::Error::WrongPassword => "That password doesn't open this backup.".into(),
                    other => other.to_string(),
                });
                *password = Zeroizing::default();
                if let ImportStep::Password { job, .. } = &mut flow.step {
                    *job = None;
                }
            }
            Err(mpsc::TryRecvError::Empty) => ui.request_repaint_after(0.1),
            Err(mpsc::TryRecvError::Disconnected) => {
                if let ImportStep::Password { job, .. } = &mut flow.step {
                    *job = None;
                }
            }
        }
    }
    if let Some(p) = opened {
        to_review(o, p.vault, Some(p.manifest), Vec::new());
    }
    if let Some(bytes) = ready {
        let kind = o.backups.export.as_ref().map(|f| f.kind).unwrap_or(0);
        if let Some(f) = o.backups.export.as_mut() {
            f.ready = Some(bytes);
        }
        let stamp = chrono::Local::now().format("%Y-%m-%d").to_string();
        let (name, filter): (String, (&str, &[&str])) = match kind {
            2 => (format!("wardlight-export-{stamp}.json"), ("JSON", &["json"])),
            3 => (format!("wardlight-export-{stamp}.csv"), ("CSV", &["csv"])),
            _ => (format!("wardlight-{stamp}.wardlight"), ("Wardlight backup", &["wardlight"])),
        };
        let dir = app.backup_dir();
        let start = if dir.exists() { Some(dir) } else { directories::UserDirs::new().and_then(|u| u.document_dir().map(Path::to_path_buf)) };
        app.pick = Some(PickRequest::new(PickFor::BackupExport, PickKind::Save, "Save the export").dir(start).name(name).filter(filter.0, filter.1));
    }
}

fn finish_export(ui: &mut Ui, app: &mut App, answer: Option<PathBuf>) {
    let Some(o) = app.open_mut() else { return };
    let Some(f) = o.backups.export.as_mut() else { return };
    let Some(bytes) = f.ready.take() else { return };
    let Some(path) = answer else {
        // Cancelled the save dialog: back to the export dialog.
        return;
    };
    match backup::write(&path, &bytes) {
        Ok(()) => {
            let plain = f.kind >= 2;
            o.backups.export = None;
            o.backups.written = !plain;
            let mut t = Toast::new("Exported").description(tilde(&path));
            t = if plain { t.description(format!("{} · not encrypted: delete it once you've imported it elsewhere", tilde(&path))) } else { t.success() };
            ui.toast(t);
        }
        Err(e) => f.error = Some(e.to_string()),
    }
}

/// Moves an import to its review step.
fn to_review(o: &mut Open, mut incoming: Vault, manifest: Option<wardlight_vault::backup::Manifest>, skipped: Vec<String>) {
    let Some(flow) = o.backups.import.as_mut() else { return };
    if flow.source != ImportSource::Wardlight {
        merge::align_by_identity(&o.vault, &mut incoming.entries);
    }
    let plan = merge::preview(&o.vault, &incoming);
    flow.step = ImportStep::Review { incoming, plan, replace: false, manifest, skipped };
}

fn open_file(ui: &mut Ui, app: &mut App, path: PathBuf) {
    let bytes = match std::fs::metadata(&path) {
        Ok(m) if m.len() > 256 * 1024 * 1024 => Err("That file is too big to be a backup.".to_owned()),
        Ok(_) => std::fs::read(&path).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let bytes = match bytes {
        Ok(b) => Zeroizing::new(b),
        Err(e) => {
            ui.toast(Toast::new("Couldn't read the file").description(e).danger());
            return;
        }
    };
    let Some(o) = app.open_mut() else { return };
    o.section = Section::Backups;
    o.backups.export = None;
    if backup::is_container(&bytes) {
        match backup::open_with_session(&bytes, &o.session) {
            Ok(p) => {
                o.backups.import = Some(ImportFlow { path, source: ImportSource::Wardlight, step: ImportStep::Columns { table: import::CsvTable { headers: vec![], rows: vec![] }, map: ColumnMap::default() } });
                to_review(o, p.vault, Some(p.manifest), Vec::new());
            }
            Err(wardlight_vault::Error::WrongPassword) => {
                o.backups.import = Some(ImportFlow {
                    path,
                    source: ImportSource::Wardlight,
                    step: ImportStep::Password { bytes, password: Zeroizing::default(), error: None, job: None, focus: 2 },
                });
            }
            Err(e) => ui.toast(Toast::new("That backup can't be opened").description(e.to_string()).danger()),
        }
        return;
    }
    let first = bytes.iter().find(|b| !b.is_ascii_whitespace()).copied();
    let is_json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) || first == Some(b'{');
    if is_json {
        match import::bitwarden_json(&bytes) {
            Ok(imp) => {
                o.backups.import = Some(ImportFlow { path, source: ImportSource::Bitwarden, step: ImportStep::Columns { table: import::CsvTable { headers: vec![], rows: vec![] }, map: ColumnMap::default() } });
                let v = Vault { entries: imp.entries, folders: imp.folders, ..Vault::default() };
                to_review(o, v, None, imp.skipped);
            }
            Err(e) => ui.toast(Toast::new("Not a Bitwarden export").description(e.to_string()).danger()),
        }
        return;
    }
    match import::parse_csv(&bytes) {
        Ok(table) if !table.rows.is_empty() => {
            let map = ColumnMap::guess(&table.headers);
            o.backups.import = Some(ImportFlow { path, source: ImportSource::Csv, step: ImportStep::Columns { table, map } });
        }
        Ok(_) => ui.toast(Toast::new("That CSV has no rows").danger()),
        Err(e) => ui.toast(Toast::new("Couldn't read that file").description(format!("It isn't a Wardlight backup, a Bitwarden export or a CSV ({e}).")).danger()),
    }
}

fn apply(ui: &mut Ui, app: &mut App, act: Act) {
    match act {
        Act::Export => start_export(app),
        Act::Import => start_import(app),
        Act::OpenFile(p) => open_file(ui, app, p),
        Act::ToggleSchedule => {
            app.settings.backup.enabled = !app.settings.backup.enabled;
            app.settings.backup.last = None;
            app.save_settings();
        }
        Act::ChooseDir => {
            let dir = app.backup_dir();
            app.pick = Some(PickRequest::new(PickFor::BackupDir, PickKind::Folder, "Folder for scheduled backups").dir(dir.parent().map(Path::to_path_buf)));
        }
        Act::CancelImport => {
            if let Some(o) = app.open_mut() {
                o.backups.import = None;
            }
        }
        Act::SubmitPassword => {
            let Some(o) = app.open_mut() else { return };
            let Some(flow) = o.backups.import.as_mut() else { return };
            let ImportStep::Password { bytes, password, job, error, .. } = &mut flow.step else { return };
            if job.is_some() || password.is_empty() {
                return;
            }
            let (tx, rx) = mpsc::channel();
            let b = Zeroizing::new(bytes.to_vec());
            let pw = Zeroizing::new(password.as_str().to_owned());
            // Argon2 takes a moment; keep the frame responsive.
            std::thread::spawn(move || {
                let _ = tx.send(backup::open(&b, &pw));
            });
            *job = Some(rx);
            *error = None;
        }
        Act::ColumnsDone => {
            let Some(o) = app.open_mut() else { return };
            let Some(flow) = o.backups.import.as_mut() else { return };
            let ImportStep::Columns { table, map } = &flow.step else { return };
            if map.password.is_none() {
                return;
            }
            let imp = import::csv_entries(table, map);
            let v = Vault { entries: imp.entries, folders: imp.folders, ..Vault::default() };
            to_review(o, v, None, imp.skipped);
        }
        Act::Confirm => {
            let dir = app.backup_dir();
            let Some(o) = app.open_mut() else { return };
            let Some(flow) = o.backups.import.take() else { return };
            let ImportStep::Review { mut incoming, replace, .. } = flow.step else {
                o.backups.import = Some(flow);
                return;
            };
            let msg;
            if replace {
                // Keep the current vault before it's swapped out.
                let stamp = wardlight_vault::time::to_file_stamp(wardlight_vault::time::now_ms());
                let safety = dir.join(format!("before-replace-{stamp}.{}", backup::EXTENSION));
                let res = std::fs::create_dir_all(&dir)
                    .map_err(wardlight_vault::Error::from)
                    .and_then(|_| backup::export_with_session(&o.vault, &o.session, VERSION))
                    .and_then(|b| backup::write(&safety, &b));
                if let Err(e) = res {
                    ui.toast(Toast::new("Didn't replace the vault").description(format!("Couldn't save a backup of it first: {e}")).danger());
                    return;
                }
                let n = items(&incoming);
                // Which browsers may fill is this computer's business.
                incoming.browsers = std::mem::take(&mut o.vault.browsers);
                o.vault = incoming;
                msg = format!("Replaced with {} · the old vault is in {}", plural(n, "item"), tilde(&safety));
            } else {
                let plan = merge::merge(&mut o.vault, &incoming);
                for f in incoming.folders {
                    if !o.vault.folders.contains(&f) {
                        o.vault.folders.push(f);
                    }
                }
                let t = plan.total();
                msg = format!("{} new, {} updated", t.new, t.changed);
            }
            o.pw.selected = None;
            o.backups.timeline_read_at = None;
            app.persist();
            ui.toast(Toast::new("Imported").description(msg).success());
        }
        Act::SubmitExport => {
            let Some(o) = app.open_mut() else { return };
            let Some(f) = o.backups.export.as_mut() else { return };
            if f.job.is_some() || f.ready.is_some() {
                return;
            }
            f.error = None;
            match f.kind {
                0 => match backup::export_with_session(&o.vault, &o.session, VERSION) {
                    Ok(b) => {
                        let (tx, rx) = mpsc::channel();
                        let _ = tx.send(Ok(b));
                        f.job = Some(rx);
                    }
                    Err(e) => f.error = Some(e.to_string()),
                },
                1 => {
                    if f.password.chars().count() < 8 {
                        f.error = Some("Use at least 8 characters.".into());
                        return;
                    }
                    if *f.password != *f.confirm {
                        f.error = Some("The two passwords don't match.".into());
                        return;
                    }
                    let (tx, rx) = mpsc::channel();
                    let v = o.vault.clone();
                    let pw = Zeroizing::new(f.password.as_str().to_owned());
                    std::thread::spawn(move || {
                        let _ = tx.send(backup::export(&v, &pw, KdfParams::DEFAULT, VERSION));
                    });
                    f.job = Some(rx);
                }
                k => {
                    if !f.plain_ok {
                        return;
                    }
                    let res = if k == 2 { export::plain_json(&o.vault, wardlight_vault::time::now_ms()) } else { export::plain_csv(&o.vault) };
                    let (tx, rx) = mpsc::channel();
                    let _ = tx.send(res);
                    f.job = Some(rx);
                }
            }
        }
    }
}
