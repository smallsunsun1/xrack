//! Byte addressing shared by authored model draws, GPU world LOD bins,
//! shadow casters and meshlets. The streams have different WGSL alignments.
use super::super::GpuPart;
use wgpu::{Buffer, RenderPass};

/// Shared by world material overrides and the ordinary mesh palette.
/// Zero is reserved for an unassigned triangle.
pub(in crate::scene3d) fn assign_material(
    triangles: &mut [u32],
    span: std::ops::Range<usize>,
    slot: usize,
) -> Result<(), String> {
    let id = u32::try_from(slot)
        .ok()
        .and_then(|n| n.checked_add(1))
        .ok_or("material slot overflow")?;
    let rows = triangles
        .get_mut(span)
        .filter(|v| !v.is_empty())
        .ok_or("invalid material triangle range")?;
    if rows.iter().any(|&old| old != 0) {
        return Err("overlapping material assignments".into());
    }
    rows.fill(id);
    Ok(())
}

// Single-part ranges fit in the padding of the two bounding vectors.
// Both visibility kernels can therefore write the full indirect record
// without uploading a separate template. Only multipart draws need one.
#[derive(Default, PartialEq)]
pub(in crate::scene3d) struct PartCommands {
    bytes: usize,
    template: Vec<u8>,
}
impl PartCommands {
    pub fn len(&self) -> usize {
        self.bytes
    }
    pub fn append(&mut self, parts: &[GpuPart]) {
        let before = self.bytes;
        self.bytes += parts.len() * DrawTable::PARTS.stride as usize;
        if parts.len() == 1 {
            if !self.template.is_empty() {
                self.template.resize(self.bytes, 0);
            }
        } else {
            self.template.resize(before, 0);
            DrawTable::append_parts(&mut self.template, parts);
        }
    }
    pub fn allocate(
        &self,
        slot: &mut Option<Table>,
        device: &wgpu::Device,
        stats: &mut super::super::SceneDrawStats,
    ) -> Buffer {
        table(slot, device, &self.template, Some(self.bytes), stats)
    }
}
pub(in crate::scene3d) fn bounds(
    bytes: &mut Vec<u8>,
    bounds: ([f32; 3], [f32; 3]),
    parts: &[GpuPart],
) {
    let (len, first) = match parts {
        [p] => (p.vertices.len() as u32, p.vertices.start),
        _ => (0, 0),
    };
    super::super::append_floats(bytes, bounds.0);
    bytes.extend(len.to_ne_bytes());
    super::super::append_floats(bytes, bounds.1);
    bytes.extend(first.to_ne_bytes());
}

// The first viewport can retain its allocation across frames. Other views
// receive a separate slot to prevent clobbering commands before submission.
pub(in crate::scene3d) struct Table {
    data: Vec<u8>,
    gpu: wgpu::Buffer,
}
pub(in crate::scene3d) fn table(
    slot: &mut Option<Table>,
    device: &wgpu::Device,
    bytes: &[u8],
    indirect: Option<usize>,
    stats: &mut super::super::SceneDrawStats,
) -> wgpu::Buffer {
    if let Some(old) = slot
        && old.data == bytes
        && old.gpu.size() == indirect.unwrap_or(bytes.len()) as u64
    {
        stats.xrg_reused_tables += 1;
        return old.gpu.clone();
    }
    stats.xrg_table_bytes += bytes.len() as u64;
    let flags = if indirect.is_some() {
        wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC
    } else {
        wgpu::BufferUsages::STORAGE
    };
    let gpu = match indirect {
        Some(size) if bytes.is_empty() => device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GPU generated draw commands"),
            size: size as u64,
            usage: flags,
            mapped_at_creation: false,
        }),
        _ => super::super::buffer(device, "XRG material batch table", bytes, flags),
    };
    *slot = Some(Table {
        data: bytes.to_vec(),
        gpu: gpu.clone(),
    });
    gpu
}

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
    pub fn starting_at(self, offset: u64) -> Self {
        Self {
            first: offset,
            ..self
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
        // Keep the native ABI and all subsequent offsets stable. A joined
        // record is never submitted, even by the shared camera depth pass.
        for (i, part) in parts.iter().enumerate() {
            let range = &part.vertices;
            let count = if part.joined {
                0
            } else {
                let end = parts[i + 1..]
                    .iter()
                    .take_while(|p| p.joined)
                    .last()
                    .map_or(range.end, |p| p.vertices.end);
                end - range.start
            };
            for value in [count, 0, range.start, 0, 0] {
                bytes.extend(value.to_ne_bytes());
            }
        }
    }
    pub fn draw(self, pass: &mut RenderPass<'_>, args: &Buffer, count: u32, indexed: bool) {
        // Only tightly packed streams can be submitted as a single range.
        // Indexed world LODs and shadow records have explicit padding.
        if count > 1 && self.stride == if indexed { 20 } else { 16 } {
            if indexed {
                pass.multi_draw_indexed_indirect(args, self.first, count);
            } else {
                pass.multi_draw_indirect(args, self.first, count);
            }
            return;
        }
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
    fn palette_slots_are_one_based_and_a_failed_assignment_is_atomic() {
        let mut ids = [0u32; 5];
        super::assign_material(&mut ids, 1..3, 0).unwrap();
        assert!(super::assign_material(&mut ids, 2..4, 2).is_err());
        assert!(super::assign_material(&mut ids, 4..6, 0).is_err());
        assert!(super::assign_material(&mut ids, 3..3, 0).is_err());
        super::assign_material(&mut ids, 3..5, 7).unwrap();
        assert_eq!(ids, [0, 1, 1, 8, 8]);
    }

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
