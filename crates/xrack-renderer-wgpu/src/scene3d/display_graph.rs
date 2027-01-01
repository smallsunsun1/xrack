//! Declare the display consumers of a view before recording screen lighting.
//! A slot is borrowed only from the same encoder's completed lighting prefix.
//! Retained images and the output supplied by the host stay externally owned.
use super::{HDR_FORMAT, bloom::MAX_LEVELS, postprocess::DisplayLeases, screen_lighting::Released};
use crate::rdg::{Access, FrameGraph, Kind, Pipe, Plan, Resource};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Display {
    pub mask: u8,
    pub pair: Option<super::bloom::HighlightPair>,
    pub retained: bool,
    pub fxaa: Option<wgpu::TextureFormat>,
    pub target: wgpu::TextureFormat,
}

pub(super) struct Targets {
    display: Display,
    size: [u32; 2],
    levels: Vec<Resource>,
    #[cfg(not(target_family = "wasm"))]
    display_index: usize,
    fxaa: Option<Resource>,
}

/// Slots refer to the combined plan. The normal per-effect caches own the
/// remaining levels. No handles or previous-frame contents live in this key.
pub(super) struct Placement {
    pub display: Display,
    size: [u32; 2],
    levels: [Option<usize>; MAX_LEVELS],
    #[cfg(not(target_family = "wasm"))]
    pub slots: [Option<usize>; MAX_LEVELS],
    reuse_radiance: bool,
    pub saved: u64,
}

impl Display {
    pub fn append(
        self,
        g: &mut FrameGraph,
        hdr: Resource,
        radiance: Resource,
        size: [u32; 2],
    ) -> Result<Targets, String> {
        let mut levels = Vec::new();
        let mut extent = size;
        let image = |size, format| Kind::Image {
            size,
            format,
            mips: 1,
            layers: 1,
        };
        let depth = (u8::BITS - self.mask.leading_zeros()) as usize;
        if depth > MAX_LEVELS || size.contains(&0) {
            return Err("invalid display pyramid".into());
        }
        let mut prior = hdr;
        for i in 0..depth {
            if i > 0 && extent == [1, 1] {
                break;
            }
            extent = extent.map(|n| n.div_ceil(2));
            let next = g.resource(format!("Bloom level {i}"), image(extent, HDR_FORMAT), false);
            g.builtin(
                if i == 0 {
                    crate::rdg::PassKind::BloomExtract
                } else {
                    crate::rdg::PassKind::BloomReduce
                },
                Pipe::Graphics,
                [prior.all(Access::Sample), next.all(Access::Color)],
                false,
            );
            levels.push(next);
            prior = next;
        }
        for i in (1..levels.len()).rev() {
            let load = self.mask & (1 << (i - 1)) != 0;
            g.builtin(
                crate::rdg::PassKind::BloomExpand,
                Pipe::Graphics,
                [
                    levels[i].all(Access::Sample),
                    levels[i - 1].all(if load {
                        Access::ColorLoad
                    } else {
                        Access::Color
                    }),
                ],
                false,
            );
        }
        let target = g.resource(
            "display output",
            Kind::Attachment {
                size,
                format: self.target,
                samples: 1,
            },
            true,
        );
        // OpaqueSurfaces owns a single-sample HDR input even for an MSAA
        // view. The lighting pass is its last reader. Writing a new version
        // here keeps the actual read-to-write barrier in this graph.
        let fxaa = self.fxaa.map(|format| {
            if format == HDR_FORMAT {
                radiance
            } else {
                g.resource("FXAA input", image(size, format), false)
            }
        });
        let mut uses = vec![hdr.all(Access::Sample)];
        if let Some(&head) = levels.first() {
            if self.retained {
                g.dedicate(head)?;
                g.export(head)?;
            }
            uses.push(head.all(Access::Sample));
        }
        uses.push(fxaa.unwrap_or(target).all(Access::Color));
        let _display_index = g.builtin(
            crate::rdg::PassKind::DisplayTransform,
            Pipe::Graphics,
            uses,
            false,
        );
        if let Some(input) = fxaa {
            g.pass(
                "FXAA",
                Pipe::Graphics,
                [input.all(Access::Sample), target.all(Access::Color)],
                false,
            );
        }
        Ok(Targets {
            #[cfg(not(target_family = "wasm"))]
            display_index: _display_index,
            display: self,
            size,
            levels,
            fxaa,
        })
    }
}

