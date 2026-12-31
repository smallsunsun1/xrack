//! Sparse resumable states. Archive only committed ticks, before accepting the
//! next inbox. A different graph, slot layout or volume invalidates the cache.
use super::*;

const MAX_ARCHIVE: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub signature: u64,
    pub tick: u64,
    carry: f64,
    backlog: u64,
    particles: Vec<(u32, Particle)>,
    history: Vec<(u32, TrailPoint)>,
    serials: Vec<u32>,
    slots: u32,
    events: Vec<Event>,
    uniforms: Vec<V4>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    data: BTreeMap<usize, DataGrid>,
    stats: Statistics,
    by_emitter: Vec<Statistics>,
    scene: Option<Vec<Collider>>,
    fields: Option<Vec<(String, VectorField)>>,
    voxels: Vec<(u32, Voxel)>,
}
fn sparse<T: Default + Copy + PartialEq>(values: &[T]) -> Vec<(u32, T)> {
    values
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| (v != T::default()).then_some((i as u32, v)))
        .collect()
}
fn indexed<T>(source: &[(u32, T)], n: usize) -> bool {
    source.last().is_none_or(|(i, _)| (*i as usize) < n)
        && source.windows(2).all(|v| v[0].0 < v[1].0)
}
impl Snapshot {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        check(
            bytes.len() <= MAX_ARCHIVE,
            "Simulation frame exceeds 128 MiB",
        )?;
        Ok(bytes)
    }
    pub fn decode(program: &Compiled, data: &[u8]) -> Result<Self, String> {
        check(
            data.len() <= MAX_ARCHIVE,
            "Simulation frame exceeds 128 MiB",
        )?;
        let state: Self = serde_json::from_slice(data).map_err(|e| e.to_string())?;
        state.validate(program)?;
        Ok(state)
    }
    /// Resident bytes charged to a scrubbing cache, including painted fields.
    pub fn bytes(&self) -> usize {
        let custom = self
            .fields
            .iter()
            .flatten()
            .map(|(k, f)| k.len() + f.data.len() * 12)
            .sum::<usize>();
        let shapes = self
            .scene
            .iter()
            .flatten()
            .map(|s| match s {
                Collider::Distance(d) => d.distance.len() * 4 + 128,
                _ => 128,
            })
            .sum::<usize>();
        size_of::<Self>()
            + self.particles.capacity() * size_of::<(u32, Particle)>()
            + self.history.capacity() * size_of::<(u32, TrailPoint)>()
            + self.voxels.capacity() * size_of::<(u32, Voxel)>()
            + self.events.capacity() * size_of::<Event>()
            + self.uniforms.capacity() * 16
            + self
                .data
                .values()
                .map(|g| g.values.capacity() * size_of::<V4>())
                .sum::<usize>()
            + self.serials.capacity() * 4
            + self.by_emitter.capacity() * size_of::<Statistics>()
            + custom
            + shapes
    }
    fn validate(&self, program: &Compiled) -> Result<(), String> {
        for (&index, grid) in &self.data {
            grid.validate()?;
            let Some(Table::Data(original)) = program.tables.get(index) else {
                return Err("Unknown cached data interface".into());
            };
            check(
                (grid.size, grid.sampling, grid.element)
                    == (original.size, original.sampling, original.element),
                "Mismatched cached grid signature",
            )?;
        }

        check(
            self.signature == program.signature,
            "Simulation cache does not match this graph or its layout",
        )?;
        check(
            self.tick <= u32::MAX as u64
                && (0.0..1.).contains(&self.carry)
                && self.slots <= program.count
                && self.serials.len() == program.emitters.len()
                && self.by_emitter.len() == program.emitters.len()
                && Statistics::together(&self.by_emitter) == self.stats
                && self.uniforms.len() == program.parameters.len()
                && self
                    .uniforms
                    .iter()
                    .zip(&program.parameters)
                    .all(|(v, (name, _))| program.check_parameter(name, *v).is_ok())
                && indexed(&self.particles, program.count as usize)
                && indexed(&self.history, program.trail_points)
                && self.events.len() == self.stats.events as usize
                && self.events.len() <= program.event_capacity as usize
                && self
                    .events
                    .iter()
                    .all(|e| e.valid(program) && e.particle.tag[0] != u32::MAX)
                && self
                    .history
                    .iter()
                    .all(|(_, v)| finite(v.width) && v.position.into_iter().all(finite)),
            "Invalid simulation cache state",
        )?;
        let mut live = vec![0u32; program.emitters.len()];
        for &(id, p) in &self.particles {
            let Some(layer) = program.emitters.get(p.tag[0] as usize) else {
                return Err("Invalid particle emitter".into());
            };
            check(
                p.valid()
                    && id >= layer.start
                    && id < layer.start + layer.count
                    && p.status[0] <= 1
                    && (p.status[3] as usize) <= layer.trail_count
                    && u64::from(p.status[3]) <= self.tick
                    && p.tag[2] <= MAX_DEPTH,
                "Invalid cached particle or trail cursor",
            )?;
            live[p.tag[0] as usize] += u32::from(p.alive());
        }

        let mut sent = vec![0u32; program.emitters.len()];
        for e in &self.events {
            let count = sent
                .get_mut(e.particle.tag[0] as usize)
                .ok_or("Unknown event owner")?;
            *count += 1;
        }
        check(
            self.by_emitter
                .iter()
                .enumerate()
                .all(|(i, row)| row.alive == live[i] && row.events == sent[i]),
            "Emitter counts disagree with cached particles or events",
        )?;
        if let Some(colliders) = &self.scene {
            Scene::new(colliders.clone())?;
        }
        if let Some(fields) = &self.fields {
            check(
                fields
                    .iter()
                    .map(|p| &p.0)
                    .eq(program.fields.iter().map(|p| &p.0)),
                "Cached vector field layout mismatch",
            )?;
            for (_, field) in fields {
                field.validate()?;
            }
        }
        let n = program.flow.as_ref().map_or(0, |v| v.cells);
        check(
            indexed(&self.voxels, n)
                && self.voxels.iter().all(|(_, v)| {
                    [v.density, v.heat, v.fuel, v.burn]
                        .into_iter()
                        .all(|x| (0.0..=4096.).contains(&x))
                        && v.velocity.into_iter().all(finite)
                }),
            "Invalid cached fluid state",
        )
    }
}
impl Instance {
    pub fn checkpoint(&self) -> Result<Snapshot, String> {
        check(
            self.external.is_empty() && self.flow.as_ref().is_none_or(|v| v.queued.is_empty()),
            "Commit external events and fluid injections before checkpointing",
        )?;
        let state = Snapshot {
            signature: self.program.signature,
            tick: self.cursor,
            carry: self.carry,
            backlog: self.backlog,
            particles: sparse(&self.state),
            history: sparse(&self.trails),
            serials: self.sequence.clone(),
            slots: self.admitted(),
            events: self.pending.clone(),
            uniforms: self.uniforms.clone(),
            data: self.data.clone(),
            stats: self.stats,
            by_emitter: self.by_emitter.clone(),
            scene: (self.scene.shapes != self.program.scene.shapes)
                .then(|| self.scene.shapes.clone()),
            fields: (self.fields != self.program.fields).then(|| self.fields.clone()),
            voxels: self
                .flow
                .as_ref()
                .map_or_else(Vec::new, |flow| sparse(flow.voxels())),
        };
        state.validate(&self.program)?;
        Ok(state)
    }
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), String> {
        snapshot.validate(&self.program)?;
        self.reset();
        self.cursor = snapshot.tick;
        self.carry = snapshot.carry;
        self.backlog = snapshot.backlog;
        self.sequence.clone_from(&snapshot.serials);
        self.admit(snapshot.slots);
        self.uniforms.clone_from(&snapshot.uniforms);
        self.data.clone_from(&snapshot.data);
        self.pending.clone_from(&snapshot.events);
        self.stats = snapshot.stats;
        self.by_emitter.clone_from(&snapshot.by_emitter);
        self.fields
            .clone_from(snapshot.fields.as_ref().unwrap_or(&self.program.fields));
        let scene = snapshot
            .scene
            .as_ref()
            .unwrap_or(&self.program.scene.shapes);
        self.scene.shapes.clone_from(scene);
        for &(id, p) in &snapshot.particles {
            self.state[id as usize] = p;
        }
        for &(id, h) in &snapshot.history {
            self.trails[id as usize] = h;
        }
        if let (Some(flow), Some(plan)) = (&mut self.flow, &self.program.flow) {
            flow.scene(plan, &self.scene);
            for &(id, v) in &snapshot.voxels {
                flow.cells[id as usize] = v;
            }
        }
        Ok(())
    }
    pub fn uniforms(&self) -> &[V4] {
        &self.uniforms
    }
    pub fn environment(&self) -> (&Scene, &[(String, VectorField)]) {
        (&self.scene, &self.fields)
    }
    pub fn serials(&self) -> &[u32] {
        &self.sequence
    }
    pub fn history(&self) -> &[TrailPoint] {
        &self.trails
    }
}
