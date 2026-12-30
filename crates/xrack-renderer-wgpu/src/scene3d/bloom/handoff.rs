//! Link the logical single-output pyramid to the current view's lighting
//! graph. Tile specialization can combine reductions without changing which
//! texture is live across the region boundary.
use super::*;
use crate::rdg::{Access, FrameGraph, Handoff, Kind, Pipe, Resource};
use crate::scene3d::screen_lighting::Released;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Shape {
    source: Resource,
    size: [u32; 2],
    mask: u8,
    retained: bool,
}

struct Entry {
    shape: Shape,
    link: Handoff,
    levels: Vec<usize>,
}

impl Entry {
    fn build(shape: Shape, lighting: &Released<'_>) -> Result<Self, String> {
        let mut g = FrameGraph::default();
        let hdr = g.resource(
            "lit color",
            Kind::Attachment {
                size: shape.size,
                format: HDR_FORMAT,
                samples: 1,
            },
            true,
        );
        let mut prior = hdr;
        let mut size = shape.size;
        let mut pyramid = Vec::new();
        for i in 0..u8::BITS - shape.mask.leading_zeros() {
            if i > 0 && size == [1, 1] {
                break;
            }
            size = size.map(|n| n.div_ceil(2));
            let next = g.resource(
                format!("Bloom level {i}"),
                Kind::Image {
                    size,
                    format: HDR_FORMAT,
                    mips: 1,
                    layers: 1,
                },
                false,
            );
            g.pass(
                if i == 0 { "extract" } else { "reduce" },
                Pipe::Graphics,
                [prior.all(Access::Sample), next.all(Access::Color)],
                false,
            );
            pyramid.push(next);
            prior = next;
        }
        for i in (1..pyramid.len()).rev() {
            let access = if shape.mask & (1 << (i - 1)) == 0 {
                Access::Color
            } else {
                Access::ColorLoad
            };
            g.pass(
                "expand",
                Pipe::Graphics,
                [pyramid[i].all(Access::Sample), pyramid[i - 1].all(access)],
                false,
            );
        }
        g.export(*pyramid.first().ok_or("empty Bloom pyramid")?)?;
        let plan = g.compile(false)?;
        let levels = pyramid
            .iter()
            .map(|&id| {
                plan.lifetime(id)
                    .and_then(|life| life.slot)
                    .ok_or("unallocated Bloom level")
            })
            .collect::<Result<Vec<_>, _>>()?;
        let link = Handoff::build(
            (lighting.graph, lighting.plan),
            (&g, &plan),
            &[(hdr, lighting.output)],
            shape.retained,
        )?;
        Ok(Self {
            shape,
            link,
            levels,
        })
    }
}

#[derive(Default)]
pub(super) struct Links(VecDeque<Entry>);

impl Links {
    pub(super) fn levels<'a>(
        &mut self,
        lighting: &'a Released<'_>,
        size: [u32; 2],
        mask: u8,
        retained: bool,
        leases: &DisplayLeases,
        storage: u8,
    ) -> Option<[Option<&'a wgpu::TextureView>; MAX_LEVELS]> {
        if !crate::rdg::adaptive() || lighting.view.texture().format() != HDR_FORMAT {
            return None;
        }
        #[cfg(test)]
        if TEST_DISJOINT.get() {
            return None;
        }
        let shape = Shape {
            source: lighting.output,
            size,
            mask,
            retained,
        };
        let index = if let Some(i) = self.0.iter().position(|e| e.shape == shape) {
            i
        } else {
            let entry = Entry::build(shape, lighting)
                .map_err(|e| tracing::debug!(%e,"keeping separate Bloom allocations"))
                .ok()?;
            self.0.truncate(7);
            self.0.push_front(entry);
            0
        };
        let entry = &self.0[index];
        let mut shared = [None; MAX_LEVELS];
        let mut saved = 0u64;
        for (i, &slot) in entry.levels.iter().enumerate() {
            let Some(previous) = entry.link.previous_slot(slot) else {
                continue;
            };
            let view = lighting.texture(previous)?;
            if (i == 0 && retained)
                || leases.contains(view)
                || (storage & (1 << i) != 0
                    && !view
                        .texture()
                        .usage()
                        .contains(wgpu::TextureUsages::STORAGE_BINDING))
            {
                return None;
            }
            saved += u64::from(view.texture().width()) * u64::from(view.texture().height()) * 8;
            shared[i] = Some(view);
        }
        crate::rdg::observe("lighting and Bloom", &entry.link.plan);
        crate::rdg::event(|| {
            serde_json::json!({"type":"handoff","name":"Bloom","retained":retained,
            "bytes":saved,"levels":shared.iter().enumerate().filter_map(|(i,v)|v.map(|_|i)).collect::<Vec<_>>() })
        });
        Some(shared)
    }
}
