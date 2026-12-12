//! Unlock and first-run screens, with the ward animation and the dithered band.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Size, Style};
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Align, Color, Justify, Key, Rect, Sides, TextRole, Token, Ui, vec2};

use super::kit;
use crate::state::{App, Phase, Ward};

/// Paints the ward: 30 ticks around the shield, animated by `app.ward`.
fn ward(ui: &mut Ui, app: &mut App, size: f32) {
    let now = ui.time();
    let calm = ui.reduced_motion();
    let border = ui.color(Token::Border);
    let accent = ui.color(Token::Accent);
    let danger = ui.color(Token::Danger);
    let (rim, core) = (kit::rim(ui), kit::core(ui));
    // (lit ticks, their color, horizontal shake, mark alpha)
    let (lit, color, shift, alpha) = match app.ward {
        Ward::Rest => {
            if calm {
                (0.0, border, 0.0, 1.0)
            } else {
                // A slow breath: the ring leans toward the accent and back every
                // 5 s. It settles 10 s after the last input, so an idle lock
                // screen doesn't redraw (each frame repaints the dithered band).
                let idle = app.activity.get().elapsed().as_secs_f32();
                let amp = ((10.0 - idle) / 2.0).clamp(0.0, 1.0);
                let b = 0.5 - 0.5 * (now as f32 * std::f32::consts::TAU / 5.0).cos();
                if amp > 0.0 {
                    ui.request_repaint_after(1.0 / 30.0);
                }
                (30.0, border.mix(accent, 0.08 + 0.22 * b * amp), 0.0, 1.0)
            }
        }
        Ward::Deriving { since } => {
            let t = (now - since) as f32;
            ui.request_repaint_after(1.0 / 60.0);
            if calm { (15.0, core, 0.0, 1.0) } else { ((t * 42.0) % 34.0, core, 0.0, 1.0) }
        }
        Ward::Fail { since } => {
            let t = (now - since) as f32;
            if t > 0.8 {
                app.ward = Ward::Rest;
                (0.0, border, 0.0, 1.0)
            } else {
                ui.request_repaint_after(1.0 / 60.0);
                let shake = if calm { 0.0 } else { 9.0 * (t * 46.0).sin() * (-t * 6.5).exp() };
                (30.0, danger.mix(border, (t / 0.8).min(1.0)), shake, 0.55 + 0.45 * (t / 0.8))
            }
        }
        Ward::Success { since } => {
            let t = (now - since) as f32;
            ui.request_repaint_after(1.0 / 60.0);
            (if calm { 30.0 } else { (t * 90.0).min(30.0) }, core, 0.0, 1.0)
        }
    };
    ui.leaf(
        Style::default(),
        vec2(size, size),
        None,
        Sense::NONE,
        CursorIcon::Default,
        Some(Box::new(move |cx, r| {
            let c = r.center() + vec2(shift, 0.0);
            let (r1, r2) = (size * 0.36, size * 0.47);
            for i in 0..30 {
                let a = i as f32 / 30.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let d = vec2(a.cos(), a.sin());
                let on = (lit - i as f32).clamp(0.0, 1.0);
                cx.painter.polyline(&[c + d * r1, c + d * r2], 2.5, border.mix(color, on));
            }
            kit::paint_mark(cx.painter, c, size * 0.5 / 64.0, rim, core, alpha);
        })),
    );
}

