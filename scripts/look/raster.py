#!/usr/bin/env python3
"""Kontaktbogen als Raster: Spalten = Stände, Zeilen = Ansichten (#341).

    LOOK_LABELS="S,golden,alpin,kueste" python3 scripts/look/raster.py \
        <ausgabe.jpg> <ordner1> <ordner2> …

Jeder Ordner enthält diorama.png, tal.png und nah.png. Geschrieben hat sie
scripts/look/shots.sh, das mit Godot entfallen ist: letzter Stand in e6439904.
Je Zelle das Bild auf ZELLE_B Pixel Breite verkleinert, ohne Beschnitt;
Beschriftung über jeder Spalte. `LOOK_ROWS` wählt die Ansichten
(Standard "diorama,tal,nah").
"""
import os
import sys

from PIL import Image, ImageDraw, ImageFont

ZELLE_B = 1152
RAND = 8
KOPF = 44


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    out = sys.argv[1]
    dirs = sys.argv[2:]
    labels = os.environ.get("LOOK_LABELS", "").split(",") if os.environ.get("LOOK_LABELS") else []
    labels += [os.path.basename(d.rstrip("/")) for d in dirs[len(labels):]]
    rows = os.environ.get("LOOK_ROWS", "diorama,tal,nah").split(",")
    cells = [[Image.open(os.path.join(d, f"{r}.png")).convert("RGB") for d in dirs] for r in rows]
    w0, h0 = cells[0][0].size
    zh = round(ZELLE_B * h0 / w0)
    W = len(dirs) * ZELLE_B + (len(dirs) + 1) * RAND
    H = KOPF + len(rows) * zh + (len(rows) + 1) * RAND
    sheet = Image.new("RGB", (W, H), (16, 18, 22))
    draw = ImageDraw.Draw(sheet)
    try:
        font = ImageFont.truetype("/System/Library/Fonts/Helvetica.ttc", 30)
    except OSError:
        font = ImageFont.load_default()
    for c, label in enumerate(labels[:len(dirs)]):
        draw.text((RAND + c * (ZELLE_B + RAND) + 6, 8), label, fill=(230, 230, 230), font=font)
    for r, row in enumerate(cells):
        for c, img in enumerate(row):
            sheet.paste(img.resize((ZELLE_B, zh), Image.LANCZOS),
                        (RAND + c * (ZELLE_B + RAND), KOPF + RAND + r * (zh + RAND)))
    sheet.save(out, quality=90)
    print(out)
    return 0


if __name__ == "__main__":
    sys.exit(main())
