//! Pack whole, non-linear images into aligned ranges. Each block is
//! capped by its largest member. The independent lifetime-chain layout
//! remains a candidate when packing would leave a more expensive tail.
use super::layout::{Block, Requirement};
use super::*;

fn offset(block: &Block, r: Requirement) -> Option<u64> {
    if block.mask & r.mask == 0 || r.bytes > block.bytes {
        return None;
    }
    let live = block
        .images
        .iter()
        .filter(|other| other.image.first <= r.image.last && r.image.first <= other.image.last)
        .map(|p| (p.offset, p.bytes));
    gap(live, block.bytes, r.bytes, r.alignment)
}

pub(super) fn gap(
    entries: impl Iterator<Item = (u64, u64)>,
    capacity: u64,
    bytes_needed: u64,
    alignment: u64,
) -> Option<u64> {
    let mut live = entries.collect::<Vec<_>>();
    live.sort_unstable();
    let mut at = 0u64;
    for (start, bytes) in live {
        if at.checked_add(bytes_needed)? <= start {
            return Some(at);
        }
        at = at.max(
            start
                .checked_add(bytes)?
                .checked_next_multiple_of(alignment)?,
        );
    }
    (at.checked_add(bytes_needed)? <= capacity).then_some(at)
}

pub(super) fn pack(items: &[Requirement]) -> Vec<Block> {
    let mut sorted = items.to_vec();
    sorted.sort_by_key(|r| {
        (
            std::cmp::Reverse(r.bytes),
            std::cmp::Reverse(r.alignment),
            r.image.first,
            r.image.slot,
        )
    });
    let mut blocks = Vec::<Block>::new();
    for mut r in sorted {
        let candidate = blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| offset(b, r).map(|at| (b.bytes, at, i)))
            .min();
        if let Some((_, at, i)) = candidate {
            let b = &mut blocks[i];
            r.offset = at;
            b.alignment = b.alignment.max(r.alignment);
            b.mask &= r.mask;
            b.images.push(r);
        } else {
            blocks.push(Block {
                images: vec![r],
                bytes: r.bytes,
                alignment: r.alignment,
                mask: r.mask,
            });
        }
    }
    blocks
}

/// Track the last live writer or reader of each byte interval, even
/// when a large image is replaced by several smaller simultaneous ones.
/// Only the first successor can end a split transition on the old image.
/// Later reuses of another subrange use a full memory dependency.
pub(super) fn owners(block: &Block, edges: &mut Vec<HeapSwitch>) -> Result<(), String> {
    let mut ranges = Vec::<(Range<u64>, Image)>::new();
    let mut released = BTreeSet::new();
    for r in &block.images {
        let lo = r.offset;
        let hi = lo.checked_add(r.bytes).ok_or("placed offset overflow")?;
        if hi > block.bytes || !lo.is_multiple_of(r.alignment) || block.mask & r.mask == 0 {
            return Err("misaligned or incompatible heap placement".into());
        }
        let mut seen = BTreeSet::new();
        let mut next = Vec::with_capacity(ranges.len() + 2);
        for (range, old) in ranges.drain(..) {
            if range.end <= lo || hi <= range.start {
                next.push((range, old));
                continue;
            }
            if old.last >= r.image.first {
                return Err("overlapping live images in native heap".into());
            }
            if seen.insert(old.slot) {
                edges.push(HeapSwitch {
                    previous: old.slot,
                    next: r.image.slot,
                    last_use: old.last,
                    release: old.last,
                    acquire: r.image.first,
                    last_access: old.last_access,
                    first_successor: released.insert(old.slot),
                });
            }
            if range.start < lo {
                next.push((range.start..lo, old));
            }
            if hi < range.end {
                next.push((hi..range.end, old));
            }
        }
        next.push((lo..hi, r.image));
        ranges = next;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::layout::Placement;
    use super::*;
    fn item(slot: usize, first: usize, last: usize, bytes: u64, alignment: u64) -> Requirement {
        Requirement {
            bytes,
            alignment,
            offset: 0,
            mask: 1,
            image: Image {
                slot,
                first,
                last,
                last_access: Access::Color,
                size: wgpu::Extent3d::default(),
                format: wgpu::TextureFormat::Rgba8Unorm,
                samples: 1,
                mips: 1,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                payload: bytes,
            },
        }
    }
    #[test]
    fn rdg_heap_reuses_both_halves_and_fans_in_to_a_single_owner() {
        let set = [
            item(0, 0, 0, 512, 128),
            item(1, 2, 5, 192, 64),
            item(2, 3, 4, 256, 256),
            item(3, 7, 7, 512, 128),
        ];
        let p = Placement::new(set, 1472, Some(512)).unwrap();
        assert_eq!(p.report.total_bytes, 512);
        assert_eq!(p.report.slots.len(), 4);
        assert_ne!(p.report.slots[1].offset, p.report.slots[2].offset);
        assert!(p.report.slots[2].offset.is_multiple_of(256));
        let edges = &p.report.switches;
        assert_eq!(
            edges
                .iter()
                .map(|e| (e.previous, e.next))
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([(0, 1), (0, 2), (0, 3), (1, 3), (2, 3)])
        );
        assert_eq!(
            edges
                .iter()
                .filter(|e| e.previous == 0 && e.split())
                .count(),
            1
        );
        assert!(Placement::new(set, 1472, Some(511)).is_err());
    }

    #[test]
    fn rdg_heap_interval_owners_match_exhaustive_byte_map() {
        let mut seed = 23u32;
        let mut rand = |top: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) % top
        };
        for _ in 0..100 {
            let set = (0..32)
                .map(|i| {
                    let first = rand(24) as usize;
                    let mut r = item(
                        i,
                        first,
                        first + rand(4) as usize,
                        1 + u64::from(rand(96)),
                        1 << rand(5),
                    );
                    r.mask = 1 + rand(7);
                    r
                })
                .collect::<Vec<_>>();
            let total = set.iter().map(|r| r.image.payload).sum();
            let p = Placement::new(set, total, None).unwrap();
            let mut expected = BTreeSet::new();
            for b in &p.blocks {
                let mut owners = vec![None::<Image>; b.bytes as usize];
                for r in &b.images {
                    assert_ne!(b.mask & r.mask, 0);
                    assert_eq!(r.offset % r.alignment, 0);
                    for owner in &mut owners[r.offset as usize..(r.offset + r.bytes) as usize] {
                        if let Some(old) = owner.replace(r.image) {
                            assert!(old.last < r.image.first);
                            expected.insert((old.slot, r.image.slot));
                        }
                    }
                }
            }
            assert_eq!(
                expected,
                p.report
                    .switches
                    .iter()
                    .map(|e| (e.previous, e.next))
                    .collect()
            );
            assert_eq!(expected.len(), p.report.switches.len());
        }
    }
}
