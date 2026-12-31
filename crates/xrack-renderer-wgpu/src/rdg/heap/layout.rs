//! Native heap candidates. Memory ranges may overlap only across disjoint lifetimes.
//! Place only images with a primary activation and retirement point.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Image {
    pub slot: usize,
    pub first: usize,
    pub last: usize,
    pub last_access: Access,
    pub size: wgpu::Extent3d,
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    pub mips: u32,
    pub usage: wgpu::TextureUsages,
    pub payload: u64,
}

impl Image {
    pub fn descriptor(self) -> wgpu::TextureDescriptor<'static> {
        wgpu::TextureDescriptor {
            label: Some("XRack placed transient"),
            size: self.size,
            mip_level_count: self.mips,
            sample_count: self.samples,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: self.usage,
            view_formats: &[],
        }
    }

    pub fn gather(graph: &FrameGraph, plan: &Plan, device: &wgpu::Device) -> Vec<Self> {
        let limits = device.limits();
        let features = device.features();
        let mut candidates = vec![None; plan.slots.len()];
        for (slot, &kind) in plan.slots.iter().enumerate() {
            let ([width, height], format, samples, mips, layers) = match kind {
                Kind::Image {
                    size,
                    format,
                    mips,
                    layers,
                } => (size, format, 1, mips, layers),
                Kind::Attachment {
                    size,
                    format,
                    samples,
                } => (size, format, samples, 1, 1),
                _ => continue,
            };
            if !formats::supported(format)
                || !matches!(samples, 1 | 2 | 4 | 8 | 16)
                || !format
                    .guaranteed_format_features(features)
                    .flags
                    .sample_count_supported(samples)
                || width.max(height) > limits.max_texture_dimension_2d
                || layers > limits.max_texture_array_layers
            {
                continue;
            }
            candidates[slot] = Some(Self {
                slot,
                first: usize::MAX,
                last: 0,
                last_access: Access::Color,
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: layers,
                },
                format,
                samples,
                mips,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                payload: kind.bytes(),
            });
        }
        let raster = plan
            .passes
            .iter()
            .any(|p| !p.resolves.is_empty())
            .then(|| batch::raster_starts(plan));
        // Visit each binding once. Any ineligible logical image excludes
        // its entire physical slot, including other logical occupants.
        for (i, p) in plan.passes.iter().enumerate() {
            for u in &p.uses {
                let Some(slot) = plan.lifetime(u.resource).and_then(|l| l.slot) else {
                    continue;
                };
                let Some(image) = &mut candidates[slot] else {
                    continue;
                };
                let desc = &graph.resources[u.resource.0];
                let task = &graph.tasks[p.index];
                let first = image.first == usize::MAX;
                // A compute snapshot reads an already active primary image.
                // Its lifetime must extend through a later primary use. Native
                // outputs have their own join-time ownership, never this cut.
                let queue_read = p.on_compute
                    && !first
                    && matches!(u.access, Access::Sample | Access::StorageRead)
                    && plan.lifetime(u.resource).is_some_and(|l| {
                        l.last > i && plan.passes.get(l.last).is_some_and(|p| !p.on_compute)
                    });
                let copy = u.access == Access::CopyDst
                    && !image.format.is_depth_stencil_format()
                    && matches!(
                        task.program,
                        Some(Program::Transfer(_) | Program::WriteImage(_))
                    );
                if (p.on_compute && !queue_read)
                    || desc.exported
                    || desc.dedicated
                    || !matches!(
                        u.access,
                        Access::Color
                            | Access::DepthWrite
                            | Access::DepthLoad
                            | Access::DepthRead
                            | Access::ColorLoad
                            | Access::Sample
                            | Access::CopySrc
                            | Access::CopyDst
                            | Access::StorageRead
                            | Access::StorageWrite
                            | Access::StorageReadWrite
                    )
                    || first
                        && !copy
                        && !matches!(
                            u.access,
                            Access::Color | Access::DepthWrite | Access::StorageWrite
                        )
                {
                    candidates[slot] = None;
                    continue;
                }
                if task.kernel().is_some() {
                    // A later retained schedule can snapshot this image.
                    image.usage |= wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
                }
                let start = if first && p.resolves.iter().any(|&(_, dst)| dst == u.resource) {
                    raster.as_ref().map_or(i, |v| v[i])
                } else {
                    i
                };
                image.first = image.first.min(start);
                image.last = i;
                image.last_access = u.access;
                image.usage |= execute::texture_use(u.access).0;
            }
        }
        let mut images: Vec<_> = candidates
            .into_iter()
            .flatten()
            .filter(|image| {
                image.first != usize::MAX
                    && image
                        .format
                        .guaranteed_format_features(features)
                        .allowed_usages
                        .contains(image.usage)
            })
            .collect();
        images.sort_by_key(|i| (i.first, i.slot));
        images
    }
}