/// A flat dithered band along the bottom: one color, one density, a
/// stepped skyline edge. No gradients.
fn band(ui: &mut Ui) {
    let color = ui.color(Token::Accent).with_alpha(0.16);
    ui.leaf(
        Style { width: Size::FILL, ..Style::default() },
        vec2(0.0, 90.0),
        None,
        Sense::NONE,
        CursorIcon::Default,
        Some(Box::new(move |cx, r| {
            let w = r.width();
            // Piecewise-linear ridge (fractions of the band height).
            let ridge = [(0.0, 0.70), (0.14, 0.40), (0.30, 0.62), (0.48, 0.30), (0.66, 0.55), (0.82, 0.25), (1.0, 0.45)];
            let h_at = |x: f32| {
                let f = x / w;
                let i = ridge.iter().position(|p| p.0 >= f).unwrap_or(ridge.len() - 1).max(1);
                let (a, b) = (ridge[i - 1], ridge[i]);
                let t = ((f - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
                a.1 + (b.1 - a.1) * t
            };
            let mut x = r.min.x;
            while x < r.max.x {
                let top = r.min.y + r.height() * h_at(x - r.min.x);
                let top = (top / 4.0).floor() * 4.0;
                kit::dither(cx.painter, Rect { min: vec2(x, top), max: vec2((x + 4.0).min(r.max.x), r.max.y) }, color);
                x += 4.0;
            }
        })),
    );
}

fn hints(ui: &mut Ui, items: &[&str]) {
    let c = ui.color(Token::TextMuted);
    kit::mono(ui, items.join("  ·  "), 11.0, c);
}

fn lock_status_bar(ui: &mut Ui, path: &std::path::Path, demo: bool) {
    let line = ui.color(Token::BorderSubtle);
    let muted = ui.color(Token::TextMuted);
    let core = kit::core(ui);
    ui.begin(
        Style {
            dir: lumen_gpui::lumen_core::layout::Dir::Row,
            width: Size::FILL,
            height: Size::Fixed(28.0),
            pad: Sides::xy(14.0, 0.0),
            gap: 10.0,
            align: Align::Center,
            ..Style::default()
        },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line))),
    );
    kit::status_dot(ui, core);
    kit::mono(ui, if demo { "locked · demo vault" } else { "locked" }, 11.0, muted);
    ui.spacer();
    kit::mono(ui, super::keys::tilde(path), 11.0, muted);
    ui.end();
}

pub fn unlock(ui: &mut Ui, app: &mut App) {
    // With fingerprint unlock on, the keychain key is only reachable through
    // the sensor: no plain keychain button, even when the sensor is missing.
    let keychain = app.keychain_available() && !app.biometric_gate();
    let bio = app.biometric();
    let busy = matches!(app.ward, Ward::Deriving { .. } | Ward::Success { .. });
    let waiting = matches!(&app.phase, Phase::Locked(f) if f.bio.is_some());
    // Ask once by itself when the lock screen shows in a focused window.
    let ask = bio.is_some() && !busy && ui.window_focused() && matches!(&app.phase, Phase::Locked(f) if !f.bio_asked);
    let mut use_bio = false;
    let auto = app.settings.auto_lock_min;
    let kdf_mib = app.vault_kdf_mib();
    let vault_path = app.file.path().to_path_buf();
    let demo = app.demo;
    let mut submit = false;
    let mut use_keychain = false;
    ui.column().fill().show(|ui| {
        ui.column().fill().align(Align::Center).justify(Justify::Center).show(|ui| {
            ui.column().width(380.0).gap(14).align(Align::Center).show(|ui| {
                ward(ui, app, 150.0);
                let fg = ui.color(Token::Foreground);
                let sub = ui.color(Token::TextSecondary);
                kit::text(ui, "Wardlight is locked", TextRole::Heading2, None, fg);
                kit::text(
                    ui,
                    match bio {
                        _ if app.demo => "Demo vault. The password is wardlight-demo.".to_owned(),
                        Some(k) if waiting => format!("Waiting for {}… or enter your master password.", k.label()),
                        Some(k) => format!("Use {} or enter your master password.", k.label()),
                        None => "Enter your master password.".to_owned(),
                    },
                    TextRole::Body,
                    None,
                    sub,
                );
                let Phase::Locked(form) = &mut app.phase else { return };
                let err = form.error.clone();
                let r = ui.password_input(&mut form.password).placeholder("Master password").error(err).disabled(busy).fill_width().id("master").show();
                if !form.focused_once && !busy {
                    ui.request_focus(r.id.with("edit"));
                    form.focused_once = true;
                }
                ui.row().fill_width().gap(8).show(|ui| {
                    ui.column().fill_width().show(|ui| {
                        if ui.button("Unlock").primary().full_width().loading(busy).disabled(busy).clicked() {
                            submit = true;
                        }
                    });
                    if let Some(k) = bio {
                        if ui.button(k.label()).icon("fingerprint").loading(waiting).disabled(busy || waiting).clicked() {
                            use_bio = true;
                        }
                    } else if keychain && ui.button("From keychain").icon("key-round").disabled(busy).clicked() {
                        use_keychain = true;
                    }
                });
                let lock_hint = if auto == 0 { "auto-lock off".to_owned() } else { format!("auto-locks after {auto} min idle") };
                let kdf_hint = format!("argon2id · {kdf_mib} MiB");
                hints(ui, &[&lock_hint, &kdf_hint]);
            });
        });
        band(ui);
        lock_status_bar(ui, &vault_path, demo);
    });
    if ui.key_pressed(Key::Enter) && !busy {
        submit = true;
    }
    let now = ui.time();
    if use_keychain
        && !app.unlock_with_keychain(now)
        && let Phase::Locked(form) = &mut app.phase
    {
        form.error = Some("The keychain entry is missing or out of date. Use your master password.".into());
    }
    if submit {
        app.start_unlock(now);
    } else if use_bio || ask {
        app.start_biometric();
    }
}

