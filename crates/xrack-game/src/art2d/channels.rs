//! Auxiliary channels are laid out from the final albedo frames. Copy exactly
//! the same crop, rotation and edge dilation into each companion page.
use super::*;

#[derive(Default, Clone)]
pub struct SurfaceMaps {
    pub material: Material,
    pub silhouette: Vec<Contour>,
    /// Linear tangent normal, opacity, packed AO/roughness/metal/height,
    /// and display-referred emissive color, respectively.
    pub channels: [Option<Image>; 4],
}
impl Atlas {
    pub fn pack_surfaces(
        &mut self,
        maps: BTreeMap<String, SurfaceMaps>,
        padding: u32,
    ) -> Result<BTreeMap<String, Material>> {
        require(padding <= 4096, "Invalid companion padding")?;
        let mut allocated = self
            .pages
            .iter()
            .map(|v| v.pixels.pixels().len())
            .sum::<usize>();
        let mut pages = vec![];
        let mut slots = BTreeMap::new();
        let mut result = BTreeMap::new();
        let mut contours = Vec::new();
        for (key, spec) in maps {
            let f = self.frames.get_mut(&key).ok_or("Unknown material sprite")?;
            validate_silhouette(&spec.silhouette)?;
            contours.push((key.clone(), spec.silhouette));
            let size = self
                .pages
                .get(f.page as usize)
                .ok_or("Unknown albedo page")?
                .pixels
                .size();
            let [x, y, w, h] = f.rect;
            require(
                x >= padding
                    && y >= padding
                    && x.checked_add(w)
                        .and_then(|v| v.checked_add(padding))
                        .is_some_and(|v| v <= size[0])
                    && y.checked_add(h)
                        .and_then(|v| v.checked_add(padding))
                        .is_some_and(|v| v <= size[1]),
                "Insufficient page padding",
            )?;
            let mut material = spec.material;
            require(
                material.sheet.is_none()
                    && material.region.is_none()
                    && [
                        material.mask,
                        material.glow,
                        material.surface,
                        material.normals,
                    ]
                    .iter()
                    .all(Option::is_none),
                "Use source texture names instead of page indices",
            )?;
            for (channel, pixels) in spec.channels.into_iter().enumerate() {
                let Some(src) = pixels else {
                    continue;
                };
                require(
                    src.size() == f.size,
                    "Material texture size differs from source sprite",
                )?;
                let slot = match slots.entry((f.page, channel)) {
                    std::collections::btree_map::Entry::Occupied(e) => *e.get(),
                    std::collections::btree_map::Entry::Vacant(e) => {
                        allocated = allocated
                            .checked_add(Image::byte_count(size)?)
                            .ok_or("Material allocation overflow")?;
                        require(
                            allocated <= 256 << 20 && pages.len() + self.pages.len() < 64,
                            "Too many auxiliary atlas pages",
                        )?;
                        let slot = pages.len();
                        pages.push(AtlasPage {
                            pixels: Image::blank(size)?,
                        });
                        e.insert(slot);
                        slot
                    }
                };
                let page = &mut pages[slot].pixels;
                for j in 0..h + 2 * padding {
                    for i in 0..w + 2 * padding {
                        let a = i.saturating_sub(padding).min(w - 1);
                        let b = j.saturating_sub(padding).min(h - 1);
                        let (u, v) = if f.rotated { (b, w - 1 - a) } else { (a, b) };
                        page.put(
                            [x + i - padding, y + j - padding],
                            src.get([u + f.trim[0], v + f.trim[1]]),
                        );
                    }
                }
                let dest = Some((self.pages.len() + slot) as u32);
                match channel {
                    0 => material.normals = dest,
                    1 => material.mask = dest,
                    2 => material.surface = dest,
                    _ => {
                        material.glow = dest;
                        if material.emission == [0.; 3] {
                            material.emission = [1.; 3];
                        }
                    }
                }
            }
            result.insert(key, material);
        }
        for (key, paths) in contours {
            if let Some(frame) = self.frames.get_mut(&key) {
                frame.silhouette = paths;
            }
        }
        self.pages.extend(pages);
        Ok(result)
    }
}