#[derive(Clone, Copy)]
pub(super) struct Requirement {
    pub offset: u64,
    pub image: Image,
    pub bytes: u64,
    pub alignment: u64,
    pub mask: u32,
}

pub(super) struct Block {
    pub images: Vec<Requirement>,
    pub bytes: u64,
    pub alignment: u64,
    pub mask: u32,
}

pub(super) struct Placement {
    pub blocks: Vec<Block>,
    pub report: HeapReport,
}
impl Placement {
    /// Once byte ownership is fixed, a release may move to the end of
    /// its draw group. No acquisition may move: the first access to the
    /// replacement image always remains on the far side of the barrier.
    pub fn schedule(
        items: Vec<Requirement>,
        plan: &Plan,
        budget: Option<u64>,
    ) -> Result<Self, String> {
        let mut placement = Self::new(items, plan.allocated_bytes, budget)?;
        // A new owner starts with no readable contents. Include every
        // subresource not already defined by an initial clear or full copy.
        // A resolve or shader store alone cannot initialize a DX12 RT alias.
        for slot in &mut placement.report.slots {
            let first = &plan.passes[slot.first];
            let count = u64::from(slot.mips) * u64::from(slot.layers);
            let mut covered = first
                .uses
                .iter()
                .filter(|u| {
                    plan.lifetime(u.resource)
                        .is_some_and(|l| l.slot == Some(slot.slot))
                        && matches!(
                            u.access,
                            Access::Color | Access::DepthWrite | Access::CopyDst
                        )
                        && !first.resolves.iter().any(|&(_, dst)| dst == u.resource)
                })
                .map(|u| u.range.start..u.range.end.min(count))
                .collect::<Vec<_>>();
            covered.sort_unstable_by_key(|r| r.start);
            let mut cursor = 0;
            for r in covered {
                if cursor < r.start {
                    slot.initialize.push(cursor..r.start);
                }
                cursor = cursor.max(r.end);
            }
            if cursor < count {
                slot.initialize.push(cursor..count);
            }
        }
        let edges = &mut placement.report.switches;
        if edges.iter().any(HeapSwitch::split) {
            let boundaries = edges.iter().map(|e| e.acquire).collect();
            let joined = batch::joined_draws(plan, &boundaries, &BTreeSet::new());
            for edge in edges {
                while edge.release + 1 < edge.acquire
                    && joined.contains(&plan.passes[edge.release].index)
                {
                    edge.release += 1;
                }
            }
        }
        Ok(placement)
    }

