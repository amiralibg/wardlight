//! The title bar, drawn in GPUI (lumen fills the area under it).
//!
//! * macOS: transparent native title bar with the traffic lights at (12, 12);
//!   76 px inset; double-click follows the system setting.
//! * Windows: no system caption. Minimize, maximize/restore and close are
//!   46×32 and marked as window control areas, so Windows hit-testing and
//!   Snap Layouts work; the rest of the bar is a drag area.
//! * Linux: client-side decorations are requested. When granted, a
//!   GNOME-style headerbar with round buttons and resize edges; when the
//!   compositor keeps server decorations, only an in-app toolbar.
//!
//! `WARDLIGHT_TITLEBAR=mac|windows|linux` previews another platform's bar.
//! The window still behaves like the host OS (traffic lights stay native on
//! macOS), so previews are for looks.

use gpui::{
    App, Bounds, Decorations, Hsla, Image, ImageFormat, InteractiveElement, IntoElement, MouseButton, ParentElement, PathBuilder, Pixels,
    ResizeEdge, Rgba, SharedString, StatefulInteractiveElement, Styled, Tiling, Window, WindowControlArea, canvas, div, img, point,
    prelude::FluentBuilder, px, rgb,
};
use std::sync::{Arc, OnceLock};

use crate::state::Chrome;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Mac,
    Windows,
    Linux,
}

impl Variant {
    pub fn detect() -> Self {
        match std::env::var("WARDLIGHT_TITLEBAR").as_deref() {
            Ok("mac") | Ok("macos") => Variant::Mac,
            Ok("windows") | Ok("win") => Variant::Windows,
            Ok("linux") | Ok("gnome") => Variant::Linux,
            _ if cfg!(target_os = "macos") => Variant::Mac,
            _ if cfg!(target_os = "windows") => Variant::Windows,
            _ => Variant::Linux,
        }
    }

    pub fn height(self) -> Pixels {
        match self {
            Variant::Mac => px(40.),
            Variant::Windows => px(32.),
            Variant::Linux => px(46.),
        }
    }
}

/// What the bar needs from the app this frame.
pub struct BarState {
    pub chrome: Chrome,
    pub unlocked: bool,
    pub crumb: String,
    pub narrow: bool,
    /// Medium-width window: no breadcrumb, shorter search trigger.
    pub compact: bool,
    /// The shell paints a see-through background; the bar adds none of its own.
    pub translucent: bool,
}

fn c(hex: u32) -> Rgba {
    rgb(hex)
}

fn ca(hex: u32, a: f32) -> Hsla {
    let mut h: Hsla = rgb(hex).into();
    h.a = a;
    h
}

fn mark_image(dark: bool) -> Arc<Image> {
    static DARK: OnceLock<Arc<Image>> = OnceLock::new();
    static LIGHT: OnceLock<Arc<Image>> = OnceLock::new();
    let (cell, bytes): (&OnceLock<Arc<Image>>, &'static [u8]) = if dark {
        (&DARK, include_bytes!("../../assets/brand/png/mark-16-dark@32.png"))
    } else {
        (&LIGHT, include_bytes!("../../assets/brand/png/mark-16@32.png"))
    };
    cell.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))).clone()
}

fn mono() -> SharedString {
    if cfg!(target_os = "macos") {
        "Menlo".into()
    } else if cfg!(target_os = "windows") {
        "Consolas".into()
    } else {
        "monospace".into()
    }
}

fn brand(st: &BarState) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(img(mark_image(st.chrome.dark)).w(px(16.)).h(px(16.)))
        .when(!st.narrow, |d| {
            d.child(div().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(c(st.chrome.fg)).child("Wardlight"))
        })
        .when(!st.crumb.is_empty() && !st.narrow && !st.compact, |d| {
            d.child(
                div()
                    .font_family(mono())
                    .text_size(px(11.5))
                    .text_color(c(st.chrome.muted))
                    .child(SharedString::from(format!("/ {}", st.crumb))),
            )
        })
}

fn search_icon(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window: &mut Window, _| {
            let o = b.center();
            let mut p = PathBuilder::stroke(px(1.3));
            // Circle approximated with 16 segments centered slightly up-left.
            let (cx, cy, r) = (-1.2_f32, -1.2_f32, 4.2_f32);
            for i in 0..=16 {
                let a = i as f32 / 16.0 * std::f32::consts::TAU;
                let pt = point(o.x + px(cx + a.cos() * r), o.y + px(cy + a.sin() * r));
                if i == 0 {
                    p.move_to(pt);
                } else {
                    p.line_to(pt);
                }
            }
            p.move_to(point(o.x + px(cx + 3.1), o.y + px(cy + 3.1)));
            p.line_to(point(o.x + px(5.2), o.y + px(5.2)));
            if let Ok(path) = p.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(13.))
}

