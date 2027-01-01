#!/usr/bin/env python3
"""Builds assets/icon/brands: the marks Wardlight shows next to logins.

They come from Simple Icons (https://simpleicons.org, CC0), packed into a small
font so lumen draws them as crisply as text. Shipping them with the app means
it never asks a website (or an icon service) for a picture, which would tell
them what's in the vault.

    npm pack simple-icons && mkdir pkg && tar xzf simple-icons-*.tgz -C pkg
    python3 scripts/gen-brand-font.py pkg/package

Needs fonttools. Writes brands.ttf and brands.tsv (slug, codepoint, color,
then the other names it goes by).
"""
import json
import re
import sys
import unicodedata
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.misc.transform import Transform
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path

# Clear of Lucide (U+E000…), Nerd Fonts (U+F0001…) and SF Symbols (U+100000…).
FIRST = 0xFD000
EM = 1000
PATH = re.compile(r"[MmLlHhVvCcSsQqTtAaZz0-9eE ,.\-+]+")


def key(s: str) -> str:
    """What the app looks a name up by: lowercase letters and digits."""
    s = unicodedata.normalize("NFKD", s).encode("ascii", "ignore").decode().lower()
    return re.sub(r"[^a-z0-9]", "", s)


def outline(path: str, place: Transform):
    """The path as a TrueType glyph. The y flip turns contours around, which
    TrueType doesn't mind."""
    for error in (1.0, 3.0, 8.0):  # of 1000 units
        pen = TTGlyphPen(None)
        try:
            parse_path(path, TransformPen(Cu2QuPen(pen, error), place))
            return pen.glyph()
        except (AttributeError, TypeError, ValueError):
            continue
    return None


def main(package: Path) -> None:
    out = Path(__file__).resolve().parent.parent / "assets/icon/brands"
    out.mkdir(parents=True, exist_ok=True)
    data = json.loads((package / "data/simple-icons.json").read_text())
    icons = data["icons"] if isinstance(data, dict) else data
    glyphs, cmap, rows = {}, {}, []
    empty = TTGlyphPen(None).glyph()
    glyphs[".notdef"] = empty
    # SVG is 24 wide with y down; a font's em has y up.
    place = Transform(EM / 24, 0, 0, -EM / 24, 0, EM)
    for icon in sorted(icons, key=lambda i: i["title"].lower()):
        slug = icon.get("slug") or key(icon["title"])
        file = package / "icons" / f"{slug}.svg"
        if not file.exists():
            continue
        m = re.search(r'<path d="([^"]+)"', file.read_text())
        if not m or not PATH.fullmatch(m[1]):
            sys.exit(f"{slug}: unexpected SVG")
        glyph = outline(m[1], place)
        if glyph is None:
            print("skipped", slug)
            continue
        code = FIRST + len(rows)
        glyphs[slug], cmap[code] = glyph, slug
        names = {key(icon["title"])}
        for group in icon.get("aliases", {}).values():
            for a in group.values() if isinstance(group, dict) else group:
                names.add(key(a["title"] if isinstance(a, dict) else a))
        names -= {slug, ""}
        rows.append("\t".join([slug, f"{code:x}", icon["hex"].lower(), *sorted(names)]))
    order = list(glyphs)
    fb = FontBuilder(EM, isTTF=True)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    fb.setupHorizontalMetrics({g: (EM, 0) for g in order})
    # The em box is the whole line, so a mark fills its size exactly.
    fb.setupHorizontalHeader(ascent=EM, descent=0)
    fb.setupOS2(sTypoAscender=EM, sTypoDescender=0, usWinAscent=EM, usWinDescent=0)
    fb.setupNameTable({"familyName": "Wardlight Brands", "styleName": "Regular", "psName": "WardlightBrands-Regular"})
    fb.setupPost(keepGlyphNames=False)
    fb.save(out / "brands.ttf")
    (out / "brands.tsv").write_text("\n".join(rows) + "\n")
    print(len(rows), "marks,", (out / "brands.ttf").stat().st_size // 1024, "KB")


main(Path(sys.argv[1]))
