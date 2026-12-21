#!/usr/bin/env python3
"""Prüft einen Szenen-Export (Issue #344, docs/EXPORT_FORMAT.md), nur Standardbibliothek.

    python3 experiments/river-renderer/scripts/check_export.py <export-ordner> [...]

Geprüft: Manifest lesbar, Format und Version, Pflichtfelder, jede Pufferdatei hat
genau prod(shape) * sizeof(dtype) Bytes, Raster haben die Form [n, n(, k)],
Mesh-Attribute haben dieselbe Vertexzahl und alle Indizes liegen in [0, Vertexzahl),
Dateien godot.png und world.<ext> sind da. Exit 1 bei jedem Fehler.
"""
import array
import json
import math
import os
import sys

FORMAT, VERSION = "river-sim-scene", 1
DTYPES = {"f32": ("f", 4), "f16": (None, 2), "u8": ("B", 1), "u16": ("H", 2),
          "i32": ("i", 4), "u32": ("I", 4)}
REQUIRED = {
    "source": ["git_sha", "build_stamp", "godot", "created_utc", "env"],
    "world": ["seed", "year", "n", "world_size", "sea_level", "height_scale",
              "height_floor", "height_ceiling", "grid_origin", "cell", "axes"],
    "camera": ["world_from_camera", "fov_y_deg", "near", "far", "viewport",
               "render_scale", "quality", "orbit"],
    "light": ["sun_direction", "sun_color", "sun_energy", "ambient"],
}
FRAME_RASTERS = ["heights", "filled", "water", "color", "surface", "cover", "flow",
                 "protect", "forest", "plume"]
FRAME_OTHER = ["bands", "spray", "ribbon_verts", "ribbon_indices", "corridor_verts",
               "corridor_indices"]
CALIBRATION_GROUPS = ["water", "water_contract", "relief", "canopy", "material", "spray",
                      "contract"]


def check(folder):
    errors = []
    err = errors.append
    try:
        with open(os.path.join(folder, "manifest.json")) as f:
            m = json.load(f)
    except (OSError, ValueError) as e:
        return [f"manifest.json nicht lesbar: {e}"]
    if m.get("format") != FORMAT or m.get("version") != VERSION:
        err(f"format/version {m.get('format')}/{m.get('version')} statt {FORMAT}/{VERSION}")
    for section, keys in REQUIRED.items():
        for k in keys:
            if k not in m.get(section, {}):
                err(f"Pflichtfeld fehlt: {section}.{k}")
    w = m.get("world", {})
    n = w.get("n", 0)
    if w and not math.isclose(w["cell"], w["world_size"] / (n - 1), rel_tol=1e-6):
        err(f"world.cell {w['cell']} != world_size/(n-1)")
    cam = m.get("camera", {})
    if len(cam.get("world_from_camera", [])) != 16:
        err("camera.world_from_camera hat keine 16 Werte")
    sun = m.get("light", {}).get("sun_direction", [0, 0, 0])
    if not math.isclose(math.hypot(*sun), 1.0, rel_tol=1e-4):
        err(f"light.sun_direction nicht normiert: {sun}")
    cal = m.get("calibration", {})
    for g in CALIBRATION_GROUPS:
        if not cal.get(g):
            err(f"calibration.{g} fehlt oder leer")
    for fname in ["godot.png", w.get("file", "world.?")]:
        if not os.path.isfile(os.path.join(folder, fname)):
            err(f"Datei fehlt: {fname}")

    buffers = m.get("buffers", {})
    for name in FRAME_RASTERS + FRAME_OTHER:
        if name not in buffers:
            err(f"Frame-Puffer fehlt: {name}")
    counts = {}
    for name, b in buffers.items():
        for k in ["file", "dtype", "shape", "source", "desc"]:
            if k not in b:
                err(f"{name}: Feld {k} fehlt")
        if b.get("dtype") not in DTYPES:
            err(f"{name}: unbekannter dtype {b.get('dtype')}")
            continue
        path = os.path.join(folder, b["file"])
        expect = math.prod(b["shape"]) * DTYPES[b["dtype"]][1]
        try:
            size = os.path.getsize(path)
        except OSError:
            err(f"{name}: Datei {b['file']} fehlt")
            continue
        if size != expect:
            err(f"{name}: {size} Bytes, erwartet {expect} (shape {b['shape']}, {b['dtype']})")
        if name in FRAME_RASTERS and b["shape"][:2] != [n, n]:
            err(f"{name}: Form {b['shape']} ist kein [n, n] Raster (n = {n})")
        counts[name] = b["shape"][0]

    for mesh, spec in m.get("meshes", {}).items():
        attrs = spec.get("attributes", {})
        if "position" not in attrs or "indices" not in spec:
            err(f"Mesh {mesh}: position/indices fehlen")
            continue
        verts = counts.get(attrs["position"])
        for attr, buf in attrs.items():
            if counts.get(buf) != verts:
                err(f"Mesh {mesh}: {attr} ({buf}) hat {counts.get(buf)} statt {verts} Elemente")
        ib = buffers.get(spec["indices"])
        if ib is None or ib["dtype"] not in ("i32", "u32"):
            err(f"Mesh {mesh}: Indexpuffer fehlt oder kein i32/u32")
            continue
        idx = array.array(DTYPES[ib["dtype"]][0])
        with open(os.path.join(folder, ib["file"]), "rb") as f:
            idx.frombytes(f.read())
        if sys.byteorder != "little":
            idx.byteswap()
        if len(idx) % 3:
            err(f"Mesh {mesh}: Indexzahl {len(idx)} nicht durch 3 teilbar")
        if idx and (min(idx) < 0 or max(idx) >= verts):
            err(f"Mesh {mesh}: Index außerhalb [0, {verts}): min {min(idx)} max {max(idx)}")
    return errors


def main():
    if len(sys.argv) < 2:
        print(__doc__, file=sys.stderr)
        return 2
    bad = 0
    for folder in sys.argv[1:]:
        errors = check(folder)
        if errors:
            bad += 1
            print(f"FEHLER {folder}:")
            for e in errors:
                print(f"  - {e}")
        else:
            with open(os.path.join(folder, "manifest.json")) as f:
                m = json.load(f)
            print(f"OK {folder}: {len(m['buffers'])} Puffer, "
                  f"Viewport {m['camera']['viewport']}, Jahr {m['world']['year']}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
