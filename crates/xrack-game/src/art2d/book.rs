//! The runtime half of layered artwork and baked effects. A book is metadata
//! only. Decode its external pages with the project's image or package loader.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SheetPage {
    pub file: String,
    pub size: [u32; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub layer: String,
    pub sprite: FrameKey,
    /// Top-left in the original logical canvas.
    pub origin: Point,
    pub opacity: f32,
    pub blend: Blend,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Guide {
    pub rect: [i32; 4],
    pub center: Option<[i32; 4]>,
    pub pivot: Option<[i32; 2]>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Exposure {
    pub millis: u32,
    pub parts: Vec<Part>,
    pub guides: BTreeMap<String, Guide>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Sequence {
    pub frames: Vec<u32>,
    /// Zero repeats indefinitely.
    pub cycles: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BakedView {
    pub source_key: u64,
    pub pixels_per_unit: f32,
    /// Linear radiance represented by a full-scale texture channel.
    pub range: f32,
    pub frequency: u32,
    pub stride: u32,
    pub start: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Book {
    /// Local page indices for auxiliary maps. The owning sprite supplies
    /// the albedo, crop, pivot and rotation.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<FrameKey, Material>,

    pub baked: Option<BakedView>,
    pub canvas: [u32; 2],
    pub pages: Vec<SheetPage>,
    pub sprites: BTreeMap<FrameKey, Frame>,
    pub exposures: Vec<Exposure>,
    pub sequences: BTreeMap<String, Sequence>,
    /// Bind meshes are in source pixels. UVs are local to the complete source
    /// rectangle, independent of trim and atlas rotation.
    pub rigs: BTreeMap<String, Skin>,
    pub wardrobes: BTreeMap<String, Wardrobe>,
}
impl Book {
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        require(
            bytes.len() <= 64 * 1024 * 1024,
            "Atlas manifest exceeds 64 MiB",
        )?;
        let book: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        book.validate()?;
        Ok(book)
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let data = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        require(
            data.len() <= 64 * 1024 * 1024,
            "Atlas manifest exceeds 64 MiB",
        )?;
        Ok(data)
    }
    pub fn validate(&self) -> Result<()> {
        Image::byte_count(self.canvas)?;
        if let Some(b) = &self.baked {
            require(
                b.pixels_per_unit.is_finite()
                    && b.pixels_per_unit > 0.
                    && (1.0..=65504.).contains(&b.range)
                    && (1..=240).contains(&b.frequency)
                    && b.stride > 0
                    && self.exposures.iter().all(|frame| frame.parts.len() == 1)
                    && self.sequences.contains_key("default"),
                "Invalid baked effect projection",
            )?;
        }
        require(
            (1..=64).contains(&self.pages.len())
                && (1..=8192).contains(&self.sprites.len())
                && (1..=8192).contains(&self.exposures.len()),
            "Invalid sprite library size",
        )?;
        let mut bytes = 0;
        for p in &self.pages {
            bytes += Image::byte_count(p.size)? as u64;
            require(
                bytes <= 256 * 1024 * 1024
                    && p.file.len() <= 160
                    && p.file.ends_with(".png")
                    && !p.file.starts_with('.')
                    && p.file
                        .bytes()
                        .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'_' | b'.' | b'-')),
                "Invalid atlas page name or allocation",
            )?;
        }
        for (name, f) in &self.sprites {
            let size = self
                .pages
                .get(f.page as usize)
                .ok_or("Missing atlas page")?
                .size;
            Image::byte_count(f.size)?;
            require(
                !name.is_empty()
                    && name.len() <= 512
                    && valid(f.pivot)
                    && f.sockets
                        .iter()
                        .all(|(k, a)| !k.is_empty() && valid(a.at) && a.rotation.is_finite()),
                "Invalid sprite anchors",
            )?;
            for (i, d) in size.into_iter().enumerate() {
                require(
                    f.rect[i + 2] != 0
                        && f.rect[i].checked_add(f.rect[i + 2]).is_some_and(|e| e <= d)
                        && f.trim[i]
                            .checked_add(f.source_size()[i])
                            .is_some_and(|e| e <= f.size[i]),
                    "Sprite rectangle outside texture",
                )?;
            }
            validate_silhouette(&f.silhouette)?;
            for c in &f.collision {
                c.validate()?;
            }
        }

        for (name, mat) in &self.materials {
            let sprite = self
                .sprites
                .get(name)
                .ok_or("Material references an unknown frame")?;
            let dims = self.pages[sprite.page as usize].size;
            require(
                mat.sheet.is_none()
                    && mat.region.is_none()
                    && !mat.repeat
                    && [mat.normals, mat.surface, mat.glow, mat.mask]
                        .into_iter()
                        .flatten()
                        .all(|v| self.pages.get(v as usize).is_some_and(|p| p.size == dims)),
                "Material maps must match the packed albedo",
            )?;
            require(
                mat.shadow != ShadowSource::Outline || !sprite.silhouette.is_empty(),
                "Paint an outline before using hand-authored shadows",
            )?;
            let mut d = Draw::new(1, sprite.mesh(dims));
            d.material = *mat;
            d.validate()?;
        }
        for (key, rig) in &self.rigs {
            require(self.sprites.contains_key(key), "Skin has no sprite")?;
            rig.validate()?;
            self.check_uv(key, rig)?;
        }
        for (key, sequence) in &self.sequences {
            require(
                !key.is_empty()
                    && !sequence.frames.is_empty()
                    && sequence
                        .frames
                        .iter()
                        .all(|&i| (i as usize) < self.exposures.len()),
                "Invalid animation range",
            )?;
        }
        let mut checked = std::collections::BTreeSet::new();
        let mut mounted = std::collections::BTreeSet::new();
        for frame in &self.exposures {
            require(
                frame.millis > 0 && frame.parts.len() <= 8192,
                "Invalid exposure",
            )?;
            let mut layers = std::collections::BTreeSet::new();
            for part in &frame.parts {
                require(
                    !part.layer.is_empty() && layers.insert(&part.layer),
                    "Repeated or unnamed layer in one frame",
                )?;
                if let Some(wardrobe) = self.wardrobes.get(&part.layer)
                    && checked.insert((&part.layer, &part.sprite))
                {
                    let rig = self
                        .rigs
                        .get(&part.sprite)
                        .ok_or("No rig for a dressed layer")?;
                    wardrobe.validate(&self.sprites, rig)?;
                    mounted.insert(&part.layer);
                }
                require(
                    self.sprites.contains_key(&part.sprite)
                        && valid(part.origin)
                        && (0.0..=1.0).contains(&part.opacity),
                    "Invalid exposure part",
                )?;
            }
        }
        require(
            mounted.len() == self.wardrobes.len(),
            "Wardrobe refers to an unknown layer",
        )?;
        Ok(())
    }
    fn check_uv(&self, key: &str, skin: &Skin) -> Result<()> {
        let frame = &self.sprites[key];
        require(
            skin.mesh.uv.iter().all(|uv| {
                (0..2).all(|i| {
                    let x = uv[i] * frame.size[i] as f32;
                    x >= frame.trim[i] as f32 - 0.01
                        && x <= (frame.trim[i] + frame.source_size()[i]) as f32 + 0.01
                })
            }),
            "Skinned sprite UVs extend past its packed texture",
        )
    }
    pub fn load(&self, mut decode: impl FnMut(&SheetPage) -> Result<Image>) -> Result<Atlas> {
        self.validate()?;
        let mut pages = Vec::new();
        for p in &self.pages {
            let pixels = decode(p)?;
            require(
                pixels.size() == p.size,
                "Atlas page dimensions differ from manifest",
            )?;
            pages.push(AtlasPage { pixels });
        }
        Ok(Atlas {
            pages,
            frames: self.sprites.clone(),
        })
    }
    /// Rebase bind pose and inset UVs once when the library is mounted.
    pub fn skin(&self, key: &str) -> Result<Skin> {
        let sprite = self.sprites.get(key).ok_or("Unknown sprite")?;
        let size = self
            .pages
            .get(sprite.page as usize)
            .ok_or("Missing page")?
            .size;
        let mut rig = self.rigs.get(key).ok_or("No skin for this sprite")?.clone();
        self.check_uv(key, &rig)?;
        for p in &mut rig.mesh.points {
            *p = sub(*p, sprite.pivot);
        }
        for uv in &mut rig.mesh.uv {
            *uv = sprite.uv(std::array::from_fn(|i| uv[i] * sprite.size[i] as f32), size);
        }
        for c in &mut rig.motion.constraints {
            c.target = sub(c.target, sprite.pivot);
            c.pole = sub(c.pole, sprite.pivot);
        }
        for joint in &mut rig.joints {
            if joint.parent.is_none() {
                joint.rest.offset = sub(joint.rest.offset, sprite.pivot);
            }
        }
        rig.validate()?;
        Ok(rig)
    }

    pub fn material(&self, key: &str, first: u32, mut m: Material) -> Result<Material> {
        let Some(spec) = self.materials.get(key) else {
            return Ok(m);
        };
        let frame = self.sprites.get(key).ok_or("Unknown atlas material")?;
        let size = self
            .pages
            .get(frame.page as usize)
            .ok_or("Missing material page")?
            .size;
        let relocate = |v: Option<u32>| {
            v.map(|x| x.checked_add(first).ok_or("Material page overflow"))
                .transpose()
        };
        m.smooth |= spec.smooth;
        m.shadow = spec.shadow;
        m.dissolve = m.dissolve.max(spec.dissolve);
        m.rim = m.rim.max(spec.rim);
        if m.blend == Blend::Alpha {
            m.blend = spec.blend;
            m.water = spec.water;
        }
        m.normals = m.normals.or(relocate(spec.normals)?);
        m.mask = m.mask.or(relocate(spec.mask)?);
        m.glow = m.glow.or(relocate(spec.glow)?);
        m.surface = m.surface.or(relocate(spec.surface)?);
        for i in 0..4 {
            m.tint[i] *= spec.tint[i];
        }
        for i in 0..3 {
            m.emission[i] += spec.emission[i];
        }
        m.lights &= spec.lights;
        m.roughness = spec.roughness;
        m.metalness = spec.metalness;
        m.cast |= spec.cast;
        m.shadow_opacity *= spec.shadow_opacity;
        m.cutoff = m.cutoff.max(spec.cutoff);
        let displacement = add(spec.relief, m.relief);
        m.relief = if frame.rotated {
            [-displacement[1], displacement[0]]
        } else {
            displacement
        };
        let [x, y, w, h] = frame.rect;
        m.region = Some([
            (x as f32 + 0.5) / size[0] as f32,
            (y as f32 + 0.5) / size[1] as f32,
            ((x + w) as f32 - 0.5) / size[0] as f32,
            ((y + h) as f32 - 0.5) / size[1] as f32,
        ]);
        Ok(m)
    }
    pub fn sample(&self, name: &str, elapsed_ms: u64) -> Option<(u32, &Exposure)> {
        let clip = self.sequences.get(name)?;
        let mut total = 0u64;
        for &frame in &clip.frames {
            total = total.checked_add(u64::from(self.exposures.get(frame as usize)?.millis))?;
        }
        if total == 0 {
            return None;
        }
        let mut time = if clip.cycles > 0 && elapsed_ms / total >= u64::from(clip.cycles) {
            total - 1
        } else {
            elapsed_ms % total
        };
        for &frame in &clip.frames {
            let exposure = &self.exposures[frame as usize];
            let span = u64::from(exposure.millis);
            if time < span {
                return Some((frame, exposure));
            }
            time -= span;
        }
        None
    }
}
