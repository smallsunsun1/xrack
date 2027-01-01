//! Compare with the mesh resident on this encoder. Consecutive UI snapshots
//! can be skipped, so a producer's latest edit alone cannot prove equality.
use std::ops::Range;

const BLOCK: usize = 1024;
const MAX_WRITES: usize = 8;

/// Find aligned runs. Bound the number of staging copies and combine small
/// gaps. In the dense case this degenerates to one prefix/suffix comparison.
pub(super) fn changed_words(old: &[u8], new: &[u8], mut write: impl FnMut(Range<usize>)) {
    debug_assert_eq!(old.len(), new.len());
    debug_assert_eq!(old.len() % 4, 0);
    if old == new {
        return;
    }
    let mut emit = |span: Range<usize>| {
        let pairs = old[span.clone()]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(new[span.clone()].as_chunks::<4>().0);
        let first = pairs.clone().take_while(|(a, b)| a == b).count() * 4;
        let last = pairs.rev().take_while(|(a, b)| a == b).count() * 4;
        write(span.start + first..span.end - last);
    };
    if new.len() <= 4 * BLOCK {
        emit(0..new.len());
        return;
    }
    let mut pending: Option<Range<usize>> = None;
    let mut writes = 0;
    for (i, (a, b)) in old.chunks(BLOCK).zip(new.chunks(BLOCK)).enumerate() {
        if a == b {
            continue;
        }
        let start = i * BLOCK;
        let end = start + b.len();
        if let Some(run) = &mut pending {
            if run.end + BLOCK >= start || writes == MAX_WRITES - 1 {
                run.end = end;
                continue;
            }
            emit(run.clone());
            writes += 1;
        }
        pending = Some(start..end);
    }
    if let Some(last) = pending {
        emit(last)
    }
}

impl super::FrozenMesh {
    pub(in crate::renderer::wgpu) fn patch_indexed(
        &self,
        mut bounds: crate::geometry::Bounds,
        vertex_count: usize,
        vertex_edits: &[Range<usize>],
        indices: &[u32],
        index_edits: &[Range<usize>],
        mut vertex: impl FnMut(usize) -> ([f32; 2], [f32; 2], crate::Color),
    ) -> Option<(Self, crate::geometry::Bounds)> {
        use super::{Local, MeshDelta, Vertex};
        use crate::geometry::Bounds;
        use std::sync::Arc;
        let source = &self.0;
        if vertex_count != source.vertices.len()
            || vertex_count != source.colors.len()
            || indices.len() != source.indices.len()
        {
            return None;
        }
        // Published CPU snapshots stay immutable. Do not copy a delta for
        // an older base: the new ranges refer only to this source.
        let mut mesh = super::Mesh {
            vertices: source.vertices.clone(),
            indices: source.indices.clone(),
            colors: source.colors.clone(),
            glyphs: Vec::new(),
            slots: Vec::new(),
            base: source.base,
            delta: None,
        };
        let mut rescan = false;
        let mut dirty = crate::renderer::DirtyRanges::default();
        let vertex_bytes = vertex_count * size_of::<Local>();
        let color_offset = vertex_bytes + std::mem::size_of_val(indices);
        for range in vertex_edits {
            mesh.vertices.get(range.clone())?;
            for i in range.clone() {
                let ([x, y], [u, v], color) = vertex(i);
                if ![x, y, u, v].into_iter().all(f32::is_finite) {
                    return None;
                }
                // The old extent is exact unless an extreme moved inward.
                // Color, UV and index edits cannot shrink it.
                let old = &mesh.vertices[i].vertex;
                rescan |= (old.x == bounds.minx && x > old.x)
                    || (old.x == bounds.maxx && x < old.x)
                    || (old.y == bounds.miny && y > old.y)
                    || (old.y == bounds.maxy && y < old.y);
                bounds.minx = bounds.minx.min(x);
                bounds.maxx = bounds.maxx.max(x);
                bounds.miny = bounds.miny.min(y);
                bounds.maxy = bounds.maxy.max(y);
                mesh.vertices[i].vertex = Vertex::new(x, y, u, v);
                mesh.colors[i] = color.premultiplied().to_array();
            }
            dirty.mark(range.start * size_of::<Local>()..range.end * size_of::<Local>());
            dirty.mark(color_offset + range.start * 16..color_offset + range.end * 16);
        }
        for range in index_edits {
            let values = indices.get(range.clone())?;
            if values.iter().any(|&index| index as usize >= vertex_count) {
                return None;
            }
            mesh.indices.get_mut(range.clone())?.copy_from_slice(values);
            dirty.mark(vertex_bytes + range.start * 4..vertex_bytes + range.end * 4);
        }
        mesh.delta = Some(Box::new(MeshDelta {
            base: Arc::downgrade(source),
            dirty,
        }));
        if rescan {
            bounds = Bounds::from_points(mesh.vertices.iter().map(|p| (p.vertex.x, p.vertex.y)));
        }
        Some((Self(Arc::new(mesh), None), bounds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distant_edits_do_not_upload_the_unchanged_middle() {
        let old = vec![0; 96 * BLOCK];
        let mut next = old.clone();
        let mut writes = Vec::new();
        changed_words(&old, &next, |r| writes.push(r));
        assert!(writes.is_empty());
        next[6] = 1;
        next[28] = 1;
        next[96 * BLOCK - 1] = 1;
        changed_words(&old, &next, |r| writes.push(r));
        assert_eq!(writes, [4..32, 96 * BLOCK - 4..96 * BLOCK]);
    }

    #[test]
    fn patches_are_bounded_and_reconstruct_every_revision_including_skipped_frames() {
        let mut seed = 11u64;
        for size in [4, 128, 4096, 4100, 19 * BLOCK + 12, 128 * BLOCK] {
            let mut resident = vec![1u8; size];
            let mut latest = resident.clone();
            for step in 1..=48 {
                for _ in 0..step {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    latest[(seed >> 32) as usize % size] = step as u8;
                }
                if step % 3 != 0 {
                    continue;
                }
                let mut ranges = Vec::new();
                changed_words(&resident, &latest, |r| ranges.push(r));
                assert!(ranges.len() <= MAX_WRITES);
                let mut end = 0;
                for r in ranges {
                    assert!(r.start >= end && r.start % 4 == 0 && r.end % 4 == 0 && !r.is_empty());
                    end = r.end;
                    resident[r.clone()].copy_from_slice(&latest[r]);
                }
                assert_eq!(latest, resident);
            }
        }
    }
}
