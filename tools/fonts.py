"""Makes the app's fonts from the variable Magnus Sans.

    python3 -I tools/fonts.py <MagnusSans.woff2>        needs fonttools and brotli

egui cannot choose font features or optical size, so what the app needs is built in:
the drawing for small text, and a cut for codes and numbers with figures of one width
and an I, l and 0 that cannot be mixed up.
"""
import sys
from pathlib import Path

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

OUT = Path(__file__).resolve().parent.parent / "assets" / "fonts"
# the app writes at 11 to 15 points
OPTICAL_SIZE = 13
# ascent and descent, in parts of the text size: room for a line, with the capitals in the middle of it
LINE = 1.3


def feature(font, tag):
    """What one feature puts in place of each glyph."""
    gsub = font["GSUB"].table
    swaps = {}
    for record in gsub.FeatureList.FeatureRecord:
        if record.FeatureTag != tag:
            continue
        for index in record.Feature.LookupListIndex:
            for table in gsub.LookupList.Lookup[index].SubTable:
                table = getattr(table, "ExtSubTable", table)
                if table.LookupType == 1:
                    swaps.update(table.mapping)
    return swaps


def cut(source, name, weight, features=()):
    font = instantiateVariableFont(TTFont(source), {"wght": weight, "opsz": OPTICAL_SIZE})
    cmap = font.getBestCmap()
    for tag in features:
        swaps = feature(font, tag)
        assert swaps, f"no {tag} in the font"
        if tag == "tnum":  # the signs in it are as wide as figures, which leaves holes in "Ctrl+Shift"
            swaps = {glyph: swaps[glyph] for glyph in (cmap[ord(c)] for c in "0123456789")}
        for table in font["cmap"].tables:
            table.cmap = {code: swaps.get(glyph, glyph) for code, glyph in table.cmap.items()}
    unit = font["head"].unitsPerEm
    line, middle = LINE * unit, font["OS/2"].sCapHeight / 2
    top, bottom = round(middle + line / 2), round(middle - line / 2)
    font["hhea"].ascent, font["hhea"].descent, font["hhea"].lineGap = top, bottom, 0
    os2 = font["OS/2"]
    os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap = top, bottom, 0
    for record in list(font["name"].names):
        if record.nameID in (4, 6):
            record.string = f"Magnus Sans {name}" if record.nameID == 4 else f"MagnusSans-{name}"
    font.flavor = None
    font.save(OUT / f"MagnusSans-{name}.ttf")
    print(name, len(cmap), "characters")


if __name__ == "__main__":
    cut(sys.argv[1], "Regular", 400)
    cut(sys.argv[1], "Medium", 500)
    cut(sys.argv[1], "Code", 400, ("tnum", "ss02"))
