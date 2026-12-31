//! Mount an external atlas once, then instance animated stacks, skinned
//! attachments or complete map layers into either stage projection.
use super::*;

pub struct Mounted {
    slots: BTreeMap<String, u64>,
    pub book: Book,
    pub atlas: Atlas,
    pub first: u32,
    pub rigs: BTreeMap<String, Arc<Skin>>,
}
#[derive(Default, Clone)]
pub struct Appearance {
    pub targets: BTreeMap<String, Target>,
    /// Fixed-step dynamics can supply a pose once for all cameras.
    pub solved: Option<Pose>,
    /// Offsets in the local coordinate system of each joint.
    pub joints: BTreeMap<String, Transform>,
    pub motion: RigPlayback,
    pub shapes: BTreeMap<String, f32>,
    pub material: Material,
    /// An explicit nearest/smooth override follows shared material resolution.
    pub smooth: Option<bool>,
    pub shadow: Option<ShadowSource>,
    pub hidden: bool,
    pub outfit: Option<String>,
    pub opacity: Option<f32>,
}
#[derive(Clone)]
pub struct Actor {
    pub base: u64,
    pub world: Transform,
    pub plane: i32,
    pub order: i32,
    pub clip: Clip,
    pub layers: BTreeMap<String, Appearance>,
}
impl Actor {
    pub fn new(base: u64, world: Transform) -> Self {
        Self {
            base,
            world,
            plane: 0,
            order: 0,
            clip: Clip::None,
            layers: BTreeMap::new(),
        }
    }
}
impl Artwork {
    /// Resolve page bytes from the player's mounted content, including
    /// packages and browser asset stores.
    pub fn library(
        &mut self,
        manifest: &[u8],
        read: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<Mounted> {
        let (book, atlas) = crate::effects::load_atlas(manifest, read)?;
        self.mount(book, atlas)
    }
    pub fn mount(&mut self, book: Book, atlas: Atlas) -> Result<Mounted> {
        book.validate()?;
        if book.sprites != atlas.frames
            || book.pages.len() != atlas.pages.len()
            || !book
                .pages
                .iter()
                .zip(&atlas.pages)
                .all(|(meta, image)| meta.size == image.pixels.size())
        {
            return Err("Sprite page mismatch".into());
        }
        let rigs = book
            .rigs
            .keys()
            .map(|k| Ok((k.clone(), Arc::new(book.skin(k)?))))
            .collect::<Result<_>>()?;
        let first = self.install_atlas(&atlas);
        let slots = book
            .exposures
            .iter()
            .flat_map(|frame| frame.parts.iter().map(|p| p.layer.clone()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .enumerate()
            .map(|(i, k)| (k, i as u64))
            .collect();
        Ok(Mounted {
            slots,
            book,
            atlas,
            rigs,
            first,
        })
    }
    pub fn clear_draws(&mut self) {
        self.draws.clear();
        self.skins.clear();
    }
}
impl Mounted {
    /// A missing cel or a Z-index change never reassigns another layer's
    /// transform, hit-test identity or wardrobe socket.
    pub fn part_id(&self, base: u64, layer: &str) -> Option<u64> {
        base.checked_add(*self.slots.get(layer)?)
    }
    pub fn part_count(&self) -> usize {
        self.slots.len()
            + self
                .book
                .wardrobes
                .values()
                .map(|w| w.library.slots.len())
                .sum::<usize>()
    }
    pub fn play(
        &self,
        art: &mut Artwork,
        actor: &Actor,
        clip: &str,
        time_ms: u64,
    ) -> Result<Vec<u64>> {
        let (_, exposure) = self
            .book
            .sample(clip, time_ms)
            .ok_or("Missing animation sequence")?;
        self.pose(art, actor, exposure, time_ms)
    }
    fn pose(
        &self,
        art: &mut Artwork,
        actor: &Actor,
        exposure: &Exposure,
        time_ms: u64,
    ) -> Result<Vec<u64>> {
        if !actor.world.valid() || actor.base == 0 {
            return Err("Invalid layered actor".into());
        }
        let mut items = Vec::new();
        let mut skins = BTreeMap::new();
        let mut ids = Vec::new();
        let mut present = art
            .draws
            .iter()
            .map(|d| d.id)
            .collect::<std::collections::BTreeSet<_>>();
        for (index, part) in exposure.parts.iter().enumerate() {
            let look = actor.layers.get(&part.layer);
            let opacity = look.and_then(|a| a.opacity).unwrap_or(part.opacity);
            if !(0.0..=1.).contains(&opacity) {
                return Err("Invalid instance opacity".into());
            }
            if look.is_some_and(|v| v.hidden) || opacity == 0. {
                continue;
            }
            let id = self
                .part_id(actor.base, &part.layer)
                .ok_or("Layer ID overflow")?;
            if !present.insert(id) {
                return Err(format!("Sprite ID {id} already exists"));
            }
            let frame = self
                .atlas
                .frames
                .get(&part.sprite)
                .ok_or("Missing animation frame")?;
            let rig = self.rigs.get(&part.sprite);
            let mesh = if let Some(rig) = rig {
                let base = RigPlayback::default();
                let mut sampled = rig.animate(look.map_or(&base, |a| &a.motion), time_ms)?;
                let mut local = rig.rest();
                for (bone, delta) in local.iter_mut().zip(sampled.deltas) {
                    *bone = delta.transform().then(*bone);
                }
                if let Some(appearance) = look {
                    for (joint, &delta) in &appearance.joints {
                        let i = rig
                            .joints
                            .iter()
                            .position(|b| &b.name == joint)
                            .ok_or_else(|| format!("Unknown joint '{joint}'"))?;
                        local[i] = delta.then(local[i]);
                    }
                }
                let pose = if let Some(solved) = look.and_then(|style| style.solved.as_ref()) {
                    rig.from_world(solved.world.clone())?
                } else if look.is_none_or(|v| v.motion.enabled)
                    && (!rig.motion.constraints.is_empty()
                        || look.is_some_and(|v| !v.targets.is_empty()))
                {
                    let empty = BTreeMap::new();
                    rig.pose(&rig.constrained(&local, look.map_or(&empty, |v| &v.targets))?)?
                } else {
                    rig.pose(&local)?
                };
                if let Some(actor) = look {
                    sampled
                        .shapes
                        .extend(actor.shapes.iter().map(|(k, v)| (k.clone(), *v)));
                }
                let shapes = sampled.shapes;
                rig.morph(&shapes)?;
                skins.insert(
                    id,
                    Skinning {
                        rig: rig.clone(),
                        pose,
                        shapes,
                    },
                );
                rig.mesh.clone()
            } else {
                self.atlas.mesh(&part.sprite).ok_or("Unknown sprite")?
            };
            let mut draw = Draw::new(id, mesh);
            draw.material = self.book.material(
                &part.sprite,
                self.first,
                look.map_or_else(Material::default, |l| l.material),
            )?;
            draw.material.sheet = Some(
                self.first
                    .checked_add(frame.page)
                    .ok_or("Atlas index overflow")?,
            );
            draw.silhouette = frame.shadow_uv(self.atlas.pages[frame.page as usize].pixels.size());
            if let Some(source) = look.and_then(|l| l.shadow) {
                draw.material.shadow = source;
            }
            draw.material.tint[3] *= opacity;
            if part.blend != Blend::Alpha {
                draw.material.blend = part.blend;
            }
            if let Some(smooth) = look.and_then(|l| l.smooth) {
                draw.material.smooth = smooth;
            }
            draw.clip = actor.clip;
            if let Some(baked) = &self.book.baked {
                for channel in &mut draw.material.tint[..3] {
                    *channel *= baked.range;
                }
                draw.material.lights = 0;
            }
            let at = [
                part.origin[0] + frame.pivot[0],
                part.origin[1] + frame.pivot[1],
            ];
            draw.transform = Transform::trs(at, 0., [1.; 2]).then(actor.world);
            draw.key = SortKey {
                plane: actor.plane,
                order: actor.order,
                at: actor.world.offset,
                group: actor.base,
                part: index as i32,
            };
            draw.validate()?;
            ids.push(id);
            if let Some(wardrobe) = self.book.wardrobes.get(&part.layer) {
                let costume = wardrobe.costume(look.and_then(|l| l.outfit.as_deref()))?;
                let offset = self.slots.len()
                    + self
                        .book
                        .wardrobes
                        .iter()
                        .take_while(|(name, _)| *name != &part.layer)
                        .map(|(_, w)| w.library.slots.len())
                        .sum::<usize>();
                let base = actor
                    .base
                    .checked_add(offset as u64)
                    .ok_or("Wardrobe ID overflow")?;
                let skin = skins.get(&id).ok_or("No pose for wardrobe")?;
                let extras =
                    self.accessories(&draw, skin, base, &wardrobe.library, &costume, time_ms)?;
                for (extra, outfit) in extras {
                    if !present.insert(extra.id) {
                        return Err("Wardrobe ID already used".into());
                    }
                    if let Some(binding) = outfit {
                        skins.insert(extra.id, binding);
                    }
                    ids.push(extra.id);
                    items.push(extra);
                }
            }
            items.push(draw);
        }
        art.draws.extend(items);
        art.skins.extend(skins);
        Ok(ids)
    }
    /// Attach the selected wardrobe after posing the body. The atlas may be
    /// a different book, so an outfit can be swapped independently.
    pub fn dress(
        &self,
        art: &mut Artwork,
        body: u64,
        first_id: u64,
        library: &Library,
        costume: &Costume,
    ) -> Result<usize> {
        let actor = art
            .draws
            .iter()
            .find(|d| d.id == body)
            .ok_or("Missing wardrobe actor")?;
        let skin = art.skins.get(&body).ok_or("No skeleton on this actor")?;
        let draws = self.accessories(actor, skin, first_id, library, costume, 0)?;
        if draws
            .iter()
            .any(|(d, _)| art.draws.iter().any(|other| other.id == d.id))
        {
            return Err("Duplicate wardrobe ID".into());
        }
        let count = draws.len();
        for (d, binding) in draws {
            if let Some(skin) = binding {
                art.skins.insert(d.id, skin);
            }
            art.draws.push(d);
        }
        Ok(count)
    }
    fn accessories(
        &self,
        actor: &Draw,
        skin: &Skinning,
        first_id: u64,
        library: &Library,
        costume: &Costume,
        time_ms: u64,
    ) -> Result<Vec<(Draw, Option<Skinning>)>> {
        let attachments = library.attachments(&self.atlas, costume, &skin.rig, &skin.pose)?;
        let mut draws = Vec::new();
        for (i, (order, key, local)) in attachments.into_iter().enumerate() {
            let id = first_id
                .checked_add(i as u64)
                .ok_or("Wardrobe ID overflow")?;
            let frame = &self.atlas.frames[key];
            let mut d = Draw::new(id, self.atlas.mesh(key).ok_or("Missing costume sprite")?);
            d.transform = local.then(actor.transform);
            d.key = SortKey {
                part: order,
                ..actor.key
            };
            d.clip = actor.clip;
            d.material = self.book.material(key, self.first, d.material)?;
            d.silhouette = frame.shadow_uv(self.atlas.pages[frame.page as usize].pixels.size());
            d.material.lights &= actor.material.lights;
            d.material.tint[3] *= actor.material.tint[3];
            d.material.sheet = Some(
                self.first
                    .checked_add(frame.page)
                    .ok_or("Wardrobe page overflow")?,
            );
            d.validate()?;
            let binding = if let Some(rig) = self.rigs.get(key) {
                let sample = rig.animate(&RigPlayback::default(), time_ms)?;
                let mut local = rig.rest();
                for (m, delta) in local.iter_mut().zip(sample.deltas) {
                    *m = delta.transform().then(*m);
                }
                let pose = rig.pose(&rig.constrained(&local, &Default::default())?)?;
                d.mesh = rig.mesh.clone();
                Some(Skinning {
                    rig: rig.clone(),
                    pose,
                    shapes: sample.shapes,
                })
            } else {
                None
            };
            draws.push((d, binding));
        }
        Ok(draws)
    }
    pub(super) fn tile_surface(&self, key: &str, layer: &MapLayer) -> Result<Material> {
        let f = self.atlas.frames.get(key).ok_or("Missing tile frame")?;
        let mut m = self.book.material(
            key,
            self.first,
            Material {
                tint: layer.tint,
                blend: layer.blend,
                ..Default::default()
            },
        )?;
        m.sheet = Some(self.first.checked_add(f.page).ok_or("Tile page overflow")?);
        Ok(m)
    }
    fn background(
        &self,
        stage: &mut Artwork,
        layer: &MapLayer,
        image: &MapImage,
        offset: Point,
        base: &mut u64,
    ) -> Result<()> {
        let frame = self
            .atlas
            .frames
            .get(&image.frame)
            .ok_or("Missing image layer frame")?;
        let size = frame.size.map(|n| n as f32);
        let material = self.tile_surface(&image.frame, layer)?;
        let mesh = self
            .atlas
            .mesh(&image.frame)
            .ok_or("Missing image layer mesh")?;
        let span = |axis: usize| {
            if image.repeat[axis] {
                (((stage.bounds[0][axis] - offset[axis]) / size[axis]).floor() as i32)
                    ..(((stage.bounds[1][axis] - offset[axis]) / size[axis]).ceil() as i32)
            } else {
                0..1
            }
        };
        let (xs, ys) = (span(0), span(1));
        if xs.len().saturating_mul(ys.len()) > 65536 {
            return Err("Too many image layer repeats in this view".into());
        }
        for y in ys {
            for x in xs.clone() {
                let mut draw = Draw::new(*base, mesh.clone());
                draw.material = material;
                draw.silhouette =
                    frame.shadow_uv(self.atlas.pages[frame.page as usize].pixels.size());
                draw.transform.offset = std::array::from_fn(|i| {
                    offset[i] + frame.pivot[i] + [x, y][i] as f32 * size[i]
                });
                draw.key.plane = layer.order;
                draw.key.at = draw.transform.offset;
                stage.draws.push(draw);
                *base = base.checked_add(1).ok_or("Image layer ID overflow")?;
            }
        }
        Ok(())
    }
    pub fn map(
        &self,
        art: &mut Artwork,
        index: &WorldIndex,
        map: &WorldMap,
        first_id: u64,
        ms: u64,
    ) -> Result<usize> {
        let begin = art.draws.len();
        let mut base = first_id;
        let outcome = (|| {
            for layer in &index.layers {
                let n = art.add_tiles(ms, map, layer, self, base)?;
                base = base.checked_add(n as u64).ok_or("Tile ID overflow")?;
                if !layer.visible {
                    continue;
                }
                let camera = std::array::from_fn(|i| (art.bounds[0][i] + art.bounds[1][i]) * 0.5);
                let offset = layer.translation(camera);
                if let Some(image) = &layer.image {
                    self.background(art, layer, image, offset, &mut base)?;
                }
                for marker in index
                    .landmarks
                    .iter()
                    .filter(|m| m.layer == layer.key && m.visible)
                {
                    let ObjectShape::Tile(tile) = marker.shape else {
                        continue;
                    };
                    let info = map
                        .palette
                        .get(&tile.id)
                        .ok_or("Tile object outside palette")?;
                    let key = info.sample(ms);
                    let f = self
                        .atlas
                        .frames
                        .get(key)
                        .ok_or("Missing map object frame")?;
                    let (size, tr) = marker.tile_placement(info, offset);
                    let mut mesh = self.atlas.mesh(key).ok_or("Missing tile object mesh")?;
                    for p in &mut mesh.points {
                        let local =
                            std::array::from_fn(|i| (p[i] + f.pivot[i]) / f.size[i] as f32 - 0.5);
                        *p = tile.offset(local, size);
                    }
                    let mut draw = Draw::new(base, mesh);
                    draw.material = self.tile_surface(key, layer)?;
                    draw.silhouette = f.shadow_uv(self.atlas.pages[f.page as usize].pixels.size());
                    draw.transform = tr;
                    draw.key.plane = layer.order;
                    draw.key.at = tr.offset;
                    art.draws.push(draw);
                    base = base.checked_add(1).ok_or("Tile object ID overflow")?;
                }
                for path in index
                    .strips
                    .iter()
                    .filter(|p| p.layer == layer.key && p.visible(art.bounds, offset))
                {
                    for (tile, mesh) in path.tile_meshes(&self.atlas, &map.palette, ms)? {
                        let mut d = Draw::new(base, mesh);
                        let key = map
                            .palette
                            .get(&tile)
                            .ok_or("Unknown strip tile")?
                            .sample(ms);
                        d.material = self.tile_surface(key, layer)?;
                        let frame = &self.atlas.frames[key];
                        d.silhouette =
                            frame.shadow_uv(self.atlas.pages[frame.page as usize].pixels.size());
                        d.transform.offset = offset;
                        d.key.at = offset;
                        d.key.plane = layer.order;
                        d.key.order = 1;
                        art.draws.push(d);
                        base = base.checked_add(1).ok_or("Strip ID overflow")?;
                    }
                }
            }
            Ok(art.draws.len() - begin)
        })();
        if outcome.is_err() {
            art.draws.truncate(begin);
        }
        outcome
    }
}