pub fn create(ui: &mut Ui, app: &mut App) {
    let mut submit = false;
    ui.column().fill().show(|ui| {
        ui.column().fill().align(Align::Center).justify(Justify::Center).show(|ui| {
            ui.column().width(440.0).gap(16).show(|ui| {
                let fg = ui.color(Token::Foreground);
                let sub = ui.color(Token::TextSecondary);
                let Phase::Onboarding(form) = &mut app.phase else { return };
                // The ward lights in amber with the password's strength
                // (full ring at ~128 bits), eased so it doesn't jump per key.
                let bits = wardlight_vault::generator::estimate_bits(&form.password) as f32;
                let id = ui.make_id("create-ward");
                let lit = ui.spring(id, 0, (bits / 128.0 * 30.0).clamp(0.0, 30.0), ui.motion().snappy);
                if (lit - (bits / 128.0 * 30.0).clamp(0.0, 30.0)).abs() > 0.05 {
                    ui.request_repaint_after(1.0 / 60.0);
                }
                let core = kit::core(ui);
                ui.column().fill_width().align(Align::Center).gap(6).show(|ui| {
                    kit::ward(ui, 150.0, lit, core, 1.0, kit::WardCore::Keyhole);
                    ui.row().pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 0.0 }).show(|ui| kit::text(ui, "Create your vault", TextRole::Heading2, None, fg));
                    kit::centered(
                        ui,
                        "One master password protects everything. Wardlight can't recover it, so pick one you'll remember.",
                        TextRole::Body,
                        sub,
                        400.0,
                    );
                });
                let busy = form.job.is_some();
                let r = ui.password_input(&mut form.password).label("Master password").disabled(busy).fill_width().id("new-master").show();
                if !form.focused_once && !busy {
                    ui.request_focus(r.id.with("edit"));
                    form.focused_once = true;
                }
                if !form.password.is_empty() {
                    let s = wardlight_vault::generator::strength(&form.password);
                    ui.row().gap(10).align(Align::Center).show(|ui| {
                        kit::strength_meter(ui, &form.password);
                        let muted = ui.color(Token::TextMuted);
                        kit::mono(ui, format!("· {}", s.label().to_lowercase()), 11.0, muted);
                    });
                }
                let matches = !form.confirm.is_empty() && *form.confirm == *form.password;
                let helper = if form.confirm.is_empty() {
                    ""
                } else if matches {
                    "Matches"
                } else {
                    "Doesn't match yet"
                };
                ui.password_input(&mut form.confirm).label("Confirm").helper(helper).disabled(busy).fill_width().id("confirm-master");
                ui.row().fill_width().gap(12).pad(Sides::xy(0.0, 4.0)).align(Align::Center).show(|ui| {
                    ui.column().fill_width().gap(2).show(|ui| {
                        kit::text(ui, "Remember on this device", TextRole::BodyStrong, None, fg);
                        kit::para(
                            ui,
                            "Keep the vault key in the OS keychain so you can unlock without typing. Your password itself is never stored.",
                            sub,
                        );
                    });
                    ui.switch("", &mut form.remember);
                });
                if let Some(e) = &form.error {
                    let c = ui.color(Token::Danger);
                    kit::para(ui, e.clone(), c);
                }
                if ui.button(if busy { "Creating…" } else { "Create vault" }).primary().full_width().loading(busy).disabled(busy).clicked()
                {
                    submit = true;
                }
                hints(ui, &["argon2id · 64 MiB", "xchacha20-poly1305", "3 rolling backups"]);
            });
        });
        band(ui);
    });
    if ui.key_pressed(Key::Enter) {
        submit = true;
    }
    if submit {
        app.start_create();
    }
    let _ = Color::TRANSPARENT;
}
