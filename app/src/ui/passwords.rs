//! Passwords: list, detail, edit.

use std::collections::HashMap;

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Color, Ease, Justify, Key, Sides, TextRole, Token, Ui, vec2};
use uuid::Uuid;
use wardlight_vault::generator::{self, Recipe, Strength};
use wardlight_vault::search;
use wardlight_vault::totp::Totp;
use wardlight_vault::{Entry, Hidden};

use super::{Fit, kit};
use crate::state::{App, Draft, Open};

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
    Save,
    Cancel,
    AskDelete,
    Delete,
    Generate,
    Tag(String),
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
                _ => true,
            }
    });
    if o.pw.query.trim().is_empty() {
        search::sort(&v.entries, &mut idx, o.pw.sort_by(), true);
    }
    idx
}

fn initial(title: &str) -> String {
    title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "·".into())
}

/// One list row: ring glyph, title, mono subtitle, flags.
fn entry_row(ui: &mut Ui, e: &Entry, selected: bool, reused: bool, appear: f32) -> bool {
    let id = ui.make_id(("entry", e.id));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.2, Ease::Out);
    let sel = ui.fade(id, 1, selected, 0.14, 0.14, Ease::Out);
    let (hov, sel_c) = (ui.color(Token::Hover), ui.color(Token::Accent).with_alpha(0.10));
    let offset = vec2(0.0, (1.0 - appear) * 8.0);
    ui.column().fill_width().layer(appear, offset).show(|ui| {
        ui.begin(
            Style { dir: Dir::Row, width: Size::FILL, pad: Sides::xy(10.0, 8.0), gap: 11.0, align: Align::Center, ..Style::default() },
            Some(id),
            Sense::CLICK,
            CursorIcon::Pointer,
            false,
            Some(Box::new(move |cx, r| {
                let fill = Color::TRANSPARENT.mix(hov, hover).mix(sel_c, sel);
                cx.painter.rrect(r, Corners::all(10.0), fill, 0.0, Color::TRANSPARENT);
            })),
        );
        kit::ring_glyph(ui, &initial(&e.title), None, 34.0, sel);
        ui.column().fill_width().gap(1).show(|ui| {
            let fg = ui.color(Token::Foreground);
            let st = ui.text_style(TextRole::BodyStrong);
            ui.text_leaf(
                if e.title.is_empty() { "Untitled".to_owned() } else { e.title.clone() },
                st,
                fg,
                false,
                true,
                Style { width: Size::FILL, ..Style::default() },
            );
            let sub = if e.username.is_empty() { e.domain().to_owned() } else { e.username.clone() };
            let muted = ui.color(Token::TextMuted);
            let mut ms = ui.text_style(TextRole::Mono);
            ms.size = 11.5;
            ms.line_height = 16.0;
            ui.text_leaf(sub, ms, muted, false, true, Style { width: Size::FILL, ..Style::default() });
        });
        let muted = ui.color(Token::TextMuted);
        let danger = ui.color(Token::Danger);
        if reused {
            kit::mono(ui, "reused", 10.5, danger);
        } else {
            let mut flags = String::new();
            if !e.totp.is_empty() {
                flags.push_str("2fa");
            }
            if e.favorite {
                flags.push_str(if flags.is_empty() { "★" } else { " ★" });
            }
            if !flags.is_empty() {
                kit::mono(ui, flags, 10.5, muted);
            }
        }
        ui.end();
    });
    ix.clicked
}

