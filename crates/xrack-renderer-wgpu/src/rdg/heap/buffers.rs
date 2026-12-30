//! Physical suballocation of private buffers. The GPU sees exact binding
//! sizes, so a smaller successor never observes its predecessor's tail.
//! A slot used by opaque code or exported outside the graph is ineligible.
use super::*;
use wgpu::BufferUsages as B;

#[derive(Debug, Clone)]
pub struct PlacedBuffer {
    pub slot: usize,
    pub backing: usize,
    pub offset: u64,
    pub bytes: u64,
    pub alignment: u64,
    pub first: usize,
    pub last: usize,
}
struct Span {
    address: PlacedBuffer,
    scopes: BTreeSet<usize>,
}
struct Block {
    bytes: u64,
    spans: Vec<PlacedBuffer>,
    scopes: BTreeSet<usize>,
}
impl Block {
    fn offset(&self, r: &Span) -> Option<u64> {
        let a = &r.address;
        if a.bytes > self.bytes || !self.scopes.is_disjoint(&r.scopes) {
            return None;
        }
        let occupied = self
            .spans
            .iter()
            .filter(|p| p.first <= a.last && a.first <= p.last)
            .map(|p| (p.offset, p.bytes));
        offsets::gap(occupied, self.bytes, a.bytes, a.alignment)
    }
}

#[derive(Default)]
pub(super) struct Buffers {
    pub slots: Vec<PlacedBuffer>,
    pub before: u64,
    pub after: u64,
}
impl Buffers {
    pub fn solve(graph: &FrameGraph, plan: &Plan, limits: &wgpu::Limits) -> Result<Self, String> {
        let mut eligible = plan
            .slots
            .iter()
            .enumerate()
            .map(|(slot, kind)| {
                if let Kind::Buffer { bytes } = *kind
                    && bytes > 0
                    && bytes.is_multiple_of(4)
                    && bytes <= limits.max_buffer_size
                {
                    Some(Span {
                        address: PlacedBuffer {
                            slot,
                            backing: 0,
                            offset: 0,
                            bytes,
                            alignment: 16,
                            first: usize::MAX,
                            last: 0,
                        },
                        scopes: BTreeSet::new(),
                    })
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        // A render pass has one usage scope. Two views in the same scope
        // cannot unexpectedly become aliases, even at disjoint offsets.
        let mut scope = 0;
        let mut drawing = false;
        for (pos, p) in plan.passes.iter().enumerate() {
            let raster = p.pipe == Pipe::Graphics;
            if !raster || !drawing {
                scope = pos;
            }
            drawing = raster;
            for u in &p.uses {
                let Some(life) = plan.lifetime(u.resource) else {
                    continue;
                };
                let Some(slot) = life.slot else { continue };
                let Some(span) = eligible[slot].as_mut() else {
                    continue;
                };
                let desc = &graph.resources[u.resource.0];
                let full = u.range.start == 0 && u.range.end.min(life.bytes) == life.bytes;
                let first = life.first == pos;
                let initializes = matches!(u.access, Access::CopyDst)
                    || u.access == Access::StorageWrite
                        && matches!(&graph.tasks[p.index].program, Some(Program::Compute { .. }));
                if desc.dedicated
                    || desc.exported
                    || desc.imported
                    || desc.sized_binding
                    || desc.kind.bytes() != span.address.bytes
                    || graph.tasks[p.index].program.is_none()
                    || first && (!full || !initializes)
                {
                    eligible[slot] = None;
                    continue;
                }
                let align = match u.access {
                    Access::StorageRead | Access::StorageWrite | Access::StorageReadWrite => {
                        limits.min_storage_buffer_offset_alignment
                    }
                    Access::Uniform => limits.min_uniform_buffer_offset_alignment,
                    _ => 4,
                };
                span.address.alignment = span.address.alignment.max(u64::from(align));
                span.address.first = span.address.first.min(pos);
                span.address.last = pos;
                span.scopes.insert(scope);
            }
        }
        let mut spans = eligible
            .into_iter()
            .flatten()
            .filter(|r| r.address.first != usize::MAX)
            .collect::<Vec<_>>();
        spans.sort_by_key(|r| {
            (
                std::cmp::Reverse(r.address.bytes),
                std::cmp::Reverse(r.address.alignment),
                r.address.first,
                r.address.slot,
            )
        });
        let mut blocks: Vec<Block> = Vec::new();
        for span in spans {
            let candidate = blocks
                .iter()
                .enumerate()
                .filter_map(|(i, b)| b.offset(&span).map(|at| (b.bytes, at, i)))
                .min();
            let mut address = span.address;
            if let Some((_, offset, i)) = candidate {
                address.offset = offset;
                blocks[i].scopes.extend(span.scopes);
                blocks[i].spans.push(address);
            } else {
                blocks.push(Block {
                    bytes: address.bytes,
                    spans: vec![address],
                    scopes: span.scopes,
                });
            }
        }
        let mut packed = Self::default();
        for (backing, block) in blocks.into_iter().filter(|b| b.spans.len() > 1).enumerate() {
            packed.after = packed
                .after
                .checked_add(block.bytes)
                .ok_or("buffer heap overflow")?;
            for mut span in block.spans {
                packed.before = packed
                    .before
                    .checked_add(span.bytes)
                    .ok_or("buffer payload overflow")?;
                span.backing = backing;
                packed.slots.push(span);
            }
        }
        Ok(packed)
    }
}

pub(in crate::rdg) fn allocate(
    d: &wgpu::Device,
    slots: &[PlacedBuffer],
    usage: &[(B, wgpu::TextureUsages)],
) -> Result<BTreeMap<usize, (wgpu::Buffer, u64)>, String> {
    let mut allocation = BTreeMap::<usize, (B, u64)>::new();
    for s in slots {
        let u = usage.get(s.slot).ok_or("missing placed buffer usage")?.0;
        let e = allocation.entry(s.backing).or_insert((B::empty(), 0));
        e.0 |= u;
        e.1 = e.1.max(
            s.offset
                .checked_add(s.bytes)
                .ok_or("placed buffer end overflow")?,
        );
        if !s.offset.is_multiple_of(s.alignment) || e.1 > d.limits().max_buffer_size {
            return Err("invalid buffer suballocation".into());
        }
    }
    let mut buffers = BTreeMap::new();
    for (i, (usage, size)) in allocation {
        buffers.insert(
            i,
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("RDG shared transient buffer"),
                usage,
                size,
                mapped_at_creation: false,
            }),
        );
    }
    Ok(slots
        .iter()
        .map(|s| (s.slot, (buffers[&s.backing].clone(), s.offset)))
        .collect())
}
