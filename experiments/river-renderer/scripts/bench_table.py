#!/usr/bin/env python3
"""Tabelle aus den Läufen von scripts/bench-ab.sh: bench_table.py <ordner>.

Mittel und Median je Fall und Seite sind Mediane über die Runden, p95 und
längstes Bild der SCHLECHTESTE Wert über die Runden (die Grenze der Abnahme muss jede halten).
"""
import glob
import json
import os
import re
import statistics
import sys

SIDES = ["godot", "fenster", "offscreen"]
LIMIT = 33.3


def power(folder):
    path = os.path.join(folder, "strom.tsv")
    if not os.path.exists(path):
        return
    with open(path) as f:
        rows = [line.rstrip("\n").split("\t") for line in f][1:]
    if not rows:
        return
    dropped = sum(r[-1] == "nein" for r in rows)
    charge = [int(r[k]) for r in rows for k in (1, 5) if r[k]]
    mains = all(r[2] == "ja" and r[6] == "ja" for r in rows)
    names = {"0": "automatisch", "1": "STROMSPAREND", "2": "hohe Leistung"}
    modes = sorted({names.get(r[k], "unbekannt") for r in rows for k in (3, 7)})
    print(f"\nStrom über {len(rows)} Blöcke, davon {dropped} verworfen: Akku {min(charge)}–{max(charge)} %, "
          f"Netzteil {'durchgehend' if mains else 'NICHT durchgehend'}, "
          f"Energiemodus {', '.join(modes)}.")


def main(folder):
    runs = {}
    for path in sorted(glob.glob(os.path.join(folder, "lauf-*.json"))):
        _, case, side = re.match(r"lauf-(\d+)-(.+)-([a-z]+)\.json", os.path.basename(path)).groups()
        with open(path) as f:
            runs.setdefault((case, side), []).append(json.load(f))
    if not runs:
        sys.exit("keine Läufe")
    cases = list(dict.fromkeys(case for case, _ in runs))
    names = {"godot": "Godot, Fenster", "fenster": "rr, Fenster", "offscreen": "rr, offscreen"}
    print("| Fall | Seite | Runden | Mittel ms | Median ms | p95 ms | längstes ms | p95 ≤ 33,3 | Hinweis |")
    print("| --- | --- | ---: | ---: | ---: | ---: | ---: | --- | --- |")
    for case in cases:
        for side in SIDES:
            group = runs.get((case, side))
            if not group:
                continue
            stat = lambda key, pick: pick([r["frame_ms"][key] for r in group])
            mean, median = stat("mean", statistics.median), stat("median", statistics.median)
            p95, longest = stat("p95", max), stat("max", max)
            notes = []
            if side != "offscreen" and median < 1000.0 / 120.0 * 1.04:
                notes.append("am Schirmtakt gedeckelt, kein Kostenmaß")
            if any(r.get("foreign_load") for r in group):
                notes.append("fremde Last gemeldet")
            print(f"| {case} | {names[side]} | {len(group)} | {mean:.2f} | {median:.2f} | {p95:.2f} | {longest:.1f} | "
                  f"{'ja' if p95 <= LIMIT else 'NEIN'} | {'; '.join(notes)} |")
    power(folder)
    print("\nRandbedingungen (erster Lauf je Seite):\n")
    for side in SIDES:
        first = next((g[0] for (_, s), g in runs.items() if s == side), None)
        if first is None:
            continue
        scaler = first.get("upscaler") or first["conditions"].split()[-1]
        vsync = f", VSync {'an' if first['vsync'] else 'aus'}" if "vsync" in first else ""
        print(f"- **{names[side]}**: {first['adapter']}; {first['mode']}{vsync}; Ausgabe "
              f"{first['output'][0]}×{first['output'][1]}, intern {first['internal'][0]}×{first['internal'][1]}, "
              f"Hochskalierung {scaler}; {first['warmup_frames']} Aufwärmbilder")
        effects = first.get("effects") or first.get("switches")
        print(f"  Effekte: {', '.join(f'{k}={v:g}' if isinstance(v, float) else f'{k}={v}' for k, v in effects.items())}")


if __name__ == "__main__":
    main(sys.argv[1])
