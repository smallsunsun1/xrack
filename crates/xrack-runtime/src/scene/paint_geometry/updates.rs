//! A short-lived link to a previously packed CPU mesh. Keep only one
//! predecessor. Unrecorded, dense or fragmented edits take the full path.
use super::*;
use std::{ops::Range, sync::Mutex};

pub(super) type Prepared = Arc<dyn Any + Send + Sync>;

/// A renderer can patch these ranges only on the supplied immutable base.
/// The ranges describe the CPU projection, independently of GPU residency.
#[doc(hidden)]
pub struct PaintGeometryEdits<'a, T> {
    pub previous: &'a T,
    pub vertices: &'a [Range<usize>],
    pub indices: &'a [Range<usize>],
}

#[derive(Default)]
pub(super) struct Pending {
    previous: Mutex<Option<Prepared>>,
    vertices: Vec<Range<usize>>,
    indices: Vec<Range<usize>>,
    bytes: usize,
}

impl Data {
    pub(super) fn modified(&mut self, vertices: bool, range: Range<usize>) {
        let previous = self.prepared.take();
        if previous.is_none() && self.pending.is_none() {
            return;
        }
        let total = self.vertices.len() * 40 + self.indices.len() * 4;
        let bytes = range.len() * if vertices { 40 } else { 4 };
        if total < 16 * 1024 || bytes > total / 4 {
            self.pending = None;
            return;
        }
        if let Some(previous) = previous {
            let next = self.pending.get_or_insert_with(Default::default);
            next.previous = Mutex::new(Some(previous));
            next.vertices.clear();
            next.indices.clear();
            next.bytes = 0;
        }
        let Some(pending) = &mut self.pending else {
            return;
        };
        if pending.bytes + bytes > total / 4 || pending.vertices.len() + pending.indices.len() >= 16
        {
            self.pending = None;
            return;
        }
        pending.bytes += bytes;
        let spans = if vertices {
            &mut pending.vertices
        } else {
            &mut pending.indices
        };
        if let Some(last) = spans.last_mut()
            && range.start >= last.start
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            spans.push(range);
        }
    }
}

impl PaintGeometry {
    /// Share immutable CPU preparation across mounts. Only the initializer
    /// consumes the pending base. No mutex is taken for ordinary cache hits.
    #[doc(hidden)]
    pub fn prepared_with_edits<T: Send + Sync + 'static>(
        &self,
        build: impl FnOnce(Option<PaintGeometryEdits<'_, T>>) -> T,
    ) -> Option<&T> {
        self.0
            .prepared
            .get_or_init(|| {
                let pending = self.0.pending.as_deref();
                let prior = pending.and_then(|p| p.previous.lock().ok()?.take());
                let edits = pending.zip(prior.as_deref()).and_then(|(p, old)| {
                    Some(PaintGeometryEdits {
                        previous: old.downcast_ref::<T>()?,
                        vertices: &p.vertices,
                        indices: &p.indices,
                    })
                });
                Arc::new(build(edits))
            })
            .downcast_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sparse_updates_use_exactly_one_immutable_predecessor() {
        let mut mesh =
            PaintGeometry::new(vec![PaintVertex::new(0., 0.); 1024], vec![0, 1, 2]).unwrap();
        assert_eq!(mesh.prepared(|| 42u32), Some(&42));
        let original = mesh.clone();
        mesh.update_vertices(9, &[PaintVertex::new(4., 5.)])
            .unwrap();
        mesh.update_vertices(10, &[PaintVertex::new(6., 7.)])
            .unwrap();
        mesh.update_indices(0, &[11]).unwrap();
        let result = mesh.prepared_with_edits::<u32>(|edits| {
            let edits = edits.unwrap();
            assert_eq!(*edits.previous, 42);
            assert_eq!(edits.vertices, [9..11]);
            assert_eq!(edits.indices, [0..1]);
            43
        });
        assert_eq!(result, Some(&43));
        assert_eq!(original.prepared(|| 0u32), Some(&42));
        assert_eq!(original.vertices()[9].position, [0., 0.]);
        assert_eq!(original.indices(), &[0, 1, 2]);
        mesh.update_vertices(15, &[PaintVertex::new(77., 1.)])
            .unwrap();
        assert_eq!(
            mesh.prepared_with_edits::<u32>(|edits| *edits.unwrap().previous + 1),
            Some(&44)
        );
        mesh.update_vertices(0, &vec![PaintVertex::new(2., 3.); 1024])
            .unwrap();
        assert_eq!(
            mesh.prepared_with_edits::<u32>(|edits| {
                assert!(edits.is_none());
                45
            }),
            Some(&45)
        );
    }

    #[test]
    fn invalid_edits_and_material_only_changes_do_not_discard_preparation() {
        let mut mesh =
            PaintGeometry::new(vec![PaintVertex::new(0., 0.); 1024], vec![0, 1, 2]).unwrap();
        assert_eq!(mesh.prepared(|| 1u32), Some(&1));
        assert!(mesh.update_indices(0, &[4096]).is_err());
        mesh.update_vertices(4, &[PaintVertex::new(0., 0.)])
            .unwrap();
        assert_eq!(mesh.prepared(|| 2u32), Some(&1));
        mesh.update_vertices(3, &[PaintVertex::new(3., 4.)])
            .unwrap();
        let mut fork = mesh.clone();
        fork.update_vertices(900, &[PaintVertex::new(1., 1.)])
            .unwrap();
        assert_eq!(
            fork.prepared_with_edits::<u32>(|d| {
                assert!(d.is_none());
                2
            }),
            Some(&2)
        );
        assert_eq!(
            mesh.prepared_with_edits::<u32>(|d| *d.unwrap().previous + 2),
            Some(&3)
        );
    }
}
