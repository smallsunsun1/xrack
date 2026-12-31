//! A lazy index of externally stored simulation frames. Players can resolve
//! cache records from a package without a filesystem or an editor dependency.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Archive {
    pub specification: String,
    pub profile: Limits,
    pub source_key: u64,
    pub signature: u64,
    pub journal: BTreeMap<u64, Vec<Drive>>,
    pub ticks: BTreeMap<u64, String>,
}
impl Archive {
    /// Resolve a recording with its own target layout. Loading a checkpoint
    /// under another layout would corrupt addresses for slots and trails.
    pub fn open(
        bytes: &[u8],
        fetch: impl FnOnce(&str) -> Result<Vec<u8>, String>,
    ) -> Result<(std::sync::Arc<Compiled>, Self), String> {
        let meta = Self::header(bytes)?;
        let spec = fetch(&meta.specification)?;
        check(
            meta.specification == format!("{}.xrspec", crate::asset_id::digest(&spec)),
            "Damaged simulation specification",
        )?;
        let graph = EffectGraph::decode(&spec)?;
        let p = graph.compile(meta.profile)?;
        let a = Self::decode(&p, bytes)?;
        Ok((p, a))
    }
    pub fn header(bytes: &[u8]) -> Result<Self, String> {
        check(bytes.len() <= 16 << 20, "Simulation index is too large")?;
        let a: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        check(
            a.specification
                .strip_suffix(".xrspec")
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())),
            "Invalid simulation specification name",
        )?;
        Ok(a)
    }

    pub fn decode(program: &Compiled, bytes: &[u8]) -> Result<Self, String> {
        check(bytes.len() <= 16 << 20, "Simulation index is too large")?;
        let index = Self::header(bytes)?;
        check(
            index.source_key == program.source_key
                && index.specification
                    == format!("{}.xrspec", crate::asset_id::digest(&program.specification)),
            "Recording belongs to a different graph",
        )?;
        check(
            index.signature == program.signature
                && !index.ticks.is_empty()
                && index.ticks.len() <= 65536
                && index.ticks.iter().all(|(&k, name)| {
                    k <= u32::MAX as u64
                        && name.len() <= 160
                        && name.ends_with(".xrstate")
                        && !name.starts_with('.')
                        && name
                            .bytes()
                            .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'_' | b'-' | b'.'))
                }),
            "Mismatched simulation program or invalid cache record",
        )?;
        for (&tick, commands) in &index.journal {
            check(
                tick <= u32::MAX as u64 && commands.len() <= 65536,
                "Invalid command log",
            )?;
            let mut inbox = 0usize;
            let mut jets = 0usize;
            for cmd in commands {
                match cmd {
                    Drive::Trigger(event) => {
                        inbox += 1;
                        check(
                            event.particle.tag[0] == u32::MAX && event.valid(program),
                            "Invalid replay trigger",
                        )?;
                    }
                    Drive::Puff(v) => {
                        jets += 1;
                        v.validate()?;
                        check(program.flow.is_some(), "No replay volume")?;
                    }
                    Drive::Data(d) => d.validate(program.grid(&d.name)?.1)?,
                    Drive::Set(k, v) => program.check_parameter(k, *v)?,
                    Drive::Colliders(s) => {
                        Scene::new(s.shapes.clone())?;
                    }
                    Drive::Vectors(k, v) => {
                        v.validate()?;
                        check(
                            program.fields.iter().any(|(name, _)| name == k),
                            "Invalid replay field",
                        )?;
                    }
                }
            }
            check(
                inbox <= program.event_capacity as usize && jets <= 32,
                "Replay inbox overflow",
            )?;
        }
        Ok(index)
    }
    pub fn frame(
        &self,
        program: &Compiled,
        tick: u64,
        load: impl FnOnce(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Option<Snapshot>, String> {
        check(
            program.signature == self.signature,
            "Stale simulation index",
        )?;
        let Some((&at, key)) = self.ticks.range(..=tick).next_back() else {
            return Ok(None);
        };
        let state = Snapshot::decode(program, &load(key)?)?;
        check(state.tick == at, "Simulation frame timestamp mismatch")?;
        Ok(Some(state))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Drive {
    Data(DataWrite),
    Set(String, V4),
    Trigger(Event),
    Puff(Injection),
    Colliders(Scene),
    Vectors(String, VectorField),
}
impl Drive {
    pub fn apply(&self, engine: &mut Instance) -> Result<(), String> {
        match self {
            Self::Data(d) => engine.write_data(d),
            Self::Set(k, v) => engine.parameter(k, *v),
            Self::Trigger(e) => {
                if engine.feed(*e) {
                    Ok(())
                } else {
                    Err("Invalid or overflowing event inbox".into())
                }
            }
            Self::Puff(v) => engine.inject(*v),
            Self::Colliders(s) => engine.scene(s.clone()),
            Self::Vectors(k, v) => engine.field(k, v.clone()),
        }
    }
}
