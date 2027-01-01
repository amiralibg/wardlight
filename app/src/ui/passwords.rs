//! Passwords: list, detail, edit.

use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Align, Color, Justify, Key, Mode, Rect, Sides, TextRole, Token, Ui, vec2};
use uuid::Uuid;
use wardlight_vault::search;
use wardlight_vault::totp::Totp;
use wardlight_vault::{Entry, Hidden};

use super::{Fit, brands, kit, scene};
use crate::state::{App, Draft, Issue, Open};

enum Act {
    Select(Uuid),
    Back,
    CopyUser,
    CopyPass,
    CopyCode,
    CopyOld(usize),
    OpenUrl,
    Reveal,
    History,
    Favorite,
    Edit,
    New,
    Import,
    ClearFilters,
    Save,
    Cancel,
    ForceCancel,
    AskDelete,
    Delete,
    Generate,
    /// Open the site with the password on the clipboard.
    Go,
}

pub fn new_entry(app: &mut App) {
    if let Some(o) = app.open_mut() {
        let mut e = Entry::new("");
        e.folder = o.pw.folder.clone();
        o.pw.draft = Some(Draft::of(&e, true));
        o.pw.selected = Some(e.id);
        o.pw.detail = true;
    }
}

/// Indices of entries to show, after folder/tag/filter, search and sort.
fn visible(o: &Open) -> Vec<usize> {
    let v = &o.vault;
    let mut idx = search::search(&v.entries, &o.pw.query);
    idx.retain(|&i| {
        let e = &v.entries[i];
        o.pw.folder.as_ref().is_none_or(|f| e.folder.as_ref() == Some(f))
            && o.pw.tag.as_ref().is_none_or(|t| e.tags.contains(t))
            && match o.pw.filter {
                1 => e.favorite,
                2 => !e.totp.is_empty(),
                3 => o.health.contains_key(&e.id),
                _ => true,
            }
    });
    if o.pw.query.trim().is_empty() {
        search::sort(&v.entries, &mut idx, o.pw.sort_by(), true);
    }
    idx
}

/// What's in the list, in the order it shows: favorites first, then the rest.
fn split(o: &Open, idx: &[usize]) -> (Vec<usize>, Vec<usize>) {
    let plain = o.pw.query.trim().is_empty() && o.pw.filter == 0 && o.pw.sort == 0;
    if !plain {
        return (Vec::new(), idx.to_vec());
    }
    idx.iter().partition(|&&i| o.vault.entries[i].favorite)
}