fn search(st: &BarState, on: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    let cmd = if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl K" };
    let icon_color: Hsla = c(st.chrome.muted).into();
    div()
        .id("palette-trigger")
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(26.))
        .w(px(if st.narrow {
            150.
        } else if st.compact {
            260.
        } else {
            360.
        }))
        .px(px(10.))
        .rounded(px(8.))
        .border_1()
        .border_color(c(st.chrome.line))
        .text_size(px(12.5))
        .text_color(c(st.chrome.muted))
        .cursor_pointer()
        .hover(|d| d.border_color(c(st.chrome.field)))
        .child(search_icon(icon_color))
        .child(if st.narrow { "Search" } else { "Go to anything, run any action" })
        .child(div().flex_1())
        .child(
            div().font_family(mono()).text_size(px(10.5)).px(px(5.)).rounded(px(4.)).border_1().border_color(c(st.chrome.line)).child(cmd),
        )
        .on_click(move |_, w, cx| on(w, cx))
}

fn lock_chip(st: &BarState, on: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    let cmd = if cfg!(target_os = "macos") { "⌘L" } else { "Ctrl L" };
    if st.unlocked {
        div()
            .id("lock")
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(22.))
            .px(px(7.))
            .rounded(px(5.))
            .border_1()
            .border_color(c(st.chrome.line))
            .font_family(mono())
            .text_size(px(10.5))
            .text_color(c(st.chrome.muted))
            .cursor_pointer()
            .hover(|d| d.text_color(c(st.chrome.fg)).border_color(c(st.chrome.field)))
            .child(cmd)
            .child(div().text_color(c(st.chrome.fg)).child("lock"))
            .on_click(move |_, w, cx| on(w, cx))
    } else {
        div()
            .id("lock")
            .flex()
            .items_center()
            .h(px(22.))
            .px(px(9.))
            .rounded_full()
            .bg(ca(st.chrome.core, 0.14))
            .font_family(mono())
            .text_size(px(10.5))
            .text_color(c(st.chrome.core))
            .child("locked")
    }
}

#[derive(Clone, Copy)]
enum Glyph {
    Min,
    Max,
    Restore,
    Close,
}

/// Thin-stroke caption glyphs (Segoe Fluent proportions) drawn as paths, so
/// they look the same on every OS when previewing.
fn glyph(g: Glyph, size: f32, color: Hsla, stroke: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window: &mut Window, _| {
            let o = b.center();
            let h = size / 2.0;
            let mut p = PathBuilder::stroke(px(stroke));
            let at = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
            match g {
                Glyph::Min => {
                    p.move_to(at(-h, 0.0));
                    p.line_to(at(h, 0.0));
                }
                Glyph::Max => {
                    p.move_to(at(-h, -h));
                    p.line_to(at(h, -h));
                    p.line_to(at(h, h));
                    p.line_to(at(-h, h));
                    p.close();
                }
                Glyph::Restore => {
                    let s = h * 0.75;
                    p.move_to(at(-h, -h + 2.0));
                    p.line_to(at(-h + 2.0 * s, -h + 2.0));
                    p.line_to(at(-h + 2.0 * s, h));
                    p.line_to(at(-h, h));
                    p.close();
                    p.move_to(at(-h + 2.0, -h));
                    p.line_to(at(h, -h));
                    p.line_to(at(h, h - 2.0));
                }
                Glyph::Close => {
                    p.move_to(at(-h, -h));
                    p.line_to(at(h, h));
                    p.move_to(at(h, -h));
                    p.line_to(at(-h, h));
                }
            }
            if let Ok(path) = p.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size_full()
}

fn windows_buttons(st: &BarState, maximized: bool) -> impl IntoElement {
    let fg: Hsla = c(st.chrome.fg).into();
    let hover = ca(st.chrome.fg, if st.chrome.dark { 0.08 } else { 0.06 });
    let button = |id: &'static str, g: Glyph, area: WindowControlArea, close: bool| {
        div()
            .id(id)
            .w(px(46.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .window_control_area(area)
            .when(!close, |d| d.hover(move |d| d.bg(hover)))
            .when(close, |d| d.hover(|d| d.bg(rgb(0xC42B1C))))
            .child(div().size(px(10.)).child(glyph(g, 10.0, fg, 1.0)))
            // Hit-testing does the work on Windows; clicks cover the preview elsewhere.
            .on_click(move |_, window, _| match area {
                WindowControlArea::Min => window.minimize_window(),
                WindowControlArea::Max => window.zoom_window(),
                WindowControlArea::Close => window.remove_window(),
                WindowControlArea::Drag => {}
            })
    };
    div()
        .flex()
        .h_full()
        .child(button("win-min", Glyph::Min, WindowControlArea::Min, false))
        .child(button("win-max", if maximized { Glyph::Restore } else { Glyph::Max }, WindowControlArea::Max, false))
        .child(button("win-close", Glyph::Close, WindowControlArea::Close, true))
}

fn gnome_buttons(st: &BarState) -> impl IntoElement {
    let fg: Hsla = c(st.chrome.fg).into();
    let bg = ca(st.chrome.fg, if st.chrome.dark { 0.10 } else { 0.08 });
    let bg_hover = ca(st.chrome.fg, if st.chrome.dark { 0.16 } else { 0.13 });
    let button = |id: &'static str, g: Glyph| {
        div()
            .id(id)
            .size(px(24.))
            .rounded_full()
            .bg(bg)
            .hover(move |d| d.bg(bg_hover))
            .flex()
            .items_center()
            .justify_center()
            .child(div().size(px(10.)).child(glyph(g, 8.0, fg, 1.4)))
            .on_click(move |_, window, _| match g {
                Glyph::Min => window.minimize_window(),
                Glyph::Max | Glyph::Restore => window.zoom_window(),
                Glyph::Close => window.remove_window(),
            })
    };
    div()
        .flex()
        .gap(px(10.))
        .ml(px(8.))
        .child(button("gn-min", Glyph::Min))
        .child(button("gn-max", Glyph::Max))
        .child(button("gn-close", Glyph::Close))
}

/// The bar for `variant`. `palette`/`lock` run in the shell.
pub fn bar(
    variant: Variant,
    st: &BarState,
    window: &Window,
    palette: impl Fn(&mut Window, &mut App) + 'static,
    lock: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let decorations = window.window_decorations();
    let csd = matches!(decorations, Decorations::Client { .. });
    let tiling = match decorations {
        Decorations::Client { tiling } => tiling,
        Decorations::Server => Tiling::default(),
    };
    let floating = !(tiling.top || tiling.left || tiling.right || tiling.bottom);
    // On a real Linux desktop that kept server decorations, show only a toolbar.
    let server_fallback = variant == Variant::Linux && cfg!(all(unix, not(target_os = "macos"))) && !csd;
    let left_pad = match variant {
        Variant::Mac => px(84.),
        _ => px(14.),
    };
    let bar = div()
        .id("titlebar")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .h(variant.height())
        .w_full()
        .pl(left_pad)
        .relative()
        .when(!st.translucent, |d| d.bg(c(st.chrome.bg)))
        .when(variant == Variant::Linux && csd && floating, |d| d.rounded_t(px(10.)))
        .child(brand(st))
        .child(div().flex_1())
        .when(!server_fallback, |d| d.window_control_area(WindowControlArea::Drag))
        .when(variant == Variant::Mac, |d| {
            d.on_click(|e, window, _| {
                if e.click_count() == 2 {
                    window.titlebar_double_click();
                }
            })
        })
        .when(variant == Variant::Linux && csd, |d| {
            d.on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count == 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            })
            .on_mouse_down(MouseButton::Right, |e, window, _| window.show_window_menu(e.position))
        });
    let right = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h_full()
        .pr(px(if variant == Variant::Windows { 0. } else { 12. }))
        .child(lock_chip(st, lock));
    let right = match variant {
        Variant::Windows => right.child(windows_buttons(st, window.is_maximized())),
        Variant::Linux if csd || !cfg!(all(unix, not(target_os = "macos"))) => right.child(gnome_buttons(st)),
        _ => right,
    };
    let center = div()
        .absolute()
        .left_0()
        .right_0()
        .top_0()
        .bottom_0()
        .flex()
        .items_center()
        .justify_center()
        .when(st.unlocked, |d| d.child(search(st, palette)));
    bar.child(center).child(right)
}

