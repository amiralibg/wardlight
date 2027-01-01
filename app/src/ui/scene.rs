//! The night: ridges, lanterns on posts, and string lights between them.
//!
//! A lantern is a server. It's lit while a session or tunnel is open, dark
//! glass when the server answers, and a broken outline when it doesn't. In
//! light mode the same scene is dusk. Flat shapes and vertex colors only, and
//! it's drawn once per change: nothing here animates by itself.

use lumen_gpui::lumen_core::paint::Painter;
use lumen_gpui::lumen_core::ui::PaintCx;
use lumen_gpui::lumen_core::{Color, Rect, Vec2, vec2};
use lumen_text::TextStyle;

#[derive(Clone, Copy, Debug)]
pub struct Ridge {
    /// Height of the crest from the scene's top, and how much it rolls.
    pub y: f32,
    pub roll: f32,
    /// Wave length and phase.
    pub len: f32,
    pub phase: f32,
    pub top: Color,
    pub bottom: Color,
}

impl Ridge {
    pub fn at(&self, x: f32) -> f32 {
        self.y + self.roll * (x / self.len + self.phase).sin() + self.roll * 0.42 * (x / (self.len * 0.43) + self.phase * 2.3).sin()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glass {
    /// This computer, with its screen on or off.
    Mac { on: bool },
    Lantern,
    /// No reply.
    Broken,
}

#[derive(Clone, Debug)]
pub struct Lamp {
    pub x: f32,
    pub ridge: usize,
    /// Post height, and the lantern's scale.
    pub post: f32,
    pub size: f32,
    pub glass: Glass,
    /// 0 dark … 1 lit.
    pub lit: f32,
    /// How far its light reaches.
    pub reach: f32,
    pub name: String,
    pub sub: String,
    /// The pointer is over it, or it's selected.
    pub hover: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Wire {
    pub from: usize,
    pub to: usize,
    /// 0 bare wire … 1 string of lights.
    pub lit: f32,
    pub broken: bool,
    pub sag: f32,
}

pub struct Scene {
    pub sky: [Color; 3],
    pub dusk: bool,
    /// Stars, and how far down the sky they go (0..1).
    pub stars: usize,
    pub star_depth: f32,
    pub ridges: Vec<Ridge>,
    pub lamps: Vec<Lamp>,
    pub wires: Vec<Wire>,
}

struct Inks {
    wire: Color,
    wire_lit: Color,
    bead: Color,
    rim: Color,
    glass: Color,
    hole: Color,
    post: Color,
    rim_lit: Color,
    glass_lit: Color,
    hole_lit: Color,
    mac: Color,
    mac_glass: Color,
    broken: Color,
    name: Color,
    sub: Color,
    sub_lit: Color,
    sub_broken: Color,
}

const LIGHT: Color = Color::hex(0xFFB547);

fn inks(dusk: bool) -> Inks {
    let h = Color::hex;
    if dusk {
        Inks {
            wire: h(0x8D96B8),
            wire_lit: h(0xB07A2C),
            bead: h(0xFFF1D2),
            rim: h(0x5D688C),
            glass: h(0xEEF0F8),
            hole: h(0x8A94B3),
            post: h(0x7F89AB),
            rim_lit: h(0xC77F16),
            glass_lit: h(0xFFF3DC),
            hole_lit: h(0xE08A10),
            mac: h(0x3C4563),
            mac_glass: h(0xF6F7FC),
            broken: h(0xB9382A),
            name: h(0x171A24),
            sub: h(0x4E5568),
            sub_lit: h(0x8F5200),
            sub_broken: h(0xA5301F),
        }
    } else {
        Inks {
            wire: h(0x4A5470),
            wire_lit: h(0x8A6A3C),
            bead: h(0xFFD48C),
            rim: h(0x98A3C2),
            glass: h(0x161B2B),
            hole: h(0x68738F),
            post: h(0x5A6582),
            rim_lit: h(0xFFD795),
            glass_lit: h(0x3A2810),
            hole_lit: h(0xFFC35E),
            mac: h(0xCDD5F0),
            mac_glass: h(0x131828),
            broken: h(0xD98176),
            name: h(0xEEF0F6),
            sub: h(0xAAB2C8),
            sub_lit: h(0xFFC46B),
            sub_broken: h(0xFF9D8F),
        }
    }
}

/// Colors that belong to a mode: the sky, and ridges from back to front.
pub fn sky(dusk: bool) -> [Color; 3] {
    if dusk { [0xA9B4DC, 0xCFCFE6, 0xF5DFC9].map(Color::hex) } else { [0x0C101B, 0x151C30, 0x2A3350].map(Color::hex) }
}

/// Crest and foot color of ridge `i` of `n`, back to front. The front one
/// fades into `ground`.
pub fn ridge_colors(dusk: bool, i: usize, n: usize, ground: Color) -> (Color, Color) {
    let (back, front) = if dusk { (Color::hex(0xB3BAD9), Color::hex(0xDADDEC)) } else { (Color::hex(0x232B45), Color::hex(0x171D30)) };
    let t = if n <= 1 { 1.0 } else { i as f32 / (n - 1) as f32 };
    let top = back.mix(front, t);
    (top, if i + 1 == n { ground } else { top.mix(ground, 0.45) })
}

/// How bright a glow is at `r` of its radius (0 center, 1 edge).
const STOPS: [(f32, f32); 6] = [(0.0, 0.62), (0.10, 0.42), (0.20, 0.25), (0.50, 0.08), (0.78, 0.02), (1.0, 0.0)];

fn falloff(r: f32) -> f32 {
    STOPS.windows(2).find(|w| r <= w[1].0).map_or(0.0, |w| w[0].1 + (w[1].1 - w[0].1) * (r - w[0].0) / (w[1].0 - w[0].0))
}

/// A radial glow: linear between the stops of the mockup's gradient.
pub fn glow(p: &mut Painter, c: Vec2, rx: f32, ry: f32, strength: f32, clip: impl Fn(Vec2) -> Vec2) {
    if strength <= 0.003 || rx <= 1.0 {
        return;
    }
    const N: usize = 96;
    let mut verts = Vec::with_capacity(STOPS.len() * N);
    for (r, a) in STOPS {
        let col = LIGHT.with_alpha(a * strength);
        for k in 0..N {
            let t = k as f32 / N as f32 * std::f32::consts::TAU;
            verts.push((clip(c + vec2(t.cos() * rx * r, t.sin() * ry * r)), col));
        }
    }
    let mut idx = Vec::with_capacity((STOPS.len() - 1) * N * 6);
    for s in 0..STOPS.len() - 1 {
        for k in 0..N {
            let (a, b) = ((s * N + k) as u32, (s * N + (k + 1) % N) as u32);
            let (c, d) = (a + N as u32, b + N as u32);
            idx.extend_from_slice(&[a, b, d, a, d, c]);
        }
    }
    p.mesh(&verts, &idx);
}

/// The lantern: the shield from the logo, on a 30×37 grid around its center.
fn shield(c: Vec2, k: f32) -> Vec<Vec2> {
    let curves: [[(f32, f32); 4]; 6] = [
        [(0.0, -15.0), (4.8, -12.4), (9.6, -11.4), (14.4, -11.0)],
        [(14.4, -11.0), (14.4, -6.0), (14.4, -2.0), (14.4, 3.0)],
        [(14.4, 3.0), (14.4, 12.5), (8.2, 18.4), (0.0, 22.0)],
        [(0.0, 22.0), (-8.2, 18.4), (-14.4, 12.5), (-14.4, 3.0)],
        [(-14.4, 3.0), (-14.4, -2.0), (-14.4, -6.0), (-14.4, -11.0)],
        [(-14.4, -11.0), (-9.6, -11.4), (-4.8, -12.4), (0.0, -15.0)],
    ];
    let mut v = Vec::with_capacity(61);
    for (i, q) in curves.iter().enumerate() {
        for s in usize::from(i > 0)..=10 {
            let (t, u) = (s as f32 / 10.0, 1.0 - s as f32 / 10.0);
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let x = (0..4).map(|n| w[n] * q[n].0).sum::<f32>();
            let y = (0..4).map(|n| w[n] * q[n].1).sum::<f32>();
            v.push(c + vec2(x, y) * k);
        }
    }
    v
}

fn fill_shape(p: &mut Painter, c: Vec2, pts: &[Vec2], color: Color) {
    let mut verts = vec![(c, color)];
    verts.extend(pts.iter().map(|q| (*q, color)));
    let n = pts.len() as u32;
    let idx: Vec<u32> = (1..n).flat_map(|i| [0, i, i + 1]).collect();
    p.mesh(&verts, &idx);
}

fn dashed(p: &mut Painter, pts: &[Vec2], width: f32, dash: f32, gap: f32, color: Color) {
    let (mut on, mut left) = (true, dash);
    let mut run = vec![pts[0]];
    for w in pts.windows(2) {
        let (mut a, b) = (w[0], w[1]);
        loop {
            let d = (b - a).length();
            if d <= left {
                left -= d;
                if on {
                    run.push(b);
                }
                break;
            }
            let cut = a + (b - a) * (left / d);
            if on {
                run.push(cut);
                p.polyline(&run, width, color);
            }
            on = !on;
            left = if on { dash } else { gap };
            run = vec![cut];
            a = cut;
        }
    }
    if on {
        p.polyline(&run, width, color);
    }
}

fn keyhole(p: &mut Painter, c: Vec2, k: f32, color: Color) {
    p.circle(c + vec2(0.0, -0.5 * k), 4.3 * k, color, 0.0, Color::TRANSPARENT);
    let q = [(-1.9, 2.0), (1.9, 2.0), (3.4, 9.0), (-3.4, 9.0)].map(|(x, y)| (c + vec2(x, y) * k, color));
    p.mesh(&q, &[0, 1, 2, 0, 2, 3]);
    // Meshes have hard edges; a line on top smooths them.
    let e = q.map(|v| v.0);
    p.polyline(&[e[0], e[3], e[2], e[1]], 1.0, color);
}

impl Scene {
    /// Where a lamp's post meets the ground, in scene coordinates.
    pub fn foot(&self, i: usize) -> Vec2 {
        let l = &self.lamps[i];
        vec2(l.x, self.ridges[l.ridge].at(l.x))
    }

    /// Where wires attach: the lantern's center, the top of the Mac.
    fn hook(&self, i: usize) -> Vec2 {
        let (l, f) = (&self.lamps[i], self.foot(i));
        match l.glass {
            Glass::Mac { .. } => f - vec2(0.0, 16.0 + 24.0 * l.size),
            _ => f - vec2(0.0, l.post),
        }
    }

    /// The area that counts as "on" a lamp: lantern, post and label.
    pub fn hit(&self, i: usize) -> Rect {
        let (h, f) = (self.hook(i), self.foot(i));
        Rect { min: vec2(f.x - 56.0, h.y - 26.0 * self.lamps[i].size), max: vec2(f.x + 56.0, f.y + 50.0) }
    }

    pub fn paint(&self, cx: &mut PaintCx, r: Rect, name: &TextStyle, sub: &TextStyle) {
        let k = inks(self.dusk);
        cx.painter.push_clip(r);
        let o = r.min;
        let (w, h) = (r.width(), r.height());
        // Sky, in two halves; one pixel of overlap hides the seam.
        let mid = r.min.y + h * 0.5;
        let none = lumen_gpui::lumen_core::math::Corners::all(0.0);
        cx.painter.rrect_gradient(Rect { min: r.min, max: vec2(r.max.x, mid) }, none, self.sky[0], self.sky[1]);
        cx.painter.rrect_gradient(Rect { min: vec2(r.min.x, mid), max: r.max }, none, self.sky[1], self.sky[2]);
        let mut seed = 7u64;
        let mut rnd = || {
            seed = seed * 16807 % 2147483647;
            seed as f32 / 2147483647.0
        };
        for _ in 0..self.stars {
            let c = o + vec2(rnd() * w, rnd() * h * self.star_depth);
            let (size, a) = (0.5 + rnd() * 0.7, 0.12 + rnd() * 0.4);
            cx.painter.circle(c, size, Color::hex(0xCFD8FF).with_alpha(a), 0.0, Color::TRANSPARENT);
        }
        let strength = if self.dusk { 0.85 } else { 1.0 };
        for (n, ridge) in self.ridges.iter().enumerate() {
            let here = || self.lamps.iter().enumerate().filter(move |(_, l)| l.ridge == n && l.lit > 0.0 && l.reach > 0.0);
            for (i, l) in here() {
                glow(cx.painter, o + self.hook(i), 230.0 * l.reach, 200.0 * l.reach, l.lit * strength, |v| v);
            }
            let xs = (0..=(w / 8.0) as usize + 1).map(|i| i as f32 * 8.0);
            let crest: Vec<Vec2> = xs.map(|x| o + vec2(x, ridge.at(x))).collect();
            let foot: Vec<Vec2> = crest.iter().map(|c| vec2(c.x, r.max.y)).collect();
            cx.painter.polyline(&crest, 1.5, ridge.top);
            cx.painter.fill_between(&crest, &foot, ridge.top, ridge.bottom);
            for (i, l) in here() {
                // The pool of light on the ground stays below the crest.
                let f = o + self.foot(i);
                glow(cx.painter, f + vec2(0.0, 6.0), 190.0 * l.reach, 44.0 * l.reach, l.lit * strength, |v| vec2(v.x, v.y.max(o.y + ridge.at(v.x - o.x) - 0.9)));
            }
            // The pool ends in a hard edge at the crest: go over it with a
            // smooth line in the same light.
            for s in crest.windows(2) {
                let light: f32 = here().map(|(_, l)| falloff(((s[0].x + s[1].x) / 2.0 - o.x - l.x).abs() / (190.0 * l.reach)) * l.lit * strength).sum();
                if light > 0.01 {
                    cx.painter.polyline(s, 2.0, ridge.top.mix(LIGHT, light.min(0.8)));
                }
            }
        }
        for wire in &self.wires {
            let (a, b) = (o + self.hook(wire.from), o + self.hook(wire.to));
            let drop = (a.y - b.y).abs();
            let low = if drop > 90.0 { (a.y + b.y) / 2.0 + drop * 0.16 } else { a.y.max(b.y) };
            let m = vec2((a.x + b.x) / 2.0, low + wire.sag);
            let at = |t: f32| a * ((1.0 - t) * (1.0 - t)) + m * (2.0 * (1.0 - t) * t) + b * (t * t);
            let pts: Vec<Vec2> = (0..=40).map(|i| at(i as f32 / 40.0)).collect();
            if wire.broken {
                dashed(cx.painter, &pts, 1.3, 3.0, 7.0, k.broken.with_alpha(0.6));
                continue;
            }
            cx.painter.polyline(&pts, 1.3, k.wire.mix(k.wire_lit, wire.lit));
            if wire.lit > 0.0 {
                let n = ((a - b).length() / 21.0).round().max(2.0) as usize;
                for i in 1..n {
                    // They come on one after the other, from this side.
                    let on = ((wire.lit * 1.6 - i as f32 / n as f32 * 0.6).clamp(0.0, 1.0)).powi(2);
                    let c = at(i as f32 / n as f32) + vec2(0.0, 3.5);
                    glow(cx.painter, c, 9.0, 9.0, on * strength, |v| v);
                    cx.painter.circle(c, 1.9, k.bead.multiply_alpha(on), 0.0, Color::TRANSPARENT);
                }
            }
        }
        let mut order: Vec<usize> = (0..self.lamps.len()).collect();
        order.sort_by_key(|i| self.lamps[*i].ridge);
        for i in order {
            let l = &self.lamps[i];
            let (c, f, z) = (o + self.hook(i), o + self.foot(i), l.size);
            match l.glass {
                Glass::Mac { on } => {
                    let b = f - vec2(0.0, 16.0);
                    let screen = Rect { min: b + vec2(-17.0, -23.0) * z, max: b + vec2(17.0, 0.0) * z };
                    let round = lumen_gpui::lumen_core::math::Corners::all;
                    cx.painter.rrect(screen, round(3.5 * z), k.mac_glass, 2.0, k.mac);
                    cx.painter.rrect(Rect { min: b + vec2(-24.0, 5.0) * z, max: b + vec2(24.0, 7.4) * z }, round(1.2 * z), k.mac, 0.0, Color::TRANSPARENT);
                    if on {
                        cx.painter.rrect(screen.expand(-5.0 * z), round(1.5 * z), LIGHT.with_alpha(0.85), 0.0, Color::TRANSPARENT);
                    }
                }
                _ => {
                    cx.painter.polyline(&[c + vec2(0.0, 20.0 * z), f + vec2(0.0, 3.0)], 2.0, k.post.mix(k.wire_lit, l.lit));
                    let pts = shield(c, z);
                    if l.glass == Glass::Broken {
                        fill_shape(cx.painter, c, &pts, k.glass);
                        dashed(cx.painter, &pts, 1.8, 4.0 * z, 3.5 * z, k.broken);
                    } else {
                        fill_shape(cx.painter, c, &pts, k.glass.mix(k.glass_lit, l.lit));
                        let rim = k.rim.mix(k.name, l.hover * 0.7).mix(k.rim_lit, l.lit);
                        cx.painter.polyline(&pts, 1.8 + 0.5 * l.lit.max(l.hover), rim);
                        keyhole(cx.painter, c, z, k.hole.mix(k.hole_lit, l.lit));
                    }
                }
            }
            if l.name.is_empty() {
                continue;
            }
            let g = cx.text.layout(&l.name, name, None, lumen_text::TextAlign::Start);
            let x = |w: f32| (f.x - w / 2.0).clamp(r.min.x + 8.0, (r.max.x - 8.0 - w).max(r.min.x + 8.0));
            cx.painter.text(cx.text, &g, vec2(x(g.width), f.y + 10.0), k.name);
            if !l.sub.is_empty() {
                let color = if l.glass == Glass::Broken { k.sub_broken } else { k.sub.mix(k.sub_lit, if l.reach >= 0.9 { l.lit } else { 0.0 }) };
                let s = cx.text.layout(&l.sub, sub, None, lumen_text::TextAlign::Start);
                cx.painter.text(cx.text, &s, vec2(x(s.width), f.y + 10.0 + name.line_height), color);
            }
        }
        cx.painter.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_falls_off() {
        assert_eq!(falloff(0.0), 0.62);
        assert!((falloff(0.15) - 0.335).abs() < 1e-4);
        assert_eq!(falloff(1.0), 0.0);
        assert_eq!(falloff(3.0), 0.0);
    }

    #[test]
    fn hooks_and_hits_follow_the_ridge() {
        let (top, bottom) = ridge_colors(false, 0, 1, Color::BLACK);
        let lamp = |x, glass| Lamp { x, ridge: 0, post: 60.0, size: 1.0, glass, lit: 0.0, reach: 0.0, name: "a".into(), sub: String::new(), hover: 0.0 };
        let s = Scene {
            sky: sky(false),
            dusk: false,
            stars: 0,
            star_depth: 0.4,
            ridges: vec![Ridge { y: 200.0, roll: 10.0, len: 150.0, phase: 1.0, top, bottom }],
            lamps: vec![lamp(100.0, Glass::Mac { on: true }), lamp(400.0, Glass::Lantern)],
            wires: vec![],
        };
        assert!((s.foot(1).y - 200.0).abs() <= 14.2);
        assert!((s.hook(1).y - (s.foot(1).y - 60.0)).abs() < 1e-3);
        assert!(s.hit(1).contains(s.hook(1)) && s.hit(1).contains(s.foot(1)));
        assert!(!s.hit(1).contains(s.foot(0)));
    }
}