    pub fn new(
        items: impl IntoIterator<Item = Requirement>,
        total: u64,
        budget: Option<u64>,
    ) -> Result<Self, String> {
        let mut candidates = items
            .into_iter()
            .filter(|r| {
                r.bytes != 0 && r.bytes != u64::MAX && r.alignment.is_power_of_two() && r.mask != 0
            })
            .map(|mut r| {
                r.offset = 0;
                r
            })
            .collect::<Vec<_>>();
        candidates.sort_by_key(|r| (r.image.first, r.image.slot));
        let spatial = offsets::pack(&candidates);
        let mut blocks: Vec<Block> = Vec::new();
        for r in candidates {
            let available = blocks
                .iter_mut()
                .filter(|b| {
                    b.mask & r.mask != 0
                        && b.images
                            .last()
                            .is_some_and(|v| v.image.last < r.image.first)
                })
                .min_by_key(|b| (r.bytes.saturating_sub(b.bytes), b.bytes));
            if let Some(block) = available {
                block.bytes = block.bytes.max(r.bytes);
                block.mask &= r.mask;
                block.alignment = block.alignment.max(r.alignment);
                block.images.push(r);
            } else {
                blocks.push(Block {
                    images: vec![r],
                    bytes: r.bytes,
                    alignment: r.alignment,
                    mask: r.mask,
                });
            }
        }
        let chain = Self::layout(blocks, total)?;
        let spatial = Self::layout(spatial, total)?;
        let rank = |p: &Self| {
            (
                p.report.total_bytes,
                std::cmp::Reverse(p.report.unaliased_bytes.saturating_sub(p.report.heap_bytes)),
                p.report.switches.len(),
                p.blocks.len(),
            )
        };
        let winner = if rank(&spatial) < rank(&chain) {
            spatial
        } else {
            chain
        };
        if budget.is_some_and(|n| winner.report.total_bytes > n) {
            return Err(format!(
                "heap plan needs {} bytes",
                winner.report.total_bytes
            ));
        }
        Ok(winner)
    }

    fn layout(mut blocks: Vec<Block>, total: u64) -> Result<Self, String> {
        blocks.retain(|b| b.images.len() > 1);
        let mut report = HeapReport {
            total_bytes: total,
            ..Default::default()
        };
        for (i, block) in blocks.iter_mut().enumerate() {
            block.images.sort_by_key(|r| (r.image.first, r.image.slot));
            block.bytes = block
                .bytes
                .checked_next_multiple_of(block.alignment)
                .ok_or("heap size overflow")?;
            report.heap_bytes = report
                .heap_bytes
                .checked_add(block.bytes)
                .ok_or("heap sum overflow")?;
            for r in &block.images {
                report.unaliased_bytes = report
                    .unaliased_bytes
                    .checked_add(r.bytes)
                    .ok_or("native size overflow")?;
                report.total_bytes = report
                    .total_bytes
                    .checked_sub(r.image.payload)
                    .ok_or("bad image accounting")?;
                report.slots.push(PlacedSlot {
                    heap: i,
                    offset: r.offset,
                    alignment: r.alignment,
                    slot: r.image.slot,
                    first: r.image.first,
                    last: r.image.last,
                    bytes: r.bytes,
                    format: r.image.format,
                    samples: r.image.samples,
                    mips: r.image.mips,
                    layers: r.image.size.depth_or_array_layers,
                    initialize: Vec::new(),
                });
            }
            offsets::owners(block, &mut report.switches)?;
        }
        report.total_bytes = report
            .total_bytes
            .checked_add(report.heap_bytes)
            .ok_or("native total overflow")?;
        Ok(Self { blocks, report })
    }
}

#[cfg(test)]
#[test]
fn rdg_placed_heap_separates_overlaps_and_checks_device_memory_types() {
    let item = |n, first, last, mask| {
        let image = Image {
            slot: n,
            first,
            last,
            last_access: Access::Color,
            size: wgpu::Extent3d::default(),
            format: wgpu::TextureFormat::Rgba8Unorm,
            samples: 1,
            mips: 1,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            payload: 100,
        };
        Requirement {
            image,
            bytes: 120,
            offset: 0,
            alignment: 64,
            mask,
        }
    };
    let items = [
        item(0, 0, 2, 0b011),
        item(1, 2, 4, 0b001),
        item(2, 3, 7, 0b010),
        item(3, 8, 9, 0b100),
    ];
    let plan = Placement::new(items, 400, Some(328)).unwrap();
    assert_eq!(plan.blocks.len(), 1);
    assert_eq!(plan.blocks[0].mask, 2);
    assert_eq!(plan.report.heap_bytes, 128);
    assert_eq!(plan.report.total_bytes, 328);
    assert!(Placement::new(items, 400, Some(327)).is_err());
}