fn list(ui: &mut Ui, o: &mut Open, fit: Fit, idx: &[usize], reused: &HashMap<String, usize>, acts: &mut Vec<Act>, hints: bool) {
    let width = match fit {
        Fit::Wide => Some(330.0),
        Fit::Medium => Some(290.0),
        Fit::Narrow => None,
    };
    let now = ui.time();
    let col = ui.column().fill_height().pad(Sides { left: 6.0, right: 8.0, top: 10.0, bottom: 6.0 }).gap(8);
    let col = match width {
        Some(w) => col.width(w),
        None => col.fill_width(),
    };
    let total = o.vault.entries.len();
    col.show(|ui| {
        ui.row().fill_width().pad(Sides::xy(8.0, 0.0)).align(Align::Center).show(|ui| {
            let fg = ui.color(Token::Foreground);
            let title =
                o.pw.folder
                    .as_ref()
                    .map(|f| format!("{f}/"))
                    .or(o.pw.tag.as_ref().map(|t| format!("#{t}")))
                    .unwrap_or_else(|| "Passwords".into());
            kit::text(ui, title, TextRole::Heading2, None, fg);
            ui.spacer();
            if kit::key_chip(ui, if cfg!(target_os = "macos") { "⌘N" } else { "Ctrl+N" }, "new", false) {
                acts.push(Act::New);
            }
        });
        ui.row().fill_width().pad(Sides::xy(8.0, 0.0)).show(|ui| {
            ui.search_field(&mut o.pw.query).placeholder(format!("filter {total} items")).cmd_key('f').fill_width().id("pw-search");
        });
        ui.row().fill_width().pad(Sides::xy(8.0, 0.0)).gap(8).align(Align::Center).show(|ui| {
            ui.segmented(&mut o.pw.filter, &[(0, "All"), (1, "Favorites"), (2, "2FA")]);
            ui.spacer();
            let labels = ["title", "updated", "created"];
            if kit::key_chip(ui, "↕", labels[o.pw.sort as usize % 3], false) {
                o.pw.sort = (o.pw.sort + 1) % 3;
            }
        });
        if idx.is_empty() {
            ui.column().fill().justify(Justify::Center).show(|ui| {
                if total == 0 {
                    ui.empty_state("key", "No passwords yet")
                        .description("Add your first one with ⌘N, or import from Bitwarden or a CSV file in Backups.")
                        .compact()
                        .show();
                } else {
                    ui.empty_state("search", "Nothing matches")
                        .description("Try fewer words, or clear the folder and tag filters.")
                        .compact()
                        .show();
                }
            });
            return;
        }
        ui.scroll("pw-list").show(|ui| {
            ui.column().fill_width().gap(2).show(|ui| {
                for (n, &i) in idx.iter().enumerate() {
                    let e = &o.vault.entries[i];
                    let t = (((now - o.pw.shown_at) as f32 - n.min(14) as f32 * 0.03) / 0.28).clamp(0.0, 1.0);
                    let appear = if ui.reduced_motion() { 1.0 } else { 1.0 - (1.0 - t).powi(3) };
                    if appear < 1.0 {
                        ui.request_repaint_after(1.0 / 60.0);
                    }
                    let is_reused = !e.password.is_empty() && reused.get(e.password.expose()).copied().unwrap_or(0) > 1;
                    if entry_row(ui, e, o.pw.selected == Some(e.id), is_reused, appear) {
                        acts.push(Act::Select(e.id));
                    }
                }
            });
        });
        if hints {
            let c = ui.color(Token::TextMuted);
            ui.row().pad(Sides::xy(8.0, 4.0)).show(|ui| kit::mono(ui, "↑↓ move · C copy · U user · T code · E edit", 11.0, c));
        }
    });
}

fn strength_meter(ui: &mut Ui, pw: &str) {
    let bits = generator::estimate_bits(pw);
    let s = generator::strength(pw);
    let on = ((bits / 15.0).round() as usize).clamp(1, 8);
    let color = match s {
        Strength::VeryWeak | Strength::Weak => ui.color(Token::Danger),
        Strength::Fair => ui.color(Token::Warning),
        _ => ui.color(Token::Success),
    };
    kit::dither_meter(ui, 8, on, color, vec2(9.0, 9.0));
    let c = ui.color(Token::TextMuted);
    kit::mono(ui, format!("{} bits", bits.round() as u32), 11.0, c);
}