fn list(ui: &mut Ui, o: &mut Open, fit: Fit, translucent: bool, idx: &[usize], acts: &mut Vec<Act>) {
    let width = fit.list();
    let total = o.vault.entries.len();
    let filtered = o.pw.folder.is_some() || o.pw.tag.is_some() || o.pw.filter != 0;
    kit::list_column(ui, width, translucent, |ui| {
        ui.row().fill_width().pad(Sides { left: 10.0, right: 2.0, top: 0.0, bottom: 8.0 }).gap(2).align(Align::Center).show(|ui| {
            let fg = ui.color(Token::Foreground);
            let title = match (o.pw.filter, o.pw.folder.as_ref().or(o.pw.tag.as_ref())) {
                (3, _) => "To fix".to_owned(),
                (_, Some(f)) => kit::capital(f),
                _ => "Logins".into(),
            };
            kit::text(ui, title, TextRole::Heading2, Some(20.0), fg);
            ui.spacer();
            if filtered && kit::icon_button(ui, "pw-clear", "x", "Show all logins") {
                acts.push(Act::ClearFilters);
            }
            if kit::icon_button(ui, "pw-new", "plus", "New login") {
                acts.push(Act::New);
            }
        });
        if total > 8 || !o.pw.query.is_empty() {
            let results = (!o.pw.query.is_empty()).then_some(idx.len());
            ui.row().fill_width().pad(Sides::xy(2.0, 0.0)).show(|ui| {
                ui.search_field(&mut o.pw.query).placeholder(format!("Filter {total} logins")).results(results).cmd_key('f').fill_width().id("pw-search");
            });
        }
        let now = ui.time();
        if let Some(since) = o.lights.update(0, o.vault.entries.is_empty(), now) {
            ui.column().fill().justify(Justify::Center).align(Align::Center).show(|ui| kit::lighting(ui, since, kit::WardCore::Keyhole, "Saved"));
            return;
        }
        if idx.is_empty() {
            ui.column().fill().justify(Justify::Center).align(Align::Center).pad(Sides::xy(20.0, 28.0)).show(|ui| {
                if total == 0 {
                    kit::empty_actions(ui, 132.0, kit::WardCore::Keyhole, "No logins yet", "Add your first one, or drop an export from your browser on the window.", |ui| {
                        if kit::key_chip(ui, &kit::cmd("N"), "new login", true) {
                            acts.push(Act::New);
                        }
                        if kit::key_chip(ui, "", "import…", false) {
                            acts.push(Act::Import);
                        }
                    });
                } else if o.pw.filter == 3 {
                    kit::empty(ui, 92.0, kit::WardCore::Keyhole, "Nothing to fix", "No weak or reused passwords.");
                } else {
                    kit::empty_actions(ui, 92.0, kit::WardCore::Icon("search"), "Nothing matches", "Search looks at names, usernames, sites and tags.", |ui| {
                        if kit::key_chip(ui, "", "clear", false) {
                            acts.push(Act::ClearFilters);
                        }
                    });
                }
            });
            return;
        }
        let (favorites, rest) = split(o, idx);
        if o.pw.scroll_to_selected {
            o.pw.scroll_to_selected = false;
            if let Some(sel) = o.pw.selected
                && let Some(pos) = favorites.iter().chain(&rest).position(|&i| o.vault.entries[i].id == sel)
            {
                kit::scroll_into_view(ui, "pw-list", ("entry", sel), pos, 53.0);
            }
        }
        let mut resort = false;
        ui.scroll("pw-list").show(|ui| {
            ui.column().fill_width().gap(1).pad(Sides { left: 0.0, right: 0.0, top: 0.0, bottom: 12.0 }).show(|ui| {
                let mut n = 0;
                for (title, part) in [("Favorites", &favorites), (if favorites.is_empty() { "" } else { "All logins" }, &rest)] {
                    if part.is_empty() {
                        continue;
                    }
                    if title == "Favorites" {
                        kit::list_group(ui, title, "");
                    } else {
                        let by = ["A to Z", "Last changed", "Newest"][o.pw.sort as usize % 3];
                        ui.row().fill_width().pad(Sides { left: 10.0, right: 4.0, top: 10.0, bottom: 2.0 }).align(Align::Center).show(|ui| {
                            let c = ui.color(Token::TextMuted);
                            kit::text(ui, if title.is_empty() { "All logins" } else { title }, TextRole::BodyStrong, Some(12.5), c);
                            ui.spacer();
                            resort = kit::ghost_chip(ui, "", by);
                        });
                    }
                    for &i in part {
                        let e = &o.vault.entries[i];
                        let appear = kit::appear(ui, o.pw.shown_at, n);
                        n += 1;
                        let sub = if e.username.is_empty() { e.domain().to_owned() } else { e.username.clone() };
                        let name = if e.title.is_empty() { "Untitled" } else { e.title.as_str() };
                        let bad = ui.color(Token::Danger);
                        let flag = o.health.get(&e.id).map(|i| match i {
                            Issue::Weak => ("Weak", bad),
                            Issue::Reused(_) => ("Reused", bad),
                        });
                        if kit::item_row(ui, ("entry", e.id), |ui| brands::tile(ui, e, 34.0), name, &sub, false, flag, o.pw.selected == Some(e.id), appear) {
                            acts.push(Act::Select(e.id));
                        }
                    }
                }
            });
        });
        if resort {
            o.pw.sort = (o.pw.sort + 1) % 3;
        }
    });
}

/// `Feb 2026`
fn month(ms: i64) -> String {
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (y, m, ..) = wardlight_vault::time::to_parts(ms);
    format!("{} {y}", M[(m.clamp(1, 12) - 1) as usize])
}

