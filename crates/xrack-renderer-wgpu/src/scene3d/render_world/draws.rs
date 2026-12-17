//! Byte addressing shared by authored model draws, GPU world LOD bins,
//! shadow casters and meshlets. The streams have different WGSL alignments.
use super::super::GpuPart;
use wgpu::{Buffer, RenderPass};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::scene3d) struct DrawTable {
    first: u64,
    stride: u64,
}
impl DrawTable {
    /// Both indexed and non-indexed model draws reserve five words.
    pub const PARTS: Self = Self {
        first: 0,
        stride: 20,
    };
    /// Four-word commands after the meshlet dispatch header.
    pub const MESHLETS: Self = Self {
        first: 48,
        stride: 16,
    };
    /// Shadow compaction reserves an aligned pair of vec4 per LOD.
    pub const CASTERS: Self = Self {
        first: 0,
        stride: 32,
    };
    pub fn actors(groups: u32, indexed: bool) -> Self {
        if indexed {
            Self {
                first: 16 * (1 + u64::from(groups)),
                stride: 32,
            }
        } else {
            Self {
                first: 16,
                stride: 16,
            }
        }
    }
    pub fn offset(self, index: u64) -> u64 {
        self.first + self.stride * index
    }
    pub fn part_index(bytes: usize) -> u32 {
        debug_assert_eq!(bytes % Self::PARTS.stride as usize, 0);
        (bytes / Self::PARTS.stride as usize) as u32
    }
    pub fn append_parts(bytes: &mut Vec<u8>, parts: &[GpuPart]) {
        for part in parts {
            let range = &part.vertices;
            for value in [range.len() as u32, 0, range.start, 0, 0] {
                bytes.extend(value.to_ne_bytes());
            }
        }
    }
    pub fn draw(self, pass: &mut RenderPass<'_>, args: &Buffer, count: u32, indexed: bool) {
        for i in 0..count {
            submit(pass, args, self.offset(i.into()), indexed);
        }
    }
}
pub(in crate::scene3d) fn submit(
    pass: &mut RenderPass<'_>,
    args: &Buffer,
    offset: u64,
    indexed: bool,
) {
    debug_assert!(
        offset.is_multiple_of(4) && offset + if indexed { 20 } else { 16 } <= args.size()
    );
    if indexed {
        pass.draw_indexed_indirect(args, offset);
    } else {
        pass.draw_indirect(args, offset);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_shadow_and_lod_records_are_disjoint() {
        for groups in 1..=32 {
            let plain = DrawTable::actors(groups, false);
            let indexed = DrawTable::actors(groups, true);
            assert_eq!(plain.offset(0), 16);
            assert_eq!(plain.offset(groups.into()), indexed.offset(0));
            assert_eq!(
                indexed.offset(1) - indexed.offset(0),
                DrawTable::CASTERS.offset(1)
            );
            assert_eq!(
                DrawTable::part_index(DrawTable::PARTS.offset(groups.into()) as usize),
                groups
            );
        }
        assert_eq!(DrawTable::MESHLETS.offset(1), 64);
    }
}