/// Invisible 6-px edges that resize a floating CSD window on Linux.
pub fn resize_edges(window: &Window) -> Option<impl IntoElement> {
    let Decorations::Client { tiling } = window.window_decorations() else { return None };
    if !cfg!(all(unix, not(target_os = "macos"))) {
        return None;
    }
    let edge = |id: &'static str, e: ResizeEdge| {
        div().id(id).absolute().on_mouse_down(MouseButton::Left, move |_, window, _| window.start_window_resize(e))
    };
    let t = px(6.);
    Some(
        div()
            .absolute()
            .size_full()
            .when(!tiling.top, |d| d.child(edge("rz-t", ResizeEdge::Top).top_0().left(t).right(t).h(t).cursor_ns_resize()))
            .when(!tiling.bottom, |d| d.child(edge("rz-b", ResizeEdge::Bottom).bottom_0().left(t).right(t).h(t).cursor_ns_resize()))
            .when(!tiling.left, |d| d.child(edge("rz-l", ResizeEdge::Left).left_0().top(t).bottom(t).w(t).cursor_ew_resize()))
            .when(!tiling.right, |d| d.child(edge("rz-r", ResizeEdge::Right).right_0().top(t).bottom(t).w(t).cursor_ew_resize()))
            .when(!tiling.top && !tiling.left, |d| {
                d.child(edge("rz-tl", ResizeEdge::TopLeft).top_0().left_0().size(t).cursor_nwse_resize())
            })
            .when(!tiling.top && !tiling.right, |d| {
                d.child(edge("rz-tr", ResizeEdge::TopRight).top_0().right_0().size(t).cursor_nesw_resize())
            })
            .when(!tiling.bottom && !tiling.left, |d| {
                d.child(edge("rz-bl", ResizeEdge::BottomLeft).bottom_0().left_0().size(t).cursor_nesw_resize())
            })
            .when(!tiling.bottom && !tiling.right, |d| {
                d.child(edge("rz-br", ResizeEdge::BottomRight).bottom_0().right_0().size(t).cursor_nwse_resize())
            }),
    )
}
