//! Schwebstoffstoß nach einem Durchstich: wo der Spieler Boden abgetragen hat und seither ein
//! Fluss läuft, trägt der einmal eine Schlammfahne fort. Sie zeigt, wohin das Wasser fließt.

use super::Input;
use super::station::Station;

/// Ab diesem Abfluss (Zellen Einzugsgebiet): ein Rinnsal reißt nichts mit.
const MIN_FLOW: f32 = 300.0;
/// Abtrag (Welt), ab dem die Quelle voll trägt.
const FULL: f32 = 0.5;

/// Stärke der Quelle je Zelle (0…255), leer ohne Quelle. `cut`: Abtrag der Pinselstriche seit
/// dem letzten gezeigten Stand (Welt), `opened`: Stützpunkte, an denen vorher nichts floss.
pub(super) fn source(input: &Input, cut: &[f32], opened: &[Station]) -> Vec<u8> {
    let mut out = vec![0u8; input.n * input.n];
    let mut any = false;
    for s in opened.iter().filter(|s| s.discharge >= MIN_FLOW) {
        let c = [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
        let r = s.half[0].max(s.half[1]) / input.cell + 0.5;
        let range = |c: f32| (c - r).ceil().max(0.0) as usize..=((c + r).max(0.0) as usize).min(input.n - 1);
        for j in range(c[1]) {
            for i in range(c[0]) {
                let k = j * input.n + i;
                if cut[k] > 0.0 && (i as f32 - c[0]).hypot(j as f32 - c[1]) <= r {
                    out[k] = (255.0 * (cut[k] / FULL).min(1.0)).ceil() as u8;
                    any = true;
                }
            }
        }
    }
    if any { out } else { Vec::new() }
}
