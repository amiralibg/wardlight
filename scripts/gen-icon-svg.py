#!/usr/bin/env python3
"""Writes the icon source SVGs in assets/icon/ (flat colors only).

  icon.svg          master emblem on the macOS squircle (1024 grid)
  icon-macos.svg    macOS: 824 px squircle at 100,100, flat slab for depth
  icon-windows.svg  Windows: flatter full tile, no slab
  icon-linux.svg    GNOME: rounded square with a bottom edge (thickness)
  icon-small.svg    16-32 px: no ticks, heavier shield, fills the tile

Then run `cargo run -p wardlight-brand` to rasterize.
"""
import math, pathlib

OUT = pathlib.Path(__file__).resolve().parent.parent / "assets" / "icon"
SHIELD = "M32 6 C39 9.5 46 11 53 11.5 V29 C53 43 44 52.5 32 58 C20 52.5 11 43 11 29 V11.5 C18 11 25 9.5 32 6 Z"
KEYHOLE = "M32 21 a7 7 0 0 1 3.6 13 l2.2 9 h-11.6 l2.2 -9 A7 7 0 0 1 32 21 Z"
SHIELD_HEAVY = "M32 5 C40 9 47.5 10.5 55 11 V29.5 C55 44 45 54 32 60 C19 54 9 44 9 29.5 V11 C16.5 10.5 24 9 32 5 Z"
KEYHOLE_HEAVY = "M32 19 a8.5 8.5 0 0 1 4.4 15.8 l2.4 9.2 h-13.6 l2.4 -9.2 A8.5 8.5 0 0 1 32 19 Z"
RIM, CORE, BODY, INK = "#AEBBFF", "#FFB547", "#0B0B0E", "#030304"


def ticks(cx, cy, r1, r2, n=30, width=13, lit=0):
    out = []
    for i in range(n):
        a = i / n * math.tau - math.pi / 2
        color, op = (CORE, 1) if i < lit else (RIM, 0.30)
        out.append(
            f'<line x1="{cx + math.cos(a) * r1:.1f}" y1="{cy + math.sin(a) * r1:.1f}" '
            f'x2="{cx + math.cos(a) * r2:.1f}" y2="{cy + math.sin(a) * r2:.1f}" '
            f'stroke="{color}" stroke-opacity="{op}" stroke-width="{width}" stroke-linecap="round"/>'
        )
    return "\n    ".join(out)


def emblem(cx=512, cy=512, scale=7.4, with_ticks=True, heavy=False):
    shield, key, stroke = (SHIELD_HEAVY, KEYHOLE_HEAVY, 7) if heavy else (SHIELD, KEYHOLE, 5)
    t = f'<g transform="translate({cx} {cy}) scale({scale}) translate(-32 -32)">'
    halo = ""  # no glow: flat shapes only
    body = (f'{t}{halo}<path d="{shield}" fill="none" stroke="{RIM}" stroke-width="{stroke}" stroke-linejoin="round"/>'
            f'<path d="{key}" fill="{CORE}"/></g>')
    if with_ticks:
        body = f"<g>\n    {ticks(cx, cy, 318, 352)}\n  </g>\n  " + body
    return body


def svg(content):
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">\n  {content}\n</svg>\n'


def macos(with_ticks=True, heavy=False, scale=7.4):
    # Apple grid: 824x824 body at (100, 100). Depth comes from a flat slab
    # under the body and a 1-unit top highlight, not from gradients.
    return svg(
        '<rect x="100" y="116" width="824" height="824" rx="186" fill="#000" fill-opacity="0.45"/>\n  '
        f'<rect x="100" y="100" width="824" height="824" rx="186" fill="{BODY}"/>\n  '
        '<rect x="102" y="102" width="820" height="820" rx="184" fill="none" stroke="#fff" stroke-opacity="0.09" stroke-width="4"/>\n  '
        + emblem(with_ticks=with_ticks, heavy=heavy, scale=scale)
    )


def windows():
    return svg(f'<rect x="64" y="64" width="896" height="896" rx="150" fill="{BODY}"/>\n  ' + emblem(scale=7.8))


def linux():
    # GNOME HIG: a rounded square with visible thickness at the bottom edge.
    return svg(
        f'<rect x="96" y="120" width="832" height="832" rx="150" fill="{INK}"/>\n  '
        f'<rect x="96" y="96" width="832" height="808" rx="150" fill="#131318"/>\n  '
        + emblem(cy=500, scale=7.2)
    )


def small():
    return svg(f'<rect x="32" y="32" width="960" height="960" rx="210" fill="{BODY}"/>\n  ' + emblem(with_ticks=False, heavy=True, scale=13.2))


OUT.mkdir(parents=True, exist_ok=True)
for name, data in {
    "icon.svg": macos(),
    "icon-macos.svg": macos(),
    "icon-windows.svg": windows(),
    "icon-linux.svg": linux(),
    "icon-small.svg": small(),
}.items():
    (OUT / name).write_text(data)
    print("wrote", OUT / name)
