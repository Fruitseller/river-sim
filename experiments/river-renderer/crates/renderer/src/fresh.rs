//! Frischer Speicher, den erst das erste Bild eines Stands beschreibt.
//!
//! wgpu nullt Puffer und Texturen in dem Kommando, das sie zuerst anfasst. Nach einem Tausch wäre das
//! Bild 0. `clear` nimmt es vorweg: Danach gilt der Speicher für wgpu als belegt, und es nullt nicht
//! noch einmal.

use std::ops::Range;

use crate::memory;

/// So viele Bytes nullt `clear` je ms Budget: rund 150 MB je Scheibe des Spiels (4,25 ms).
const PER_MS: u64 = 35_000_000;

#[derive(Clone, PartialEq)]
pub enum Fresh {
    /// Mit `COPY_DST`, Größe ein Vielfaches von 4.
    Buffer(wgpu::Buffer),
    /// Mit `RENDER_ATTACHMENT`, eine Stufe, eine Schicht.
    Texture(wgpu::TextureView),
}

/// Nullt `list` ab Byte `from`, so viel in rund `ms` geht. Zurück kommt, wo es weitergeht; `None`: fertig.
pub fn clear(encoder: &mut wgpu::CommandEncoder, list: &[Fresh], from: u64, ms: f32) -> Option<u64> {
    let sizes: Vec<(u64, bool)> = list
        .iter()
        .map(|f| match f {
            Fresh::Buffer(b) => (b.size(), false),
            Fresh::Texture(v) => (memory::texture_bytes(v.texture()), true),
        })
        .collect();
    let mut next = from;
    for (k, part) in slice(&sizes, from, most(ms)) {
        let bytes = part.end - part.start;
        next += bytes;
        match &list[k] {
            Fresh::Buffer(b) => encoder.clear_buffer(b, part.start, Some(bytes)),
            // Ein leerer Pass. `clear_texture` rechnet dasselbe, aber wgpu-core 31 merkt es sich nicht
            // und nullte im ersten Bild noch einmal.
            Fresh::Texture(view) => {
                let ops = wgpu::Operations {
                    // Auch A null, wie wgpu es schriebe.
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                };
                let target = wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops };
                drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("clear ahead"),
                    color_attachments: &[Some(target)],
                    ..Default::default()
                }));
            }
        }
    }
    let total: u64 = sizes.iter().map(|s| s.0).sum();
    (next < total).then_some(next)
}

/// Bytes für `ms`, nie null, sonst käme `clear` nicht voran. Vielfache von 4 verlangt `clear_buffer`.
fn most(ms: f32) -> u64 {
    (PER_MS as f32 * ms.max(0.1)) as u64 / 4 * 4
}

/// Stücke (Nummer, Bytes darin) ab Byte `from` der aneinandergelegten `sizes`, zusammen höchstens
/// `room`. Texturen (`true`) bleiben ganz; eine größere bekommt einen Aufruf für sich.
fn slice(sizes: &[(u64, bool)], from: u64, mut room: u64) -> Vec<(usize, Range<u64>)> {
    let (mut at, mut parts) = (0, Vec::new());
    for (k, &(size, whole)) in sizes.iter().enumerate() {
        let start = from.saturating_sub(at);
        at += size;
        if start >= size {
            continue;
        }
        let left = size - start;
        let bytes = if whole && parts.is_empty() { left } else { left.min(room) };
        if bytes == 0 || (whole && bytes < left) {
            break;
        }
        parts.push((k, start..start + bytes));
        room = room.saturating_sub(bytes);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_sets_the_slice() {
        for ms in [0.0, 0.05, 1.0, 2.75, 4.25, 1e3, f32::INFINITY] {
            let bytes = most(ms);
            assert!(bytes > 0 && bytes.is_multiple_of(4), "{bytes} bei {ms} ms");
            assert!(ms < 0.1 || bytes as f64 <= 1.001 * PER_MS as f64 * ms as f64, "{bytes} bei {ms} ms");
        }
        assert!(most(1.0) >= PER_MS - 4 && most(4.25) > 4 * most(1.0));
    }

    #[test]
    fn slices_stay_small_and_miss_nothing() {
        let mb = |size: u64, whole| (size * 1_000_000, whole);
        // Etwa Welt 1337: drei Atlanten, Boden und Zustand der Strömung, zwei Ansichten des Bewuchses, Blöcke.
        let world =
            [[mb(34, true); 3].to_vec(), [107, 54, 54, 38, 17, 38, 17, 4, 8].map(|size| mb(size, false)).to_vec()]
                .concat();
        // Texturen, die nicht mehr passen, und eine, die nie passt.
        let odd = vec![mb(100, false), mb(80, true), mb(400, true), mb(0, false), mb(300, false)];
        for (sizes, most, slices) in [(world, 150_000_000, 3), (odd, 400_000_000, 5)] {
            let total: u64 = sizes.iter().map(|s| s.0).sum();
            let (mut from, mut done, mut count) = (0, vec![0; sizes.len()], 0);
            while from < total {
                let parts = slice(&sizes, from, 150_000_000);
                let bytes: u64 = parts.iter().map(|(_, r)| r.end - r.start).sum();
                assert!(bytes > 0 && bytes <= most, "{bytes} ab {from}");
                for (k, part) in parts {
                    assert_eq!(part.start, done[k], "Lücke in Stück {k}");
                    done[k] = part.end;
                }
                from += bytes;
                count += 1;
            }
            assert!(done.iter().eq(sizes.iter().map(|s| &s.0)), "{done:?} von {sizes:?}");
            assert_eq!(count, slices);
        }
    }
}
