"""Makes assets/fonts/hugeicons.ttf, the icons of the app, from the free Hugeicons.

    pip install fonttools skia-pathops
    npm pack @hugeicons/core-free-icons     (then unpack it)
    python tools/icons.py <unpacked package folder>

The order and the names are those of `theme::icon`. The first icon is U+E000.
"""

import json
import re
import sys
from pathlib import Path

import pathops
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path

ICONS = [
    ("PIN", "Pin02"),
    ("CLOSE", "Cancel01"),
    ("MINIMIZE", "MinusSign"),
    ("MAXIMIZE", "Square"),
    ("PANEL", "PanelRight"),  # not used now, but the order is fixed
    ("IMAGE", "Image02"),
    ("FILM", "Video01"),
    ("VECTOR", "PenTool03"),
    ("FILE", "File02"),
    ("OPACITY", "Blend"),
    ("SOLO", "Focus"),
    ("FOLDER", "Folder01"),
    ("DOWN", "ArrowDown01"),
    ("RIGHT", "ArrowRight01"),
    ("PLAY", "Play"),
    ("CHECK", "Tick02"),
    ("BACK", "ArrowLeft01"),
    ("UP", "ArrowUp02"),
    ("SEARCH", "Search01"),
    ("GRID", "GridView"),
    ("LIST", "ListView"),
    ("OPTIONS", "PreferenceHorizontal"),
    ("NEW_FOLDER", "FolderAdd"),
    ("DRIVE", "HardDrive"),
    ("OFFLINE", "CloudOff"),
    ("UNPIN", "PinOff"),
    ("PLUS", "PlusSign"),
    ("WARNING", "Alert02"),
    ("PLACES", "SidebarLeft01"),
    ("PEN", "PencilEdit02"),
    ("ERASER", "Eraser"),
    ("UNDO", "ArrowTurnBackward"),
    ("REDO", "ArrowTurnForward"),
    ("FORK", "GitBranch"),
    ("TRASH", "Delete02"),
    ("CARD", "Note01"),
    ("STICKY", "StickyNote02"),
    ("TEXT", "Text"),
    ("SPOT", "Location01"),
    ("TASKS", "CheckList"),
    ("PALETTE", "PaintBoard"),
    ("CALENDAR", "Calendar03"),
    ("FRAME", "Frame"),
]
FIRST = 0xE000
GRID = 24
EM = 2400
CIRCLE = 0.5522847498


def shapes(package, name):
    """The shapes of an icon. The file is read as text and never run."""
    text = (Path(package) / "dist" / "esm" / f"{name}Icon.js").read_text()
    array = text[text.index("[") : text.index("];") + 1]
    array = re.sub(r"([{,]\s*)(\w+):", r'\1"\2":', array)
    return json.loads(array)


def oval(pen, cx, cy, rx, ry):
    kx, ky = rx * CIRCLE, ry * CIRCLE
    pen.moveTo((cx + rx, cy))
    pen.curveTo((cx + rx, cy + ky), (cx + kx, cy + ry), (cx, cy + ry))
    pen.curveTo((cx - kx, cy + ry), (cx - rx, cy + ky), (cx - rx, cy))
    pen.curveTo((cx - rx, cy - ky), (cx - kx, cy - ry), (cx, cy - ry))
    pen.curveTo((cx + kx, cy - ry), (cx + rx, cy - ky), (cx + rx, cy))
    pen.closePath()


def box(pen, x, y, w, h, r):
    k = r * (1 - CIRCLE)
    pen.moveTo((x + r, y))
    pen.lineTo((x + w - r, y))
    pen.curveTo((x + w - k, y), (x + w, y + k), (x + w, y + r))
    pen.lineTo((x + w, y + h - r))
    pen.curveTo((x + w, y + h - k), (x + w - k, y + h), (x + w - r, y + h))
    pen.lineTo((x + r, y + h))
    pen.curveTo((x + k, y + h), (x, y + h - k), (x, y + h - r))
    pen.lineTo((x, y + r))
    pen.curveTo((x, y + k), (x + k, y), (x + r, y))
    pen.closePath()


def outline(package, name):
    """The icon as one filled path, in units of the font with y upwards."""
    parts = []
    for tag, a in shapes(package, name):
        path = pathops.Path()
        # drawn at the size of the font, so that the curves are cut finely enough
        scale = EM / GRID
        pen = TransformPen(path.getPen(), (scale, 0, 0, -scale, 0, EM))
        n = lambda key, other=0: float(a.get(key, other))
        if tag == "path":
            parse_path(a["d"], pen)
        elif tag == "circle":
            oval(pen, n("cx"), n("cy"), n("r"), n("r"))
        elif tag == "ellipse":
            oval(pen, n("cx"), n("cy"), n("rx"), n("ry"))
        elif tag == "rect":
            box(pen, n("x"), n("y"), n("width"), n("height"), n("rx"))
        elif tag == "line":
            pen.moveTo((n("x1"), n("y1")))
            pen.lineTo((n("x2"), n("y2")))
            pen.endPath()
        else:
            sys.exit(f"{name}: cannot draw <{tag}>")
        if a.get("fill", "none") != "none":
            parts.append(pathops.Path(path))
        if a.get("stroke", "none") != "none":
            cap = {"round": pathops.LineCap.ROUND_CAP, "square": pathops.LineCap.SQUARE_CAP}.get(a.get("strokeLinecap"), pathops.LineCap.BUTT_CAP)
            join = {"round": pathops.LineJoin.ROUND_JOIN, "bevel": pathops.LineJoin.BEVEL_JOIN}.get(a.get("strokeLinejoin"), pathops.LineJoin.MITER_JOIN)
            path.stroke(n("strokeWidth", 1) * scale, cap, join, n("strokeMiterlimit", 4))
            parts.append(path)
    whole = pathops.Path()
    for part in parts:
        part.convertConicsToQuads(0.5)
        whole = pathops.op(whole, part, pathops.PathOp.UNION)
        whole.convertConicsToQuads(0.5)
    return whole


def make(package, icons, out):
    glyphs = {".notdef": TTGlyphPen(None).glyph()}
    for name, source in icons:
        pen = TTGlyphPen(None)
        outline(package, source).draw(Cu2QuPen(pen, 1.0, reverse_direction=False))
        glyphs[name] = pen.glyph()
    names = list(glyphs)
    font = FontBuilder(EM, isTTF=True)
    font.setupGlyphOrder(names)
    font.setupCharacterMap({FIRST + i: name for i, name in enumerate(names[1:])})
    font.setupGlyf(glyphs)
    font.setupHorizontalMetrics({n: (EM, getattr(font.font["glyf"][n], "xMin", 0)) for n in names})
    font.setupHorizontalHeader(ascent=EM, descent=0)
    font.setupNameTable({"familyName": "Hugeicons for Reference", "styleName": "Regular", "licenseDescription": "MIT License, Copyright (c) 2025 Hugeicons"})
    font.setupOS2(sTypoAscender=EM, sTypoDescender=0, usWinAscent=EM, usWinDescent=0)
    font.setupPost()
    font.save(out)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    make(sys.argv[1], ICONS, Path(__file__).parent.parent / "assets" / "fonts" / "hugeicons.ttf")
