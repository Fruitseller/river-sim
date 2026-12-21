#!/usr/bin/env python3
"""Packt die Scan-Materialien (#237) in zwei Textur-Arrays für Godot.

    python3 -I scripts/look/pack_scan_materials.py <quell-ordner> <ziel-ordner>

Die Quellsätze (CC0, ambientCG / Poly Haven) liegen NICHT im Repo; welcher Satz
welche Ebene wird, steht in LAYERS unten, Herkunft und SHA-256 der Quellen in
game/assets/materials/MANIFEST.md. Ergebnis (Ebenen senkrecht gestapelt, je
SIZE×SIZE, von Godot als Texture2DArray importiert):

  scan_albedo.png  RGB Albedo (sRGB), mittlere lineare Helligkeit je Ebene auf
                   SCAN_ALBEDO_MEAN normiert und um DESATURATE (oder den Wert
                   der Ebene) entsättigt (den Ton setzt der Shader); A Höhe, je
                   Ebene auf 0 … 1 gestreckt.
  scan_normal.png  RG Normale (OpenGL), B Rauheit, A 255.

Normiert wird, damit der Shader Albedo / SCAN_ALBEDO_MEAN als Detail um 1 lesen und
die Grundfarben behalten kann (Fels dunkelgrau seit #174 D).

Der Shader ist die eine Quelle des Vertrags (Issue #259): den Mittelwert liest das
Skript als SCAN_ALBEDO_MEAN aus game/shaders/scan_material.gdshaderinc, und
jede Ebene in LAYERS muss dort als SCAN_<NAME> mit ihrem Index stehen. Fehlt
etwas oder passt die Reihenfolge nicht, bricht das Skript vor dem Packen ab;
ohne Packlauf prüft dasselbe SimCoreTests/ScanMaterialPackTests.swift.
"""
import hashlib
import re
import sys
from pathlib import Path

import numpy as np
from PIL import Image

SHADER = Path(__file__).resolve().parents[2] / "game/shaders/scan_material.gdshaderinc"
SIZE = 1024
DESATURATE = 0.5

# Ebene → (Quellordner, Dateimuster für Albedo, Normal-GL, Rauheit, Höhe[,
# Entsättigung, Standard DESATURATE]).
# Index der Ebene == Listenplatz, geprüft gegen SCAN_<NAME> im Shader.
def _ph(n, res="1k"):
    return {"albedo": [f"{n}_diff_{res}.png"], "normal": [f"{n}_nor_gl_{res}.png"],
            "rough": [f"{n}_rough_{res}.png"], "height": [f"{n}_disp_{res}.png"]}


def _acg(n):
    return {"albedo": [f"{n}_1K-PNG_Color.png"], "normal": [f"{n}_1K-PNG_NormalGL.png"],
            "rough": [f"{n}_1K-PNG_Roughness.png"], "height": [f"{n}_1K-PNG_Displacement.png"]}


LAYERS = [
    ("rock_bedded", "polyhaven_dark_rock_02", _ph("dark_rock_02")),
    ("rock_jointed", "ambientcg_Rock030", _acg("Rock030")),
    ("scree", "ambientcg_Rocks006", _acg("Rocks006")),
    ("gravel", "polyhaven_ganges_river_pebbles", _ph("ganges_river_pebbles")),
    ("sand", "polyhaven_aerial_beach_02", _ph("aerial_beach_02")),
    # #341: Luftbild-Sätze für Fels unterhalb der Waldgrenze, Grashang und
    # Wiese, aus 2K-Quellen (mehr Korn je Ebene) und NICHT entsättigt: ihre
    # Farbe trägt die Wiese mit, der Shader tönt nur nach.
    ("mossy_rock", "polyhaven_aerial_rocks_02", _ph("aerial_rocks_02", "2k"), 0.0),
    ("hillside", "polyhaven_aerial_rocks_04", _ph("aerial_rocks_04", "2k"), 0.0),
    ("meadow", "polyhaven_aerial_grass_rock", _ph("aerial_grass_rock", "2k"), 0.0),
    # #341 Fels und Wände: Felswand im echten Maßstab (20 m, Klüfte und
    # Risse) für Wände und Felsköpfe, und Altschnee aus der Luft (80 m, Schutt
    # sticht durch) für die Schneekante. Aus 2K-Quellen.
    ("cliff", "polyhaven_marble_cliff_05", _ph("marble_cliff_05", "2k")),
    ("snow_field", "polyhaven_snow_field_aerial",
     {"albedo": ["snow_field_aerial_col_2k.png"], "normal": ["snow_field_aerial_nor_gl_2k.png"],
      "rough": ["snow_field_aerial_rough_2k.png"], "height": ["snow_field_aerial_height_2k.png"]}, 0.0),
]