/// The password's past as a line: a ring where each old one ended, and the
/// stretch the current one has lasted in light.
fn timeline(ui: &mut Ui, e: &Entry) {
    let now = wardlight_vault::time::now_ms();
    let start = e.created_at.min(e.history.last().map_or(now, |h| h.changed_at));
    let span = (now - start).max(1) as f32;
    let at = |t: i64| ((t - start) as f32 / span).clamp(0.0, 1.0);
    let past: Vec<f32> = e.history.iter().skip(1).map(|h| at(h.changed_at)).chain([0.0]).collect();
    let last = at(e.history[0].changed_at);
    let (track, ring, page, lit) = (ui.color(Token::BorderStrong), ui.color(Token::TextMuted), ui.color(Token::Surface), kit::core(ui));
    let (sec, fg) = (ui.color(Token::TextSecondary), ui.color(Token::Foreground));
    let mut st = ui.text_style(TextRole::Body);
    (st.size, st.line_height) = (12.5, 17.0);
    let (first, current) = (month(start), format!("This one, since {}", month(e.history[0].changed_at)));
    ui.leaf(
        Style { width: Size::FILL, max: vec2(460.0, f32::INFINITY), ..Style::default() },
        vec2(0.0, 42.0),
        None,
        Sense::NONE,
        CursorIcon::Default,
        Some(Box::new(move |cx, r| {
            let (x0, x1, y) = (r.min.x + 6.0, r.max.x - 6.0, r.min.y + 10.0);
            let x = |t: f32| x0 + (x1 - x0) * t;
            cx.painter.polyline(&[vec2(x0, y), vec2(x1, y)], 2.0, track);
            cx.painter.polyline(&[vec2(x(last), y), vec2(x1, y)], 3.0, lit);
            for t in past {
                cx.painter.circle(vec2(x(t), y), 5.0, page, 2.0, ring);
            }
            cx.painter.circle(vec2(x(last), y), 5.5, lit, 0.0, Color::TRANSPARENT);
            let (a, b) = (cx.galley(&first, &st), cx.galley(&current, &st));
            let bx = (x(last) - 5.0).min(r.max.x - b.width).max(r.min.x);
            if bx > r.min.x + a.width + 14.0 {
                cx.painter.text(cx.text, &a, vec2(r.min.x, y + 14.0), sec);
            }
            cx.painter.text(cx.text, &b, vec2(bx, y + 14.0), fg);
        })),
    );
}

