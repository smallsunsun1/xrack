//! Extra path texture levels share the existing material buffer. Allocate
//! them only after the base images, face records and scalar layers are safe.
use std::collections::HashMap;
use std::sync::Arc;
use xrack_runtime::scene3d::{MeshImage, MeshTexture, TextureColorSpace, TextureFilter};

#[derive(Default)]
pub(super) struct Map {
    pub words: [u32; 9],
    mip: Option<(Arc<MeshImage>, bool)>,
}

impl Map {
    pub(super) fn filtered(&self) -> bool {
        self.mip.is_some() || self.words[2] & 512 != 0
    }

    pub(super) fn new(words: [u32; 9], texture: &MeshTexture) -> Self {
        let mip = texture.sampling.mip_filter.and_then(|filter| {
            texture.image.mip_extents().next()?;
            Some((texture.image.clone(), filter == TextureFilter::Linear))
        });
        Self { words, mip }
    }
}

struct Chain {
    image: Arc<MeshImage>,
    space: TextureColorSpace,
    base: u32,
    // Byte addresses of descriptors and the requested between-level filter.
    users: Vec<(usize, bool)>,
    first: usize,
    levels: usize,
    bytes: usize,
}

#[derive(Default)]
pub(super) struct Chains {
    by_base: HashMap<(u32, usize), usize>,
    entries: Vec<Chain>,
}

impl Chains {
    // A bit in the mask means the corresponding map holds sRGB color.
    // An authored chain is already encoded. Generated color and data
    // chains must be distinct even when they share level zero.
    pub(super) fn write<const N: usize>(
        &mut self,
        data: &mut Vec<u8>,
        maps: [Map; N],
        color_mask: usize,
    ) {
        for (i, map) in maps.into_iter().enumerate() {
            if let Some((image, linear)) = map.mip {
                let space = if color_mask & (1 << i) == 0 {
                    TextureColorSpace::Linear
                } else {
                    TextureColorSpace::Srgb
                };
                let key = (
                    map.words[0],
                    if image.authored_level_count().is_some() {
                        0
                    } else {
                        space.slot()
                    },
                );
                let entries = &mut self.entries;
                let id = *self.by_base.entry(key).or_insert_with(|| {
                    let levels = image.mip_extents().count();
                    entries.push(Chain {
                        image,
                        space,
                        base: map.words[0],
                        users: Vec::new(),
                        first: levels + 1,
                        levels,
                        bytes: 0,
                    });
                    entries.len() - 1
                });
                entries[id].users.push((data.len(), linear));
            }
            for word in map.words {
                data.extend_from_slice(&word.to_le_bytes());
            }
        }
    }

    pub(super) fn finish(mut self, data: &mut Vec<u8>, limit: usize) {
        // Give all images a chance at a coarse tail, then fill finer
        // levels in ascending size order. Ties follow first material use.
        let mut requests = Vec::new();
        for (id, entry) in self.entries.iter().enumerate() {
            for (index, [w, h]) in entry.image.mip_extents().enumerate() {
                requests.push((w as usize * h as usize * 4, id, index + 1));
            }
        }
        requests.sort_unstable();
        let mut room = limit - data.len();
        for (bytes, id, level) in requests {
            let entry = &mut self.entries[id];
            let cost = bytes + if entry.bytes == 0 { 8 } else { 4 };
            if cost <= room && level + 1 == entry.first {
                entry.first = level;
                entry.bytes += bytes;
                room -= cost;
            }
        }
        for entry in self.entries {
            if entry.bytes > 0 {
                entry.append(data);
            }
        }
        debug_assert!(data.len() <= limit);
    }
}

impl Chain {
    fn append(self, data: &mut Vec<u8>) {
        let mips = self.image.prepare_mips(self.space);
        if mips.len() != self.image.mip_byte_len() || mips.len() < self.bytes {
            return;
        }
        let table = (data.len() / 4) as u32;
        let mut offset = table + 2 + (self.levels - self.first) as u32;
        data.extend_from_slice(&self.base.to_le_bytes());
        for [w, h] in self.image.mip_extents().skip(self.first - 1) {
            data.extend_from_slice(&offset.to_le_bytes());
            offset += w * h;
        }
        data.extend_from_slice(&mips[mips.len() - self.bytes..]);
        for (at, linear) in self.users {
            data[at..at + 4].copy_from_slice(&table.to_le_bytes());
            // Keep wrap, magnification, UV slot and channel bits intact.
            let flags = ((self.levels as u32) << 10)
                | (u32::from(linear) << 14)
                | ((self.first as u32) << 15);
            for (dst, byte) in data[at + 8..at + 12].iter_mut().zip(flags.to_le_bytes()) {
                *dst |= byte;
            }
        }
    }
}
