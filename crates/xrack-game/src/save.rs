//! Versioned checkpoints for map-backed games. No allocator handles appear
//! on disk. The host recreates systems and host-local physics bindings.
use crate::{
    FixedTime,
    map::{ObjectLayer, WorldMap},
    physics::Velocity,
    transform::LocalTransform,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};
use xrack_ecs::{ComponentData, Inspection, Reflect, Registry, Resource, World};
use xrack_runtime::scene3d::{Transform3D, Vector3D};

const FORMAT: u32 = 2;
pub const MAX_SAVE_BYTES: usize = 16 * 1024 * 1024;
fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    id: u32,
    components: ComponentData,
    pose: Option<[u64; 12]>,
    velocity: Option<[u64; 6]>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneSave {
    version: u32,
    tick: u64,
    step_ns: u64,
    source: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layout: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "ComponentData::is_empty")]
    resources: ComponentData,
    rows: Vec<State>,
}
pub struct RestoredScene {
    pub map: WorldMap,
    pub world: World,
    pub layer: ObjectLayer,
    pub time: FixedTime,
    pub resources: ComponentData,
}
fn numbers<const N: usize>(bits: [u64; N]) -> io::Result<[f64; N]> {
    let values = bits.map(f64::from_bits);
    if !values.iter().all(|x| x.is_finite()) {
        return Err(invalid("nonfinite saved transform or velocity"));
    }
    Ok(values)
}
impl SceneSave {
    /// The source document identifies the authored level. Runtime changes
    /// belong to rows, so a save cannot silently replace an edited level.
    pub fn capture(
        map: &WorldMap,
        layer: &ObjectLayer,
        world: &World,
        registry: &Registry,
        time: FixedTime,
    ) -> io::Result<Self> {
        let step_ns =
            u64::try_from(time.delta.as_nanos()).map_err(|_| invalid("invalid time step"))?;
        let mut rows = Vec::with_capacity(map.objects.len());
        for object in &map.objects {
            let entity = layer
                .entity(object.id)
                .ok_or_else(|| invalid("unmapped scene object"))?;
            if world.get::<crate::map::Placement>(entity) != Some(object)
                || world.parent(entity)
                    != map
                        .scene
                        .parent_id(object.id)
                        .and_then(|id| layer.entity(id))
            {
                return Err(invalid(
                    "checkpoint requires matching object layout and hierarchy",
                ));
            }
            let components = registry
                .capture_checked(world, entity)
                .map_err(io::Error::other)?;
            let pose = world
                .get::<LocalTransform>(entity)
                .map(|p| p.0.coefficients().map(f64::to_bits));
            let velocity = world.get::<Velocity>(entity).map(|v| {
                [
                    v.linear.x,
                    v.linear.y,
                    v.linear.z,
                    v.angular.x,
                    v.angular.y,
                    v.angular.z,
                ]
                .map(f64::to_bits)
            });
            rows.push(State {
                id: object.id,
                components,
                pose,
                velocity,
            });
        }
        let source = serde_json::from_slice(&map.to_tiled()?)?;
        let save = Self {
            version: FORMAT,
            tick: time.tick,
            step_ns,
            source,
            layout: None,
            resources: ComponentData::new(),
            rows,
        };
        save.validate(map)?;
        Ok(save)
    }
    /// Capture the runtime roster separately from the immutable authored source.
    pub fn capture_live(
        authored: &WorldMap,
        live: &WorldMap,
        layer: &ObjectLayer,
        world: &World,
        registry: &Registry,
        time: FixedTime,
    ) -> io::Result<Self> {
        if live.tiles != authored.tiles || live.tile_size != authored.tile_size {
            return Err(invalid("runtime level dimensions differ"));
        }
        let mut save = Self::capture(live, layer, world, registry, time)?;
        save.layout = Some(std::mem::replace(
            &mut save.source,
            serde_json::from_slice(&authored.to_tiled()?)?,
        ));
        Ok(save)
    }
    pub fn capture_resource<T: Resource + Reflect + Default>(
        &mut self,
        world: &World,
        key: &str,
    ) -> io::Result<()> {
        if key.trim().is_empty() || self.resources.contains_key(key) {
            return Err(invalid("missing or duplicate resource key"));
        }
        let value = world
            .resource::<T>()
            .ok_or_else(|| invalid("resource absent"))?;
        let record = Inspection::collect(value).stored;
        T::from_fields(&record).map_err(io::Error::other)?;
        self.resources.insert(key.into(), record);
        Ok(())
    }
    fn validate(&self, map: &WorldMap) -> io::Result<()> {
        if !(1..=FORMAT).contains(&self.version) || self.step_ns == 0 || self.tick == u64::MAX {
            return Err(invalid("unsupported checkpoint header"));
        }
        if self.rows.len() != map.objects.len() {
            return Err(invalid("checkpoint object count mismatch"));
        }
        let mut ids: BTreeSet<_> = map.objects.iter().map(|p| p.id).collect();
        for row in &self.rows {
            if !ids.remove(&row.id) {
                return Err(invalid("duplicate or missing object ID"));
            }
            if let Some(bits) = row.pose {
                numbers(bits)?;
            }
            if let Some(bits) = row.velocity {
                numbers(bits)?;
            }
        }
        Ok(())
    }
    /// Rebuild in private. Only publish the result once the game's own
    /// checks and host reconstruction have also succeeded.
    /// Runtime placements with their original authoring defaults. Loading
    /// component rows into a World must not change a later layout checkpoint.
    pub fn captured_layout(&self) -> io::Result<Option<WorldMap>> {
        self.layout
            .as_ref()
            .map(|layout| WorldMap::from_tiled(&serde_json::to_vec(layout)?))
            .transpose()
    }
    pub fn restore(&self, expected: &WorldMap, registry: &Registry) -> io::Result<RestoredScene> {
        let mut authored = WorldMap::from_tiled(&serde_json::to_vec(&self.source)?)?;
        authored.upgrade_components(registry)?;
        if authored != *expected {
            return Err(invalid("checkpoint belongs to a different scene revision"));
        }
        let mut map = if let Some(map) = self.captured_layout()? {
            if map.tiles != expected.tiles || map.tile_size != expected.tile_size {
                return Err(invalid("invalid runtime layout dimensions"));
            }
            map
        } else {
            expected.clone()
        };
        self.validate(&map)?;
        for row in &self.rows {
            map.set_components(row.id, row.components.clone())?;
        }
        map.upgrade_components(registry)?;
        let (mut world, layer) = map.instantiate_world(registry)?;
        for row in &self.rows {
            let id = layer
                .entity(row.id)
                .ok_or_else(|| invalid("missing restored entity"))?;
            if let Some(bits) = row.pose {
                let pose = LocalTransform(Transform3D::from_coefficients(numbers(bits)?));
                world
                    .insert(id, pose)
                    .map_err(|_| invalid("invalid transform owner"))?;
            }
            if let Some(bits) = row.velocity {
                let [x, y, z, rx, ry, rz] = numbers(bits)?;
                world
                    .insert(
                        id,
                        Velocity {
                            linear: Vector3D::new(x, y, z),
                            angular: Vector3D::new(rx, ry, rz),
                        },
                    )
                    .map_err(|_| invalid("invalid velocity owner"))?;
            }
        }
        let time = FixedTime {
            tick: self.tick,
            delta: std::time::Duration::from_nanos(self.step_ns),
        };
        world.insert_resource(time);
        Ok(RestoredScene {
            map,
            world,
            layer,
            time,
            resources: self.resources.clone(),
        })
    }
    /// Digest of every serialized component, roster, registered resource and
    /// simulation clock. This is diagnostic equality, not peer authentication.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn state_digest(&self) -> io::Result<[u8; 32]> {
        use sha2::{Digest, Sha256};
        Ok(Sha256::digest(self.encode()?).into())
    }
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > MAX_SAVE_BYTES {
            return Err(invalid("checkpoint too large"));
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_SAVE_BYTES {
            return Err(invalid("checkpoint too large"));
        }
        let save: Self = serde_json::from_slice(bytes)?;
        if !(1..=FORMAT).contains(&save.version)
            || save.version == 1 && (save.layout.is_some() || !save.resources.is_empty())
        {
            return Err(invalid("unsupported checkpoint version"));
        }
        Ok(save)
    }
    pub fn read(path: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_SAVE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        Self::decode(&bytes)
    }
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let bytes = self.encode()?;
        if path.try_exists()? && Self::read(path)?.source != self.source {
            return Err(invalid("refusing to overwrite another level's checkpoint"));
        }
        atomic_write(path, &bytes)
    }
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("xrsave.{}.tmp", std::process::id()));
    let mut out = File::create_new(&tmp)?;
    let result = (|| {
        out.write_all(bytes)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

impl RestoredScene {
    pub fn restore_resource<T: Resource + Reflect + Default>(
        &mut self,
        key: &str,
    ) -> io::Result<bool> {
        let Some(record) = self.resources.get(key) else {
            return Ok(false);
        };
        let value = T::from_fields(record).map_err(io::Error::other)?;
        self.world.insert_resource(value);
        Ok(true)
    }
}