fn detail(ui: &mut Ui, o: &mut Open, fit: Fit, acts: &mut Vec<Act>, hints: bool) {
    let Some(id) = o.pw.selected else {
        kit::panel(ui, |ui| {
            ui.column().fill().justify(Justify::Center).show(|ui| {
                ui.empty_state("key", "Nothing selected").description("Pick an item from the list.").show();
            });
        });
        return;
    };
    let Some(e) = o.vault.entry(id).cloned() else { return };
    let reveal = o.pw.reveal;
    let history_open = o.pw.history_open;
    let narrow = fit == Fit::Narrow;
    let k = |s: &'static str| if hints { s } else { "" };
    kit::panel(ui, |ui| {
        ui.scroll("pw-detail").show(|ui| {
            ui.column()
                .fill_width()
                .pad(Sides { left: if narrow { 16.0 } else { 40.0 }, right: if narrow { 16.0 } else { 40.0 }, top: 14.0, bottom: 28.0 })
                .show(|ui| {
                    ui.row().fill_width().gap(6).align(Align::Center).show(|ui| {
                        if narrow && ui.button("Passwords").ghost().small().icon("chevron-left").clicked() {
                            acts.push(Act::Back);
                        }
                        ui.spacer();
                        if kit::key_chip(ui, k("F"), if e.favorite { "★ favorite" } else { "☆ favorite" }, false) {
                            acts.push(Act::Favorite);
                        }
                        if kit::key_chip(ui, k("E"), "edit", false) {
                            acts.push(Act::Edit);
                        }
                    });
                    // Hero.
                    ui.column().fill_width().align(Align::Center).gap(4).pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 20.0 }).show(
                        |ui| {
                            kit::ring_glyph(ui, &initial(&e.title), None, 62.0, 1.0);
                            let fg = ui.color(Token::Foreground);
                            ui.row()
                                .pad(Sides { left: 0.0, right: 0.0, top: 10.0, bottom: 0.0 })
                                .show(|ui| kit::text(ui, e.title.clone(), TextRole::Heading1, None, fg));
                            let muted = ui.color(Token::TextMuted);
                            let mut sub = e.domain().to_owned();
                            if let Some(f) = &e.folder {
                                sub = if sub.is_empty() { format!("{f}/") } else { format!("{sub} · {f}/") };
                            }
                            if !sub.is_empty() {
                                kit::mono(ui, sub, 12.0, muted);
                            }
                        },
                    );
                    let fg = ui.color(Token::Foreground);
                    let muted = ui.color(Token::TextMuted);
                    if !e.username.is_empty() {
                        kit::kv_row(
                            ui,
                            "user",
                            |ui| kit::text(ui, e.username.clone(), TextRole::Body, Some(14.5), fg),
                            |ui| {
                                if kit::key_chip(ui, k("U"), "copy", false) {
                                    acts.push(Act::CopyUser);
                                }
                            },
                        );
                    }
                    if !e.password.is_empty() {
                        kit::kv_row(
                            ui,
                            "password",
                            |ui| {
                                ui.row().gap(14).align(Align::Center).show(|ui| {
                                    if reveal {
                                        kit::mono(ui, e.password.expose(), 14.0, fg);
                                    } else {
                                        kit::mono(ui, format!("hidden · {} chars", e.password.expose().chars().count()), 13.0, muted);
                                    }
                                    strength_meter(ui, e.password.expose());
                                });
                            },
                            |ui| {
                                if kit::key_chip(ui, k("R"), if reveal { "hide" } else { "reveal" }, false) {
                                    acts.push(Act::Reveal);
                                }
                                if kit::key_chip(ui, k("C"), "copy", true) {
                                    acts.push(Act::CopyPass);
                                }
                            },
                        );
                    }
                    if !e.totp.is_empty() {
                        match Totp::parse(e.totp.expose()) {
                            Ok(t) => {
                                let (code, left) = t.now();
                                let shown = if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code };
                                let core = kit::core(ui);
                                let period = t.period as f32;
                                kit::kv_row(
                                    ui,
                                    "code",
                                    |ui| {
                                        ui.row().gap(16).align(Align::Center).show(|ui| {
                                            kit::text(ui, shown, TextRole::Mono, Some(34.0), fg);
                                            kit::tick_ring(ui, 46.0, left as f32 / period * 30.0, core, Some(left.to_string()), 0.0);
                                        });
                                    },
                                    |ui| {
                                        if kit::key_chip(ui, k("T"), "copy", false) {
                                            acts.push(Act::CopyCode);
                                        }
                                    },
                                );
                                ui.request_repaint_after(1.0);
                            }
                            Err(err) => {
                                let danger = ui.color(Token::Danger);
                                kit::kv_row(ui, "code", |ui| kit::mono(ui, format!("invalid secret: {err}"), 12.0, danger), |_| {});
                            }
                        }
                    }
                    if !e.url.is_empty() {
                        let acc = ui.color(Token::Accent);
                        kit::kv_row(
                            ui,
                            "url",
                            |ui| kit::text(ui, e.url.clone(), TextRole::Body, Some(14.5), acc),
                            |ui| {
                                if kit::key_chip(ui, k("O"), "open", false) {
                                    acts.push(Act::OpenUrl);
                                }
                            },
                        );
                    }
                    if !e.tags.is_empty() {
                        kit::kv_row(
                            ui,
                            "tags",
                            |ui| {
                                ui.row().gap(6).show(|ui| {
                                    for t in &e.tags {
                                        if kit::key_chip(ui, "", &format!("#{t}"), false) {
                                            acts.push(Act::Tag(t.clone()));
                                        }
                                    }
                                });
                            },
                            |_| {},
                        );
                    }
                    if !e.notes.is_empty() {
                        let sec = ui.color(Token::TextSecondary);
                        kit::kv_row(ui, "notes", |ui| kit::para(ui, e.notes.expose().to_owned(), sec), |_| {});
                    }
                    if !e.history.is_empty() {
                        let last = wardlight_vault::time::to_rfc3339(e.history[0].changed_at);
                        let mut copy_old = None;
                        kit::kv_row(
                            ui,
                            "history",
                            |ui| {
                                kit::mono(ui, format!("{} previous · changed {}", e.history.len(), &last[..10]), 12.5, muted);
                                if history_open {
                                    for (i, h) in e.history.iter().enumerate() {
                                        ui.row().gap(10).align(Align::Center).show(|ui| {
                                            let when = wardlight_vault::time::to_rfc3339(h.changed_at);
                                            kit::mono(
                                                ui,
                                                format!(
                                                    "{}  {}",
                                                    &when[..10],
                                                    if reveal { h.password.expose().to_owned() } else { "•".repeat(10) }
                                                ),
                                                12.0,
                                                muted,
                                            );
                                            if kit::key_chip(ui, "", "copy", false) {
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
                    let line = ui.color(Token::BorderSubtle);
                    let _ = line;
                    let created = wardlight_vault::time::to_rfc3339(e.created_at);
                    let updated = wardlight_vault::time::to_rfc3339(e.updated_at);
                    ui.row().pad(Sides { left: 0.0, right: 0.0, top: 14.0, bottom: 0.0 }).show(|ui| {
                        kit::mono(ui, format!("created {} · updated {}", &created[..10], &updated[..10]), 11.0, muted);
                    });
                });
        });
    });
}

fn editor(ui: &mut Ui, o: &mut Open, fit: Fit, acts: &mut Vec<Act>) {
    let narrow = fit == Fit::Narrow;
    let mut confirm = o.pw.confirm_delete;
    let Some(d) = o.pw.draft.as_mut() else { return };
    kit::panel(ui, |ui| {
        ui.scroll("pw-edit").show(|ui| {
            ui.column()
                .fill_width()
                .gap(14)
                .pad(Sides { left: if narrow { 16.0 } else { 40.0 }, right: if narrow { 16.0 } else { 40.0 }, top: 18.0, bottom: 28.0 })
                .show(|ui| {
                    ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                        let fg = ui.color(Token::Foreground);
                        kit::text(ui, if d.is_new { "New password" } else { "Edit" }, TextRole::Heading2, None, fg);
                        ui.spacer();
                        if !d.is_new && kit::key_chip(ui, "", "delete", false) {
                            acts.push(Act::AskDelete);
                        }
                        if kit::key_chip(ui, "esc", "cancel", false) {
                            acts.push(Act::Cancel);
                        }
                        if kit::key_chip(ui, if cfg!(target_os = "macos") { "⌘↵" } else { "Ctrl+↵" }, "save", true) {
                            acts.push(Act::Save);
                        }
                    });
                    let err = d.error.clone();
                    ui.text_input(&mut d.entry.title).label("Title").placeholder("GitHub").error(err).fill_width().id("ed-title");
                    ui.text_input(&mut d.entry.username).label("Username").placeholder("name or email").fill_width().id("ed-user");
                    ui.row().fill_width().gap(8).align(Align::End).show(|ui| {
                        ui.column().fill_width().show(|ui| {
                            ui.password_input(&mut d.password).label("Password").strength(true).fill_width().id("ed-pass");
                        });
                        if kit::key_chip(ui, "", "generate", false) {
                            acts.push(Act::Generate);
                        }
                    });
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
    let title = d.entry.title.clone();
    let mut do_delete = false;
    ui.dialog("delete-entry", &mut confirm)
        .title(format!("Delete “{title}”?"))
        .description("It's removed from the vault. The previous vault file stays in the rolling .bak copies until three more saves.")
        .width(420.0)
        .show(|ui| {
            ui.row().fill_width().gap(8).show(|ui| {
                ui.spacer();
                if ui.button("Delete").danger().clicked() {
                    do_delete = true;
                }
            });
        });
    if do_delete {
        acts.push(Act::Delete);
        confirm = false;
    }
    o.pw.confirm_delete = confirm;
    if ui.key_pressed(Key::Escape) && !confirm {
        acts.push(Act::Cancel);
    }
    if ui.modifiers().command() && ui.key_pressed_cmd_enter() {
        acts.push(Act::Save);
    }
}

pub fn view(ui: &mut Ui, app: &mut App, fit: Fit) {
    let hints = app.settings.key_hints;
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
        let mut reused: HashMap<String, usize> = HashMap::new();
        for e in &o.vault.entries {
            if !e.password.is_empty() {
                *reused.entry(e.password.expose().to_owned()).or_default() += 1;
            }
        }
        let editing = o.pw.draft.is_some();
        let show_list = fit != Fit::Narrow || !o.pw.detail;
        let show_detail = fit != Fit::Narrow || o.pw.detail;
        ui.row().fill().show(|ui| {
            if show_list {
                list(ui, o, fit, &idx, &reused, &mut acts, hints && fit == Fit::Wide);
            }
            if show_detail {
                if editing { editor(ui, o, fit, &mut acts) } else { detail(ui, o, fit, &mut acts, hints) }
            }
        });
        reused.clear();
        // Keyboard: only when no text field has focus (ui.shortcut checks that).
        if !editing {
            let pos = o.pw.selected.and_then(|s| idx.iter().position(|&i| o.vault.entries[i].id == s));
            if ui.shortcut(Key::ArrowDown)
                && let Some(&i) = idx.get(pos.map_or(0, |p| (p + 1).min(idx.len().saturating_sub(1))))
            {
                acts.push(Act::Select(o.vault.entries[i].id));
            }
            if ui.shortcut(Key::ArrowUp)
                && let Some(&i) = idx.get(pos.map_or(0, |p| p.saturating_sub(1)))
            {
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
    let copy = |ui: &mut Ui, app: &mut App, value: String, what: &str| {
        if value.is_empty() {
            return;
        }
        match app.copy(&value, what) {
            Ok(()) => {}
            Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
        }
    };
    let selected = app.open().and_then(|o| o.pw.selected.and_then(|s| o.vault.entry(s).cloned()));
    match act {
        Act::Select(id) => {
            if let Some(o) = app.open_mut() {
                if o.pw.selected != Some(id) {
                    o.pw.reveal = false;
                    o.pw.history_open = false;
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
                copy(ui, app, e.username.clone(), "username");
            }
        }
        Act::CopyPass => {
            if let Some(e) = selected {
                copy(ui, app, e.password.expose().to_owned(), "password");
            }
        }
        Act::CopyCode => {
            if let Some(t) = selected.and_then(|e| Totp::parse(e.totp.expose()).ok()) {
                copy(ui, app, t.now().0, "code");
            }
        }
        Act::CopyOld(i) => {
            if let Some(h) = selected.and_then(|e| e.history.get(i).cloned()) {
                copy(ui, app, h.password.expose().to_owned(), "old password");
            }
        }
        Act::OpenUrl => {
            if let Some(e) = selected.filter(|e| !e.url.is_empty())
                && let Err(err) = crate::util::open_url(&e.url)
            {
                ui.toast(Toast::new("Couldn't open the website").description(err).danger());
            }
        }
        Act::Tag(t) => {
            if let Some(o) = app.open_mut() {
                o.pw.tag = Some(t);
                o.pw.folder = None;
                o.pw.detail = false;
                o.pw.shown_at = now;
            }
        }
        Act::Reveal => {
            if let Some(o) = app.open_mut() {
                o.pw.reveal = !o.pw.reveal;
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
            }
        }
        Act::New => new_entry(app),
        Act::Generate => {
            if let Some(d) = app.open_mut().and_then(|o| o.pw.draft.as_mut()) {
                *d.password = generator::generate(&Recipe::default()).expose().to_owned();
            }
        }
        Act::Cancel => {
            if let Some(o) = app.open_mut()
                && o.pw.draft.take().is_some_and(|d| d.is_new)
            {
                o.pw.selected = None;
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