fn detail(ui: &mut Ui, o: &mut Open, fit: Fit, acts: &mut Vec<Act>, hints: bool, app_fills: bool) {
    let Some(e) = o.pw.selected.and_then(|id| o.vault.entry(id)).cloned() else {
        kit::panel(ui, |ui| {
            ui.column().fill().justify(Justify::Center).align(Align::Center).pad(Sides::xy(32.0, 32.0)).show(|ui| {
                if o.vault.entries.is_empty() {
                    kit::empty(ui, 92.0, kit::WardCore::Keyhole, "Your vault is ready", "Everything you add stays encrypted in one file on this computer.");
                } else {
                    kit::empty(ui, 92.0, kit::WardCore::Keyhole, "Nothing selected", "Pick a login from the list.");
                }
            });
        });
        return;
    };
    // Auto-hide revealed passwords after 30 s or when the window loses focus.
    if o.pw.reveal {
        let now = ui.time();
        let expired = o.pw.revealed_at.is_some_and(|t| now - t > 30.0);
        if expired || !ui.window_focused() {
            o.pw.reveal = false;
            o.pw.revealed_at = None;
        } else if let Some(t) = o.pw.revealed_at {
            ui.request_repaint_after((30.0 - (now - t)).max(0.5));
        }
    }
    let shared_with: Vec<String> = if e.password.is_empty() {
        Vec::new()
    } else {
        o.vault
            .entries
            .iter()
            .filter(|other| other.id != e.id && !other.password.is_empty() && other.password.expose() == e.password.expose())
            .map(|other| if other.title.is_empty() { "Untitled".to_owned() } else { other.title.clone() })
            .collect()
    };
    let app_fills = app_fills && !e.url.is_empty();
    let (reveal, history_open, copied) = (o.pw.reveal, o.pw.history_open, o.pw.copied);
    let narrow = fit == Fit::Narrow;
    let k = |s: &'static str| if hints { s } else { "" };
    let side = if narrow { 18.0 } else { 36.0 };
    let totp = (!e.totp.is_empty()).then(|| Totp::parse(e.totp.expose()));
    let has_code = matches!(totp, Some(Ok(_)));
    kit::panel(ui, |ui| {
        ui.scroll("pw-detail").show(|ui| {
            let id = ui.make_id("login-header");
            let w = fit.page(ui);
            let dark = ui.mode() == Mode::Dark;
            let page = ui.color(Token::Surface);
            let tint = page.mix(brands::tint(&e), if dark { 0.22 } else { 0.13 });
            let warm = if dark { 0.55 } else { 0.62 };
            ui.begin(
                Style {
                    width: Size::FILL,
                    height: Size::Fixed(if has_code { 300.0 } else { 150.0 }),
                    pad: Sides { left: side, right: side.min(28.0), top: if narrow { 42.0 } else { 26.0 }, bottom: 34.0 },
                    ..Style::default()
                },
                Some(id),
                Sense::NONE,
                CursorIcon::Default,
                true,
                Some(Box::new(move |cx, r| {
                    cx.painter.rrect_gradient(r, Corners::all(0.0), tint, page);
                    if has_code {
                        // The code is live, so it sheds light.
                        scene::glow(cx.painter, vec2(r.min.x + 300.0_f32.min(r.width() * 0.4), r.min.y + 222.0), 440.0, 165.0, warm, |v| v);
                        let fade = Rect { min: vec2(r.min.x, r.max.y - 90.0), max: r.max };
                        cx.painter.rrect_gradient(fade, Corners::all(0.0), page.with_alpha(0.0), page);
                    }
                })),
            );
            ui.row().fill_width().gap(10).align(Align::Center).show(|ui| {
                if narrow && kit::icon_button_in(ui, "pw-back", "chevron-left", "All logins", true) {
                    acts.push(Act::Back);
                }
                brands::tile(ui, &e, if narrow { 44.0 } else { 60.0 });
                ui.column().fill_width().gap(2).pad(Sides { left: 6.0, right: 0.0, top: 0.0, bottom: 0.0 }).show(|ui| {
                    let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
                    let mut st = ui.text_style(TextRole::Heading1);
                    (st.size, st.line_height) = (26.0, 32.0);
                    ui.text_leaf(if e.title.is_empty() { "Untitled".to_owned() } else { e.title.clone() }, st, fg, false, true, Style { width: Size::FILL, ..Style::default() });
                    let sub = if e.username.is_empty() { e.domain().to_owned() } else { e.username.clone() };
                    if !sub.is_empty() {
                        kit::text(ui, sub, TextRole::Body, Some(14.0), sec);
                    }
                });
                if kit::icon_button_in(ui, "pw-fav", if e.favorite { "star-off" } else { "star" }, if e.favorite { "Remove from favorites" } else { "Add to favorites" }, true) {
                    acts.push(Act::Favorite);
                }
                if kit::icon_button_in(ui, "pw-edit", "pencil", "Edit", true) {
                    acts.push(Act::Edit);
                }
                let go = if e.password.is_empty() {
                    "Open site"
                } else if app_fills {
                    "Open and fill"
                } else if w < 760.0 {
                    "Open"
                } else {
                    "Open and copy password"
                };
                if !e.url.is_empty() && !narrow && kit::button(ui, "pw-go", None, go, k("↵"), true, false) {
                    acts.push(Act::Go);
                }
            });
            if let Some(Ok(t)) = &totp {
                let unix = (wardlight_vault::time::now_ms() / 1000) as u64;
                let (code, left) = (t.code_at(unix), t.remaining(unix));
                let next = t.code_at(unix + left);
                let pretty = |c: &str| if c.len() == 6 { format!("{} {}", &c[..3], &c[3..]) } else { c.to_owned() };
                ui.spacer();
                ui.row().fill_width().gap(if narrow { 14 } else { 26 }).align(Align::Center).show(|ui| {
                    let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
                    kit::text(ui, pretty(&code), TextRole::Mono, Some(if w < 560.0 { 40.0 } else { 68.0 }), fg);
                    let core = kit::core(ui);
                    kit::tick_ring(ui, if w < 560.0 { 46.0 } else { 70.0 }, left as f32 / t.period as f32 * 30.0, core, Some(left.to_string()), 0.0);
                    if w >= 660.0 {
                        ui.column().gap(2).show(|ui| {
                            kit::small(ui, "Next", 13.0, sec);
                            kit::code(ui, pretty(&next), 15.0, sec);
                        });
                    }
                    ui.spacer();
                    let done = kit::is_copied(ui, copied, "code");
                    if kit::button(ui, "pw-code", Some(if done { "check" } else { "copy" }), if w < 560.0 { "Copy" } else { "Copy code" }, k("T"), false, done) {
                        acts.push(Act::CopyCode);
                    }
                });
                ui.request_repaint_after(1.0);
            }
            ui.end();

            ui.column().fill_width().pad(Sides { left: side, right: side.min(28.0), top: 0.0, bottom: 30.0 }).show(|ui| {
                let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
                if !e.username.is_empty() {
                    let done = kit::is_copied(ui, copied, "user");
                    kit::kv_row(ui, "username", |ui| kit::text(ui, e.username.clone(), TextRole::Body, Some(15.0), fg), |ui| {
                        if kit::key_chip_copied(ui, k("U"), "copy", false, done) {
                            acts.push(Act::CopyUser);
                        }
                    });
                }
                if !e.password.is_empty() {
                    let done = kit::is_copied(ui, copied, "pass");
                    kit::kv_row(
                        ui,
                        "password",
                        |ui| {
                            if reveal {
                                kit::code_wrap(ui, e.password.expose(), 15.0, fg);
                            } else {
                                ui.row().gap(16).align(Align::Center).show(|ui| {
                                    // As many as fit beside the buttons.
                                    let room = ((w - 420.0) / 11.0).clamp(8.0, 24.0) as usize;
                                    dots(ui, e.password.expose().chars().count().min(room));
                                    if w > 560.0 {
                                        kit::strength_meter(ui, e.password.expose());
                                    }
                                });
                            }
                            let others = match shared_with.len() {
                                0 => None,
                                1..=3 => Some(shared_with.join(", ")),
                                n => Some(format!("{} and {} more", shared_with[..2].join(", "), n - 2)),
                            };
                            if let Some(others) = others {
                                kit::note(ui, "triangle-alert", format!("Also used for {others}. If one leaks, they all do."), true);
                            } else if o.health.get(&e.id) == Some(&Issue::Weak) {
                                kit::note(ui, "triangle-alert", "Easy to guess. Edit it to generate a new one.", true);
                            }
                        },
                        |ui| {
                            if kit::key_chip(ui, k("R"), if reveal { "hide" } else { "show" }, false) {
                                acts.push(Act::Reveal);
                            }
                            if kit::key_chip_copied(ui, k("C"), "copy", e.url.is_empty(), done) {
                                acts.push(Act::CopyPass);
                            }
                        },
                    );
                }
                if let Some(Err(err)) = &totp {
                    let danger = ui.color(Token::Danger);
                    kit::kv_row(ui, "code", |ui| kit::wrap_text(ui, format!("This secret doesn't work: {err}"), 13.5, danger), |_| {});
                }
                if !e.url.is_empty() {
                    let (mut a, mut b) = (false, false);
                    let shown = e.url.trim_start_matches("https://").trim_end_matches('/');
                    kit::kv_row(ui, "website", |ui| a = kit::link(ui, ("url", e.id), shown, 15.0), |ui| b = kit::icon_button(ui, "pw-open", "arrow-up-right", "Open"));
                    if a || b {
                        acts.push(Act::OpenUrl);
                    }
                }
                if let Some(f) = &e.folder {
                    kit::kv_row(ui, "folder", |ui| kit::text(ui, kit::capital(f), TextRole::Body, Some(15.0), fg), |_| {});
                }
                if !e.tags.is_empty() {
                    kit::kv_row(ui, "tags", |ui| kit::text(ui, e.tags.join(", "), TextRole::Body, Some(15.0), fg), |_| {});
                }
                if !e.notes.is_empty() {
                    kit::kv_row(ui, "notes", |ui| kit::wrap_text(ui, e.notes.expose().to_owned(), 14.5, sec), |_| {});
                }
                if !e.history.is_empty() {
                    let mut copy_old = None;
                    kit::kv_row(
                        ui,
                        "history",
                        |ui| {
                            timeline(ui, &e);
                            if history_open {
                                for (i, h) in e.history.iter().enumerate() {
                                    ui.row().fill_width().gap(14).align(Align::Center).show(|ui| {
                                        ui.column().width(150.0).show(|ui| kit::small(ui, format!("Until {}", month(h.changed_at)), 13.0, sec));
                                        ui.column().fill_width().show(|ui| {
                                            if reveal { kit::code(ui, h.password.expose(), 13.0, fg) } else { dots(ui, 10) }
                                        });
                                        if kit::icon_button(ui, ("old", i), "copy", "Copy this old password") {
                                            copy_old = Some(i);
                                        }
                                    });
                                }
                            }
                        },
                        |ui| {
                            if kit::key_chip(ui, k("H"), if history_open { "hide" } else { "show" }, false) {
                                acts.push(Act::History);
                            }
                        },
                    );
                    if let Some(i) = copy_old {
                        acts.push(Act::CopyOld(i));
                    }
                }
            });
        });
    });
}