impl Targets {
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn bloom_output(&self) -> Option<(usize, Resource)> {
        Some((self.display_index, *self.levels.first()?))
    }
    pub fn place(self, plan: &Plan, lighting_slots: usize) -> Result<Placement, String> {
        let mut saved = 0u64;
        let mut previous = |id| -> Result<Option<usize>, String> {
            let life = plan.lifetime(id).ok_or("unused display input")?;
            let slot = life.slot.ok_or("display input without allocation")?;
            if slot >= lighting_slots {
                return Ok(None);
            }
            saved = saved
                .checked_add(life.bytes)
                .ok_or("display allocation overflow")?;
            Ok(Some(slot))
        };
        let mut levels = [None; MAX_LEVELS];
        #[cfg(not(target_family = "wasm"))]
        let mut slots = [None; MAX_LEVELS];
        for (i, id) in self.levels.into_iter().enumerate() {
            levels[i] = previous(id)?;
            #[cfg(not(target_family = "wasm"))]
            {
                slots[i] = plan.lifetime(id).and_then(|r| r.slot);
            }
        }
        let reuse_radiance = if let Some(input) = self.fxaa.and_then(|id| plan.lifetime(id))
            && input.imported
        {
            saved = saved
                .checked_add(input.bytes)
                .ok_or("display allocation overflow")?;
            true
        } else {
            false
        };
        Ok(Placement {
            display: self.display,
            size: self.size,
            levels,
            #[cfg(not(target_family = "wasm"))]
            slots,
            reuse_radiance,
            saved,
        })
    }
}

impl Placement {
    pub fn storage(&self, slot: usize) -> bool {
        self.levels.iter().take(4).any(|&s| s == Some(slot))
    }
}

impl Released<'_> {
    pub fn levels(
        &self,
        size: [u32; 2],
        mask: u8,
        retained: bool,
        leases: &DisplayLeases,
        storage: u8,
    ) -> Option<[Option<&wgpu::TextureView>; MAX_LEVELS]> {
        let layout = self.display?;
        if layout.size != size || layout.display.mask != mask || layout.display.retained != retained
        {
            return None;
        }
        let mut shared = [None; MAX_LEVELS];
        let mut saved = 0u64;
        for (i, &slot) in layout.levels.iter().enumerate() {
            // A private native pyramid level never enters the reusable
            // display cache. The exposed, retained head stays ordinary.
            #[cfg(not(target_family = "wasm"))]
            let placed = layout.slots[i].and_then(|s| self.placed.and_then(|set| set.get(s)));
            #[cfg(target_family = "wasm")]
            let placed: Option<&wgpu::TextureView> = None;
            let view = if let Some(id) = slot {
                self.texture(id)?
            } else if let Some(v) = placed {
                v
            } else {
                continue;
            };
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
            // Physical heap savings are reported once by the allocator.
            if slot.is_some() {
                saved += u64::from(view.texture().width()) * u64::from(view.texture().height()) * 8;
            }
            shared[i] = Some(view);
        }
        crate::rdg::event(|| {
            serde_json::json!({"type":"handoff","name":"Bloom","retained":retained,
            "bytes":saved,"levels":shared.iter().enumerate().filter_map(|(i,v)|v.map(|_|i)).collect::<Vec<_>>() })
        });
        Some(shared)
    }

    pub fn fxaa(
        &self,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        target: &wgpu::TextureView,
        leases: &DisplayLeases,
    ) -> Option<wgpu::TextureView> {
        let placement = self.display?;
        let view = self.radiance?;
        let image = view.texture();
        if !placement.reuse_radiance
            || placement.size != size
            || placement.display.fxaa != Some(format)
            || [image.width(), image.height()] != size
            || image.format() != format
            || image.sample_count() != 1
            || image == self.view.texture()
            || image == target.texture()
            || !image.usage().contains(
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
            || leases.contains(view)
        {
            return None;
        }
        crate::rdg::event(|| {
            serde_json::json!({"type":"handoff","name":"FXAA","source":"opaque radiance",
            "bytes":u64::from(size[0])*u64::from(size[1])*8})
        });
        Some(view.clone())
    }
}
