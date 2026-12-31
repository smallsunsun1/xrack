use super::*;

fn apply_material(
    draw: &mut Draw,
    lib: &view::Mounted,
    key: &str,
    original: Material,
) -> Result<()> {
    let sprite = lib.atlas.frames.get(key).ok_or("Missing stage sprite")?;
    let mut m = lib.book.material(key, lib.first, original)?;
    m.sheet = Some(
        lib.first
            .checked_add(sprite.page)
            .ok_or("Stage page overflow")?,
    );
    draw.material = m;
    draw.silhouette = sprite.shadow_uv(lib.atlas.pages[sprite.page as usize].pixels.size());
    Ok(())
}

fn sea(art: &mut view::Artwork, water: &data::Water, sample: &data::Sample) -> Result<()> {
    if sample.surface.len() < 2 {
        return Err("Missing water profile".into());
    }
    let mut mesh = Mesh::default();
    let bottom = art.bounds[1][1].max(water.level + 400.);
    let n = sample.surface.len() - 1;
    for (i, &y) in sample.surface.iter().enumerate() {
        let u = i as f32 / n as f32;
        let x = water.left + u * water.width;
        mesh.points.extend([[x, y], [x, bottom.max(y + 1.)]]);
        mesh.uv.extend([[u, 0.], [u, 1.]]);
        if i != 0 {
            let j = 2 * i as u32 - 2;
            mesh.indices.extend([j, j + 1, j + 2, j + 1, j + 2, j + 3]);
        }
    }
    let mut draw = Draw::new(1 << 56, mesh);
    draw.key.plane = water.plane;
    draw.material = Material {
        tint: [0.025, 0.17, 0.32, 0.97],
        blend: Blend::Water,
        lights: 0,
        water: WaterSurface {
            level: water.level,
            phase: sample.tick as f32 / data::HZ as f32,
            amplitude: 2.6,
            wavelength: 60.,
            transmit: 0.23f32.min(1. - water.reflect),
            reflect: water.reflect,
        },
        ..Default::default()
    };
    art.draws.push(draw);
    Ok(())
}
impl Production<'_> {
    pub fn draw(&self) -> Result<()> {
        self.draw_instances(|_| true)
    }
    /// Filter presentation only. Hidden instances keep their simulation clocks,
    /// input messages and history when an editor isolates a cast.
    pub fn draw_instances(&self, visible: impl Fn(usize) -> bool) -> Result<()> {
        let mut view = self
            .stage
            .try_borrow_mut()
            .map_err(|_| "Stage is rendering")?;
        let scene = &self.plan.scene;
        let s = &self.frame;
        let t = data::millis(s.tick);
        view.camera.center = s.camera;
        let art = &mut view.art;
        art.clear_draws();
        art.effects.clear();
        art.bounds = self.plan.bounds(s.camera);
        art.lighting.lights.clear();
        art.lighting.edges.clear();
        if let Some(image) = self.background {
            let mut sky = Draw::new(0, Mesh::grid(scene.view, [1; 2])?);
            sky.key.plane = i32::MIN;
            sky.material.sheet = Some(image);
            sky.material.lights = 0;
            sky.material.smooth = true;
            sky.transform.offset = art.bounds[0];
            art.draws.push(sky);
        }
        if let (Some(index), Some(map), Some(key)) =
            (&self.plan.index, &self.map, &self.plan.ground)
        {
            let lib = &self.loaded[key];
            lib.map(art, index, map, 1, t)?;
            index
                .lights
                .apply(&mut art.lighting, lib.first, lib.atlas.pages.len())?;
            art.lighting.edges = index.contacts(map, art.bounds, t)?.occlusion;
        }
        art.lighting.ambient = scene.ambient;
        for (index, actor) in scene.actors.iter().enumerate() {
            if s.hidden.contains(&actor.id) {
                continue;
            }
            let lib = &self.loaded[&actor.atlas];
            let world = actor.world(s.tick);
            let base = (index as u64 + 1) << 28;
            let m = Material {
                tint: actor.tint,
                lights: actor.mask,
                cast: actor.cast,
                ..Default::default()
            };
            if let Some(key) = &actor.sprite {
                let item = art.sprite(base, &lib.atlas, lib.first, key, world)?;
                apply_material(item, lib, key, m)?;
                item.key.plane = actor.plane;
                item.key.order = actor.order;
                item.clip = actor.occlusion;
            } else {
                let mut appearance = view::Actor::new(base, world);
                appearance.plane = actor.plane;
                appearance.order = actor.order;
                appearance.clip = actor.occlusion;
                let (_, exposure) = lib
                    .book
                    .sample(&actor.sequence, t)
                    .ok_or("Missing stage clip")?;
                for part in &exposure.parts {
                    let mut style = view::Appearance {
                        material: m,
                        ..Default::default()
                    };
                    if lib.book.wardrobes.contains_key(&part.layer) {
                        style.outfit = actor.outfit.clone();
                    }
                    if let Some(rig) = lib.rigs.get(&part.sprite) {
                        style.motion = actor.motion(rig, &part.sprite, s)?;
                        if let Some(pose) = s.poses.get(&actor.id).and_then(|p| p.get(&part.sprite))
                        {
                            style.solved = Some(rig.from_world(pose.clone())?);
                        }
                    }
                    appearance.layers.insert(part.layer.clone(), style);
                }
                lib.play(art, &appearance, &actor.sequence, t)?;
            }
        }
        for piece in &s.fragments {
            let lib = self
                .loaded
                .get(&piece.atlas)
                .ok_or("Missing fragment atlas")?;
            let mut draw = piece.draw.clone();
            apply_material(&mut draw, lib, &piece.sprite, piece.draw.material)?;
            art.draws.push(draw);
        }
        if let Some(water) = &scene.water {
            sea(art, water, s)?;
        }
        for (i, (cast, player)) in scene.casts.iter().zip(&self.players).enumerate() {
            if s.tick >= cast.start && visible(i) {
                player.place(self.plan.placement(i, s.anchors[i]))?;
                art.effects.push(player.clone());
            }
        }
        Ok(())
    }
    pub fn actor_at(&self, at: Point) -> Result<Option<usize>> {
        let stage = self.stage.try_borrow().map_err(|_| "Stage is rendering")?;
        let Some(id) = stage.art.pick(at)? else {
            return Ok(None);
        };
        let group = id >> 28;
        Ok(group
            .checked_sub(1)
            .map(|v| v as usize)
            .filter(|i| *i < self.plan.scene.actors.len()))
    }
}
