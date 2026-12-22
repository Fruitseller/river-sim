#!/usr/bin/env python3
"""Wie viele Punkte der Wälle springen von Stand zu Stand einer Folge?

    cargo build --release -p scene --example aue-debug
    python3 scripts/aue-jumps.py <folge-ordner> [jahr jahr …]

Gezählt werden Punkte im Raster 2880² von `aue-debug --dump` (Relief der Aue), deren Bank in
der Sim älter als 200 Jahre ist und zwischen beiden Ständen nur gealtert ist (auf 5 Jahre
genau), und die in einem der beiden Stände Relief tragen (über 0,004 Welt). Ein Punkt
springt, wenn sich seine Höhe um mehr als die halbe Streuung der Höhen ändert.
"""
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

N, FINE = 720, 4
ROOT = Path(__file__).resolve().parent.parent
TOOL = ROOT / "target/release/examples/aue-debug"
YEARS = [20000, 20015, 20060, 20120, 20240, 20480]


def state(folder: Path, year: int) -> Path:
    found = sorted(folder.glob(f"*-{year:06d}"))
    if len(found) != 1:
        sys.exit(f"{folder}: {len(found)} Stände für das Jahr {year}")
    return found[0]


def relief(export: Path, tmp: Path) -> np.ndarray:
    dump = tmp / "relief.f32"
    call = [TOOL, export, "--out", tmp / "bild.png", "--size", "60", "--dump", dump]
    subprocess.run(call, check=True, stdout=subprocess.DEVNULL)
    return np.fromfile(dump, np.float32).reshape(N * FINE, N * FINE)


def main() -> None:
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    folder, years = Path(sys.argv[1]), [int(y) for y in sys.argv[2:]] or YEARS
    before = None
    with tempfile.TemporaryDirectory() as tmp:
        for year in years:
            export = state(folder, year)
            age = np.fromfile(export / "buffers/sim_barAge.bin", np.float32).reshape(N, N)
            now = (year, age, relief(export, Path(tmp)))
            if before:
                passed = year - before[0]
                kept = (before[1] > 200) & (np.abs(age - before[1] - passed) < 5)
                kept = np.repeat(np.repeat(kept, FINE, 0), FINE, 1)
                a, b = before[2], now[2]
                seen = kept & ((np.abs(a) > 0.004) | (np.abs(b) > 0.004))
                jumps = np.abs(a[seen] - b[seen]) > 0.5 * a[seen].std()
                print(f"{before[0]} -> {year} ({passed} J.): {100 * jumps.mean():.1f} % von {seen.sum()} Punkten")
            before = now


if __name__ == "__main__":
    main()