/// A hidden password.
fn dots(ui: &mut Ui, n: usize) {
    let c = ui.color(Token::Foreground);
    ui.leaf(
        Style::default(),
        vec2(n as f32 * 11.0, 14.0),
        None,
        Sense::NONE,
        CursorIcon::Default,
        Some(Box::new(move |cx, r| {
            for i in 0..n {
                cx.painter.circle(vec2(r.min.x + 3.0 + i as f32 * 11.0, r.center().y), 2.6, c, 0.0, Color::TRANSPARENT);
            }
        })),
    );
}

fn editor(ui: &mut Ui, o: &mut Open, fit: Fit, acts: &mut Vec<Act>) {
    let narrow = fit == Fit::Narrow;
    let mut confirm = o.pw.confirm_delete;
    let mut discard = o.pw.confirm_discard;
    let Some(d) = o.pw.draft.as_mut() else { return };
    let pad = Sides { left: if narrow { 16.0 } else { 40.0 }, right: if narrow { 16.0 } else { 40.0 }, top: 18.0, bottom: 28.0 };
    kit::panel(ui, |ui| {
        ui.scroll("pw-edit").show(|ui| {
            kit::panel_column(ui, 760.0, pad, |ui| {
                ui.column().fill_width().gap(14).show(|ui| {
                    ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                        let fg = ui.color(Token::Foreground);
                        kit::text(ui, if d.is_new { "New login" } else { "Edit login" }, TextRole::Heading2, None, fg);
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
                    let err = d.error.clone();
                    let title_r = ui.text_input(&mut d.entry.title).label("Title").placeholder("GitHub").error(err).fill_width().id("ed-title").show();
                    if d.focus > 0 {
                        ui.request_focus(title_r.id);
                        d.focus -= 1;
                        ui.request_repaint_after(0.0);
                    }
                    ui.text_input(&mut d.entry.username).label("Username").placeholder("name or email").fill_width().id("ed-user");
                    ui.row().fill_width().gap(8).align(Align::End).show(|ui| {
                        ui.column().fill_width().show(|ui| {
                            ui.password_input(&mut d.password).label("Password").fill_width().id("ed-pass");
                        });
                        if kit::key_chip(ui, &kit::cmd("G"), "generator", false) {
                            acts.push(Act::Generate);
                        }
                    });
                    if !d.password.is_empty() {
                        ui.row().gap(10).align(Align::Center).show(|ui| kit::strength_meter(ui, &d.password));
                    }
                    ui.text_input(&mut d.entry.url).label("Website").placeholder("https://").fill_width().id("ed-url");
                    let totp_err = (!d.totp.trim().is_empty()).then(|| Totp::parse(&d.totp).err().map(|e| e.to_string())).flatten();
                    ui.text_input(&mut d.totp)
                        .label("One-time code secret")
                        .placeholder("otpauth://totp/… or a base32 secret")
                        .helper("Optional. Paste the setup key or otpauth link.")
                        .error(totp_err)
                        .mono()
                        .fill_width()
                        .id("ed-totp");
                    ui.row().fill_width().gap(12).show(|ui| {
                        ui.column().fill_width().show(|ui| {
                            ui.text_input(&mut d.folder).label("Folder").placeholder("work").fill_width().id("ed-folder");
                        });
                        ui.column().fill_width().show(|ui| {
                            ui.tag_input(&mut d.entry.tags).label("Tags").placeholder("add a tag").lowercase(true);
                        });
                    });
                    ui.text_area(&mut d.notes).label("Notes").rows(3, 10).fill_width();
                    ui.switch("Favorite", &mut d.entry.favorite);
                });
            });
        });
    });
    let title = d.entry.title.clone();
    let mut do_delete = false;
    ui.dialog("delete-entry", &mut confirm)
        .title(format!("Delete “{title}”?"))
        .description("It's removed from the vault. The previous vault file stays in the rolling .bak copies until three more saves.")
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
    ui.dialog("discard-entry", &mut discard)
        .title("Discard unsaved changes?")
        .description("Your edits to this password haven't been saved yet.")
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
    o.pw.confirm_delete = confirm;
    o.pw.confirm_discard = discard;
    if ui.key_pressed(Key::Escape) && !confirm && !discard {
        acts.push(Act::Cancel);
    }
    if ui.modifiers().command() && ui.key_pressed_cmd_enter() {
        acts.push(Act::Save);
    }
}