def shader_contract(path: Path = SHADER) -> float:
    """Liest SCAN_ALBEDO_MEAN aus dem Shader-Include und prüft die Ebenen-
    Indizes gegen LAYERS. Gibt den Albedo-Mittelwert zurück."""
    # Wie der Swift-Wächter (SourceProbe): Kommentare in EINEM Durchlauf von
    # links (ein `/*` in einem `//`-Kommentar öffnet keinen Block), bei
    # doppelter Definition gilt die erste.
    code = re.sub(r"//[^\n]*|/\*.*?\*/", "", path.read_text(encoding="utf-8"), flags=re.S)
    consts = {}
    for key, value in re.findall(r"const\s+float\s+(SCAN_\w+)\s*=\s*([-+0-9.eE]+)\s*;", code):
        consts.setdefault(key, value)
    if "SCAN_ALBEDO_MEAN" not in consts:
        raise SystemExit(f"{path}: SCAN_ALBEDO_MEAN fehlt")
    for index, (name, *_) in enumerate(LAYERS):
        key = f"SCAN_{name.upper()}"
        if key not in consts:
            raise SystemExit(f"{path}: {key} fehlt (Ebene {index} in LAYERS)")
        if float(consts[key]) != float(index):
            raise SystemExit(f"{path}: {key} = {consts[key]}, in LAYERS steht die Ebene "
                             f"an Platz {index}; Reihenfolge angleichen und neu packen")
    return float(consts["SCAN_ALBEDO_MEAN"])


def srgb_to_lin(c):
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def lin_to_srgb(c):
    c = np.clip(c, 0.0, 1.0)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def find(folder: Path, patterns):
    for pat in patterns:
        hits = sorted(folder.glob(pat))
        if hits:
            return hits[0]
    raise SystemExit(f"{folder}: keine Datei zu {patterns}")


def load(path: Path, mode: str) -> np.ndarray:
    img = Image.open(path)
    if img.mode in ("I;16", "I;16B", "I"):
        arr = np.asarray(img, dtype=np.float64)
        arr = arr / (65535.0 if arr.max() > 255 else 255.0)
        img = Image.fromarray((arr * 255).astype(np.uint8))
    img = img.convert(mode).resize((SIZE, SIZE), Image.LANCZOS)
    return np.asarray(img, dtype=np.float64) / 255.0


def pack(src: Path, dst: Path):
    albedo_mean = shader_contract()
    albedo_rows, normal_rows, used = [], [], []
    for name, folder, pats, *rest in LAYERS:
        desaturate = rest[0] if rest else DESATURATE
        d = src / folder
        f_alb = find(d, pats["albedo"])
        f_nor = find(d, pats["normal"])
        f_rgh = find(d, pats["rough"])
        f_hgt = find(d, pats["height"])
        used += [f_alb, f_nor, f_rgh, f_hgt]
        lin = srgb_to_lin(load(f_alb, "RGB"))
        lum = lin @ np.array([0.2126, 0.7152, 0.0722])
        lin = lin + (lum[..., None] - lin) * desaturate
        lin *= albedo_mean / max(lum.mean(), 1e-4)
        hgt = load(f_hgt, "L")
        lo, hi = np.percentile(hgt, [1, 99])
        hgt = np.clip((hgt - lo) / max(hi - lo, 1e-4), 0, 1)
        alb = np.dstack([lin_to_srgb(lin), hgt])
        nor = load(f_nor, "RGB")
        rgh = load(f_rgh, "L")
        nrm = np.dstack([nor[..., 0], nor[..., 1], rgh, np.ones_like(rgh)])
        albedo_rows.append(alb)
        normal_rows.append(nrm)
        print(f"{name}: {folder} (Helligkeit vorher {lum.mean():.3f} linear)")
    dst.mkdir(parents=True, exist_ok=True)
    for fname, rows in (("scan_albedo.png", albedo_rows), ("scan_normal.png", normal_rows)):
        arr = (np.clip(np.vstack(rows), 0, 1) * 255 + 0.5).astype(np.uint8)
        Image.fromarray(arr, "RGBA").save(dst / fname, optimize=True)
        sha = hashlib.sha256((dst / fname).read_bytes()).hexdigest()
        print(f"{fname}: {(dst / fname).stat().st_size / 1e6:.1f} MB  sha256 {sha}")
    print(f"Gepackt mit `SCAN_ALBEDO_MEAN = {albedo_mean!r}` (Zeile für MANIFEST.md)")
    print("Quellen:")
    for f in used:
        print(f"  {hashlib.sha256(f.read_bytes()).hexdigest()}  {f.relative_to(src)}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    pack(Path(sys.argv[1]), Path(sys.argv[2]))
