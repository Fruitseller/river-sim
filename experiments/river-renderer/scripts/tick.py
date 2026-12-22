#!/usr/bin/env python3
"""Tick-Kurve des Zeitraffers auswerten: Kann man den Takt der Übernahmen SEHEN?

  scripts/tick.py <ordner>…              je Ordner eine Zeile (kurve.csv aus riversim --lapse --rate --out)
  scripts/tick.py --bild kurven.png <ordner>…   dazu die Kurven untereinander

Je Lauf, auf den Landpixeln (Anteil mit Helligkeitsänderung über 3 von 255 je Bild):
  Abstand     Median der Sekunden zwischen zwei Übernahmen
  dazwischen  Median der Bilder ohne Übernahme
  am Tausch   Median der Tausch-Bilder (größtes der Bilder 0 bis +2)
  Verhältnis  beides geteilt. Ziel: 1
  geballt     Anteil aller Veränderung, der über das Dazwischen hinaus auf Tausch-Bilder fällt. Ziel: 0
  erraten     So viele der Übernahmen findet, wer nur die höchsten Spitzen der Kurve nimmt,
              in Klammern der Zufall. Ziel: Zufall
  grob        dazwischen / am Tausch, gezählt auf ein Viertel je Achse und ab 18 von 255
"""
import csv
import sys
from pathlib import Path

import numpy as np

NEAR = 2  # Bilder nach dem Tausch, die noch dazugehören


def load(folder):
    rows = list(csv.DictReader(open(Path(folder) / "kurve.csv")))[1:]
    return {k: np.array([float(r[k]) for r in rows]) for k in rows[0]}


def guess(v, count, gap):
    """Die `count` höchsten Spitzen, mindestens `gap` Bilder auseinander."""
    found = []
    for k in np.argsort(-v, kind="stable"):
        if all(abs(k - f) >= gap for f in found):
            found.append(k)
            if len(found) == count:
                break
    return np.array(sorted(found))


def judge(c, name="land3"):
    v, t = c[name], c["sekunde"]
    swaps = np.flatnonzero(np.diff(c["stand"], prepend=c["stand"][0]) > 0)
    near = np.zeros(len(v), bool)
    for s in swaps:
        near[s : s + NEAR + 1] = True
    base = np.median(v[~near])
    out = {"bilder": len(v), "tausche": len(swaps), "dazwischen": base}
    if len(swaps) < 3:
        return out | {"abstand": np.nan, "tausch": np.nan, "verhaeltnis": np.nan, "geballt": np.nan, "treffer": np.nan, "zufall": np.nan}
    peak = np.median([v[s : s + NEAR + 1].max() for s in swaps])
    extra = np.clip(v - base, 0, None)
    gap = max(2, int(0.3 * np.median(np.diff(swaps))))
    seen = guess(v, len(swaps), gap)
    hit = np.mean([np.any((seen >= s - 1) & (seen <= s + NEAR)) for s in swaps])
    # Zufall: dieselben Spitzen, die Übernahmen verschoben.
    moved = [
        np.mean([np.any((seen >= (s + d) % len(v) - 1) & (seen <= (s + d) % len(v) + NEAR)) for s in swaps])
        for d in range(len(v))
    ]
    return out | {
        "abstand": np.median(np.diff(t[swaps])),
        "tausch": peak,
        "verhaeltnis": peak / max(base, 1e-3),
        "geballt": extra[near].sum() / max(v.sum(), 1e-9),
        "treffer": hit,
        "zufall": np.mean(moved),
    }


def draw(runs, file):
    from PIL import Image, ImageDraw, ImageFont

    try:
        font = ImageFont.truetype("/System/Library/Fonts/Helvetica.ttc", 22)
    except OSError:
        font = ImageFont.load_default(size=22)
    w, h = 1800, 220
    image = Image.new("RGB", (w, h * len(runs)), "white")
    d = ImageDraw.Draw(image)
    top = max(np.percentile(c["land3"], 99.7) for _, c in runs) * 1.1
    for k, (name, c) in enumerate(runs):
        y0, t = h * k + h - 26, c["sekunde"]
        x = lambda s: 20 + (w - 40) * (s - t[0]) / (t[-1] - t[0])
        y = lambda v: y0 - (h - 60) * min(v / top, 1)
        for s in np.flatnonzero(np.diff(c["stand"], prepend=c["stand"][0]) > 0):
            d.line([(x(t[s]), y0), (x(t[s]), y0 - h + 60)], fill=(235, 150, 130), width=2)
        d.line([(x(a), y(b)) for a, b in zip(t, c["land3"])], fill=(30, 60, 120), width=2)
        d.line([(20, y0), (w - 20, y0)], fill=(120, 120, 120))
        d.text((24, h * k + 4), f"{name}   (0 bis {top:.1f} % der Landpixel je Bild, rot = Übernahme)", fill="black", font=font)
    image.save(file)


def main(args):
    picture = None
    if args and args[0] == "--bild":
        picture, args = args[1], args[2:]
    if not args:
        sys.exit(__doc__)
    runs = [(Path(a).name, load(a)) for a in args]
    print("| Lauf | Übernahmen | Abstand (s) | dazwischen (%) | am Tausch (%) | Verhältnis | geballt | erraten (Zufall) | grob |")
    print("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
    for name, c in runs:
        j, g = judge(c), judge(c, "land18")
        print(
            f"| {name} | {j['tausche']} | {j['abstand']:.2f} | {j['dazwischen']:.2f} | {j['tausch']:.2f} | "
            f"{j['verhaeltnis']:.1f} | {100 * j['geballt']:.0f} % | {100 * j['treffer']:.0f} % ({100 * j['zufall']:.0f} %) | {g['dazwischen']:.2f} / {g['tausch']:.2f} |"
        )
    if picture:
        draw(runs, picture)


if __name__ == "__main__":
    main(sys.argv[1:])