pub fn view(ui: &mut Ui, app: &mut App, fit: Fit) {
    let hints = app.settings.key_hints;
    let fills = app.opens_and_fills;
    let translucent = app.applied_translucent;
    let mut acts = Vec::new();
    let now = ui.time();
    {
        let Some(o) = app.open_mut() else { return };
        if o.pw.shown_at == 0.0 {
            o.pw.shown_at = now;
        }
        let idx = visible(o);
        if o.pw.selected.is_none_or(|s| o.vault.entry(s).is_none()) && o.pw.draft.as_ref().is_none_or(|d| !d.is_new) {
            o.pw.selected = idx.first().map(|&i| o.vault.entries[i].id);
        }
        let editing = o.pw.draft.is_some();
        let show_list = fit != Fit::Narrow || !o.pw.detail;
        let show_detail = fit != Fit::Narrow || o.pw.detail;
        ui.row().fill().show(|ui| {
            if show_list {
                list(ui, o, fit, translucent, &idx, &mut acts);
            }
            if show_detail {
                if editing { editor(ui, o, fit, &mut acts) } else { detail(ui, o, fit, &mut acts, hints, fills) }
            }
        });
        // Keyboard: only when no text field has focus (ui.shortcut checks that).
        if !editing {
            let (a, b) = split(o, &idx);
            let idx: Vec<usize> = a.into_iter().chain(b).collect();
            if ui.shortcut(Key::Enter) {
                acts.push(Act::Go);
            }
            let pos = o.pw.selected.and_then(|s| idx.iter().position(|&i| o.vault.entries[i].id == s));
            if ui.shortcut(Key::ArrowDown)
                && let Some(&i) = idx.get(pos.map_or(0, |p| (p + 1).min(idx.len().saturating_sub(1))))
            {
                o.pw.scroll_to_selected = true;
                acts.push(Act::Select(o.vault.entries[i].id));
            }
            if ui.shortcut(Key::ArrowUp)
                && let Some(&i) = idx.get(pos.map_or(0, |p| p.saturating_sub(1)))
            {
                o.pw.scroll_to_selected = true;
                acts.push(Act::Select(o.vault.entries[i].id));
            }
            for (key, act) in [
                ('c', Act::CopyPass),
                ('u', Act::CopyUser),
                ('t', Act::CopyCode),
                ('r', Act::Reveal),
                ('o', Act::OpenUrl),
                ('e', Act::Edit),
                ('f', Act::Favorite),
                ('h', Act::History),
            ] {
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
    let copy = |ui: &mut Ui, app: &mut App, value: String, what: &str, key: &'static str| {
        if value.is_empty() {
            return;
        }
        match app.copy(&value, what) {
            Ok(()) => {
                if let Some(o) = app.open_mut() {
                    o.pw.copied = Some((key, now));
                }
                // The countdown in the corner says the rest.
                if app.settings.clipboard_clear_s == 0 {
                    ui.toast(Toast::new(format!("{} copied", kit::capital(what))));
                }
            }
            Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
        }
    };
    let selected = app.open().and_then(|o| o.pw.selected.and_then(|s| o.vault.entry(s).cloned()));
    match act {
        Act::Select(id) => {
            if let Some(o) = app.open_mut() {
                if o.pw.selected != Some(id) {
                    o.pw.reveal = false;
                    o.pw.revealed_at = None;
                    o.pw.history_open = false;
                    o.pw.copied = None;
                }
                o.pw.selected = Some(id);
                o.pw.detail = true;
            }
        }
        Act::Back => {
            if let Some(o) = app.open_mut() {
                o.pw.detail = false;
                o.pw.shown_at = now;
            }
        }
        Act::CopyUser => {
            if let Some(e) = selected {
                copy(ui, app, e.username.clone(), "username", "user");
            }
        }
        Act::CopyPass => {
            if let Some(e) = selected {
                copy(ui, app, e.password.expose().to_owned(), "password", "pass");
            }
        }
        Act::CopyCode => {
            if let Some(t) = selected.and_then(|e| Totp::parse(e.totp.expose()).ok()) {
                copy(ui, app, t.now().0, "code", "code");
            }
        }
        Act::CopyOld(i) => {
            if let Some(h) = selected.and_then(|e| e.history.get(i).cloned()) {
                copy(ui, app, h.password.expose().to_owned(), "old password", "old");
            }
        }
        Act::OpenUrl => {
            if let Some(e) = selected.filter(|e| !e.url.is_empty())
                && let Err(err) = crate::util::open_url(&e.url)
            {
                ui.toast(Toast::new("Couldn't open the website").description(err).danger());
            }
        }
        Act::Go => {
            let Some(e) = selected else { return };
            if app.opens_and_fills && !e.url.is_empty() {
                app.browsers.expect(e.id);
            } else {
                copy(ui, app, e.password.expose().to_owned(), "password", "pass");
            }
            if !e.url.is_empty() {
                apply(ui, app, Act::OpenUrl, now);
            }
        }
        Act::ClearFilters => {
            if let Some(o) = app.open_mut() {
                o.pw.folder = None;
                o.pw.tag = None;
                o.pw.filter = 0;
                o.pw.query.clear();
                o.pw.shown_at = now;
            }
        }
        Act::Import => super::backups::start_import(app),
        Act::Reveal => {
            if let Some(o) = app.open_mut() {
                o.pw.reveal = !o.pw.reveal;
                o.pw.revealed_at = o.pw.reveal.then_some(now);
            }
        }
        Act::History => {
            if let Some(o) = app.open_mut() {
                o.pw.history_open = !o.pw.history_open;
            }
        }
        Act::Favorite => {
            if let Some(o) = app.open_mut()
                && let Some(e) = o.pw.selected.and_then(|s| o.vault.entry_mut(s))
            {
                e.favorite = !e.favorite;
                e.touch();
            }
            app.persist();
        }
        Act::Edit => {
            if let (Some(e), Some(o)) = (selected, app.open_mut()) {
                o.pw.draft = Some(Draft::of(&e, false));
                o.pw.confirm_discard = false;
            }
        }
        Act::New => new_entry(app),
        Act::Generate => app.generator.show(true),
        Act::Cancel => {
            if let Some(o) = app.open_mut() {
                if o.pw.draft.as_ref().is_some_and(Draft::is_dirty) {
                    o.pw.confirm_discard = true;
                } else if o.pw.draft.take().is_some_and(|d| d.is_new) {
                    o.pw.selected = None;
                }
            }
        }
        Act::ForceCancel => {
            if let Some(o) = app.open_mut() {
                o.pw.confirm_discard = false;
                if o.pw.draft.take().is_some_and(|d| d.is_new) {
                    o.pw.selected = None;
                }
            }
        }
        Act::AskDelete => {
            if let Some(o) = app.open_mut() {
                o.pw.confirm_delete = true;
            }
        }
        Act::Delete => {
            if let Some(o) = app.open_mut()
                && let Some(d) = o.pw.draft.take()
            {
                o.vault.remove_entry(d.entry.id);
                o.pw.selected = None;
            }
            app.persist();
        }
        Act::Save => {
            let Some(o) = app.open_mut() else { return };
            let Some(d) = o.pw.draft.as_mut() else { return };
            if d.entry.title.trim().is_empty() {
                d.error = Some("Give it a title.".into());
                return;
            }
            if !d.totp.trim().is_empty() && Totp::parse(&d.totp).is_err() {
                return;
            }
            let d = o.pw.draft.take().unwrap();
            let mut e = d.entry;
            e.title = e.title.trim().to_owned();
            let folder = d.folder.trim().trim_end_matches('/').to_owned();
            e.folder = (!folder.is_empty()).then_some(folder);
            e.notes = Hidden::new(d.notes.as_str());
            e.totp = Hidden::new(d.totp.trim());
            let original = o.vault.entry(e.id).cloned();
            match original {
                Some(orig) => {
                    e.password = orig.password.clone();
                    e.history = orig.history.clone();
                    e.set_password(Hidden::new(d.password.as_str()));
                    e.touch();
                    if let Some(slot) = o.vault.entry_mut(e.id) {
                        *slot = e;
                    }
                }
                None => {
                    e.password = Hidden::new(d.password.as_str());
                    let id = e.id;
                    o.vault.entries.push(e);
                    o.pw.selected = Some(id);
                }
            }
            app.persist();
        }
    }
}

/// `⌘/Ctrl+Enter`: lumen reports Enter with the command modifier in `keys`,
/// which `key_pressed` filters out, so look at the raw state instead.
trait CmdEnter {
    fn key_pressed_cmd_enter(&self) -> bool;
}

impl CmdEnter for Ui {
    fn key_pressed_cmd_enter(&self) -> bool {
        self.key_down(Key::Enter)
    }
}
