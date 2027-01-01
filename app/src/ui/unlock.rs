//! Unlock and first-run screens: the ward, over the night hills.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Size, Style};
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Align, Color, Justify, Key, Mode, Sides, TextRole, Token, Ui, vec2};

use super::scene::{self, Glass, Lamp, Ridge, Scene, Wire};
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

/// The hills behind the lock screen, with a few lanterns. They aren't your
/// servers (nothing is known while the vault is locked); they light when it
/// opens.
fn hills(ui: &Ui, w: f32, h: f32, lit: f32) -> Scene {
    let dusk = ui.mode() == Mode::Light;
    let ground = if dusk { Color::hex(0xE4E6F0) } else { Color::hex(0x080A12) };
    let sky = if dusk { scene::sky(true) } else { [0x080A12, 0x0E1322, 0x1B2238].map(Color::hex) };
    let ridges = (0..3)
        .map(|i| {
            let (a, b) = scene::ridge_colors(dusk, i, 3, ground);
            let dim = |c: Color| if dusk { c } else { c.mix(ground, 0.35) };
            Ridge { y: h * (0.69 + 0.105 * i as f32), roll: 19.0 - 2.0 * i as f32, len: 200.0 + 35.0 * i as f32, phase: 0.6 + 1.7 * i as f32, top: dim(a), bottom: dim(b) }
        })
        .collect();
    let at = |x: f32, ridge: usize, size: f32| Lamp { x: x * w, ridge, post: 54.0 * size.max(0.9), size, glass: Glass::Lantern, lit, reach: 0.55, name: String::new(), sub: String::new(), hover: 0.0 };
    let mut mac = at(0.16, 2, 1.1);
    mac.glass = Glass::Mac { on: lit > 0.1 };
    mac.lit = 0.0;
    let lamps = vec![mac, at(0.30, 1, 1.0), at(0.17, 0, 0.85), at(0.43, 0, 0.8), at(0.78, 0, 0.95), at(0.625, 1, 1.0), at(0.85, 2, 1.1)];
    let wires = [(0, 1), (1, 2), (2, 3), (3, 4), (1, 5), (5, 6)].into_iter().map(|(from, to)| Wire { from, to, lit, broken: false, sag: 20.0 }).collect();
    Scene { sky, dusk, stars: if dusk { 0 } else { 70 }, star_depth: 0.24, ridges, lamps, wires }
}

/// Fills the window with the hills and centers `f` over them.
fn over_hills(ui: &mut Ui, lit: f32, lift: f32, f: impl FnOnce(&mut Ui)) {
    let size = ui.screen_size();
    let scene = hills(ui, size.x, size.y, lit);
    let st = ui.text_style(TextRole::Body);
    ui.begin(
        Style { width: Size::FILL, height: Size::FILL, align: Align::Center, justify: Justify::Center, pad: Sides { left: 16.0, right: 16.0, top: 0.0, bottom: size.y * lift }, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        true,
        Some(Box::new(move |cx, r| scene.paint(cx, r, &st, &st))),
    );
    f(ui);
    ui.end();
}

pub fn unlock(ui: &mut Ui, app: &mut App) {
    // With fingerprint unlock on, the saved key is only reachable through the
    // sensor: no plain keychain button, even when the sensor is missing.
    let keychain = app.keychain_available() && !app.biometric_gate();
    let bio = app.biometric();
    let busy = matches!(app.ward, Ward::Deriving { .. } | Ward::Success { .. });
    let waiting = matches!(&app.phase, Phase::Locked(f) if f.bio.is_some());
    // Ask once by itself when the lock screen shows in a focused window.
    let ask = bio.is_some() && !busy && ui.window_focused() && matches!(&app.phase, Phase::Locked(f) if !f.bio_asked);
    let now = ui.time();
    let lit = match app.ward {
        Ward::Success { since } => ((now - since) as f32 / 0.5).clamp(0.0, 1.0),
        _ => 0.0,
    };
    let demo = app.demo;
    let asking = app.unlock_for.clone();
    let (mut submit, mut use_bio, mut use_keychain, mut not_now) = (false, false, false, false);
    over_hills(ui, lit, 0.20, |ui| {
        ui.column().width(330.0).gap(14).align(Align::Center).show(|ui| {
            ward(ui, app, 168.0);
            let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
            let title = match bio {
                Some(k) => k.unlock_phrase(),
                None => "Unlock your vault".to_owned(),
            };
            ui.column().fill_width().align(Align::Center).gap(4).pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 4.0 }).show(|ui| {
                kit::centered(ui, title, TextRole::Heading1, fg, 330.0);
                if let Some(who) = &asking {
                    kit::centered(ui, who.clone(), TextRole::Body, sec, 330.0);
                } else if demo {
                    kit::centered(ui, "This is the demo. The password is wardlight-demo.", TextRole::Body, sec, 330.0);
                }
            });
            let Phase::Locked(form) = &mut app.phase else { return };
            let err = form.error.clone();
            let hint = if bio.is_some() { "or type your master password" } else { "Master password" };
            let r = ui.password_input(&mut form.password).placeholder(hint).error(err).disabled(busy).fill_width().id("master").show();
            if !form.focused_once && !busy {
                ui.request_focus(r.id.with("edit"));
                form.focused_once = true;
            }
            let typed = !form.password.is_empty();
            ui.row().gap(8).show(|ui| {
                if asking.is_some() && !busy && kit::key_chip(ui, "", "not now", false) {
                    not_now = true;
                }
                if typed || busy || (bio.is_none() && !keychain) {
                    if kit::key_chip(ui, if busy { "" } else { "↵" }, if busy { "unlocking…" } else { "unlock" }, true) && !busy {
                        submit = true;
                    }
                } else if let Some(k) = bio {
                    if kit::button(ui, "use-bio", Some("fingerprint"), if waiting { "Waiting…" } else { k.label() }, "", false, false) && !waiting {
                        use_bio = true;
                    }
                } else if kit::key_chip(ui, "", "unlock with the keychain", true) {
                    use_keychain = true;
                }
            });
        });
    });
    if ui.key_pressed(Key::Enter) && !busy {
        submit = true;
    }
    if not_now {
        if let Some(a) = &app.agent {
            a.refuse_unlock();
        }
        app.browsers.give_up();
        app.unlock_for = None;
    }
    // Whoever was waiting may have given up.
    if app.unlock_for.is_some() {
        if !app.agent.as_ref().is_some_and(crate::agent::Agent::is_waiting) && !app.browsers.is_waiting() {
            app.unlock_for = None;
        }
        ui.request_repaint_after(1.0);
    }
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
    over_hills(ui, 0.0, 0.12, |ui| {
        {
            ui.column().width(400.0).gap(16).show(|ui| {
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
                        kit::small(ui, s.label(), 11.0, muted);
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
            });
        }
    });
    if ui.key_pressed(Key::Enter) {
        submit = true;
    }
    if submit {
        app.start_create();
    }
}
