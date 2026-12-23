//! Compact scene metadata stored in a Tiled string property. Object positions
//! remain ordinary points, so moving a child in Tiled creates an override.
use crate::{
    map::{Placement, WorldMap},
    terrain::Terrain,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::ComponentData;

mod layers;
pub use layers::DataLayer;
mod arrange;
pub use arrange::PlacementEdit;
mod assets;
pub use assets::ModelChanges;
mod library;
mod nested;
mod tiles;
pub use library::{MAX_PREFAB_BYTES, PrefabResolution};
mod overrides;
mod variant;
pub use overrides::{OverrideKey, PrefabOverride};
const KEY: &str = "xrack.scene.v1";

/// A per-model vertex reservation. Textures and shared voxel volumes have
/// separate device limits. Unsupported assets retain their native rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeometryBudget {
    pub kib: u32,
    pub voxel: bool,
}
impl GeometryBudget {
    pub const PRESETS: [u32; 4] = [16, 128, 1024, 8192];
}
/// Screen-space lighting is optional and belongs to the scene, so editor,
/// player and exported builds use the same sampling policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndirectLighting {
    #[default]
    Off,
    Balanced,
    High,
}
impl IndirectLighting {
    fn is_off(&self) -> bool {
        *self == Self::Off
    }
}
/// Bounds asynchronous detail reservations. Low resolution fallbacks and
/// shared model assets are independent of this pool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DetailBudget {
    Small,
    Medium,
    Large,
    #[default]
    Standard,
}
impl DetailBudget {
    pub fn kib(self) -> usize {
        match self {
            Self::Small => 512,
            Self::Medium => 4096,
            Self::Large => 16384,
            Self::Standard => 49152,
        }
    }
    fn is_default(&self) -> bool {
        *self == Self::Standard
    }
}
/// Shared by cooked scenery, terrain and vegetation. Omitted on older maps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamQuality {
    Economy,
    #[default]
    Balanced,
    High,
}
impl StreamQuality {
    pub fn radius(self) -> u8 {
        match self {
            Self::Economy => 1,
            Self::Balanced => 2,
            Self::High => 3,
        }
    }
    pub fn far_stride(self) -> usize {
        match self {
            Self::Economy => 8,
            Self::Balanced => 4,
            Self::High => 4,
        }
    }
    fn is_default(&self) -> bool {
        *self == Self::Balanced
    }
}
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    /// Last authored native defaults, keyed by the generator's stable identity.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) generated: BTreeMap<String, crate::map::GeneratedRecord>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gpu_models: BTreeMap<String, GeometryBudget>,
    #[serde(default, skip_serializing_if = "IndirectLighting::is_off")]
    pub indirect_light: IndirectLighting,
    #[serde(default, skip_serializing_if = "DetailBudget::is_default")]
    pub detail_budget: DetailBudget,
    #[serde(default, skip_serializing_if = "StreamQuality::is_default")]
    pub stream_quality: StreamQuality,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub material_calls: BTreeMap<u32, Vec<crate::graph::MaterialCall>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub motion_sets: BTreeMap<String, crate::graph::motion::MotionSet>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layers: BTreeMap<String, DataLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cinematic: Option<crate::view::cinematic::Cinematic>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) components: BTreeMap<u32, ComponentData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<Terrain>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tileset: Option<crate::atlas::TileSet>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tile_layers: Vec<crate::atlas::TileLayer>,
    #[cfg(not(target_arch = "wasm32"))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenery: Option<crate::partition::scenery::Index>,
    #[serde(default, skip_serializing_if = "crate::foliage::Foliage::is_empty")]
    pub foliage: crate::foliage::Foliage,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub foliage_meshes: BTreeMap<crate::foliage::Species, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub abilities: BTreeMap<String, crate::gameplay::Ability>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missions: Vec<crate::objectives::Mission>,
    #[serde(default)]
    prefabs: Vec<Prefab>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    prefab_sources: BTreeMap<String, library::Source>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) parents: BTreeMap<u32, u32>,
    #[serde(default)]
    instances: Vec<Instance>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Prefab {
    pub name: String,
    /// Map origin at capture. Root transforms inherit only the instance delta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) spatial_origin: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<usize>,
    parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    nested: Vec<nested::Child>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    links: Vec<(usize, usize)>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Part {
    /// Identity within the source document. Never resolved as a scene handle.
    #[serde(default)]
    source_id: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    references: Vec<(String, String, usize)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    components: ComponentData,
    kind: String,
    offset: [i64; 2],
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tile_root: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    translation: Option<InstanceOffset>,
    prefab: usize,
    origin: [u32; 2],
    members: Vec<u32>,
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}
fn relative(scene: &Scene, point: &Placement, origin: [u32; 2]) -> Part {
    Part {
        source_id: point.id,
        references: Vec::new(),
        components: scene.components.get(&point.id).cloned().unwrap_or_default(),
        kind: point.kind.clone(),
        offset: std::array::from_fn(|i| i64::from(point.at[i]) - i64::from(origin[i])),
    }
}
impl Part {
    fn link(&mut self, members: &[u32], registry: &xrack_ecs::Registry) -> io::Result<()> {
        let mut links = Vec::new();
        for (name, fields) in &self.components {
            if registry.version(name).is_none() {
                continue;
            }
            let values = registry
                .inspect_fields(name, Some(fields), None)
                .map_err(io::Error::other)?;
            for (path, p, value) in values.iter() {
                if p.kind == xrack_ecs::FieldKind::Entity
                    && fields.contains_key(path)
                    && let Ok(target) = value.parse::<u32>()
                    && let Some(slot) = members.iter().position(|&id| id == target)
                {
                    links.push((name.clone(), path.into(), slot));
                }
            }
        }
        self.references = links;
        Ok(())
    }
    fn resolved(&self, members: &[u32]) -> ComponentData {
        let mut data = self.components.clone();
        for (component, path, slot) in &self.references {
            if let Some(id) = members.get(*slot)
                && let Some(field) = data.get_mut(component).and_then(|d| d.get_mut(path))
            {
                *field = id.to_string();
            }
        }
        data
    }
}
fn absolute(origin: [u32; 2], delta: [i64; 2]) -> io::Result<[u32; 2]> {
    let add = |i: usize| {
        i64::from(origin[i])
            .checked_add(delta[i])
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| invalid("prefab outside map"))
    };
    Ok([add(0)?, add(1)?])
}
/// The instance frame is expressed in scene units, even for copies placed
/// using the 2D map. Moving or resizing the grid cannot move an instance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "[f64; 3]", into = "[f64; 3]")]
struct InstanceOffset([f64; 3]);
// Construction and deserialization both exclude NaNs.
impl Eq for InstanceOffset {}
impl TryFrom<[f64; 3]> for InstanceOffset {
    type Error = io::Error;
    fn try_from(value: [f64; 3]) -> io::Result<Self> {
        if !value.iter().all(|v| v.is_finite()) {
            return Err(invalid("Invalid instance translation"));
        }
        Ok(Self(value))
    }
}
impl From<InstanceOffset> for [f64; 3] {
    fn from(offset: InstanceOffset) -> Self {
        offset.0
    }
}
impl Instance {
    pub fn translation(&self) -> Option<[f64; 3]> {
        self.translation.map(|offset| offset.0)
    }
    fn shifted(&self, delta: [i64; 2], k: f64) -> io::Result<Option<InstanceOffset>> {
        self.translation()
            .map(|[x, y, z]| {
                InstanceOffset::try_from([x + delta[0] as f64 / k, y, z + delta[1] as f64 / k])
            })
            .transpose()
    }
    pub fn members(&self) -> &[u32] {
        &self.members
    }
    pub fn origin(&self) -> [u32; 2] {
        self.origin
    }
    pub fn prefab(&self) -> usize {
        self.prefab
    }
}
impl Prefab {
    pub fn is_scene_tile(&self) -> bool {
        !self.is_spatial() && self.links.len() + 1 == self.parts.len()
    }
    pub fn is_spatial(&self) -> bool {
        self.parts
            .first()
            .is_some_and(|p| p.components.contains_key(crate::scene::TRANSFORM))
    }
    /// Authored defaults on the first root, before instance overrides.
    pub fn root_components(&self) -> Option<&ComponentData> {
        self.parts.first().map(|part| &part.components)
    }
    pub fn nested_count(&self) -> usize {
        self.nested.len()
    }
    pub fn len(&self) -> usize {
        self.parts.len()
    }
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}
/// The per-field bound also applies to authored XRack source.
pub const MAX_COMPONENT_FIELD_BYTES: usize = 32 * 1024;
pub(crate) fn check_data(data: &ComponentData) -> io::Result<()> {
    if let Some(pose) = data.get(crate::scene::TRANSFORM) {
        crate::scene::SceneTransform::read(pose)?;
    }
    if data.len() > 64
        || data.iter().any(|(name, fields)| {
            name.trim().is_empty()
                || name.len() > 128
                || (fields.len() > 512
                    && (fields.len()
                        > match name.as_str() {
                            "MotionGraph" => crate::graph::motion::MAX_FIELDS,
                            // Two reflected transition options per shared wire.
                            // Preserve the existing node and edge budgets.
                            "DecisionGraph" | "MaterialGraph" => {
                                512 + 2 * xrack_ecs::MAX_LIST_ITEMS
                            }
                            _ => 512,
                        }
                        || fields.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>()
                            > 512 * 1024))
                || fields.iter().any(|(k, v)| {
                    k.trim().is_empty() || k.len() > 128 || v.len() > MAX_COMPONENT_FIELD_BYTES
                })
        })
    {
        return Err(invalid("invalid scene component data"));
    }
    Ok(())
}
impl Scene {
    /// The inherited record for a placement, including per-field defaults.
    pub fn inherited_components(&self, id: u32) -> Option<&ComponentData> {
        let group = self.parent(id)?;
        let slot = group.members.iter().position(|&member| member == id)?;
        self.prefabs
            .get(group.prefab)?
            .parts
            .get(slot)
            .map(|p| &p.components)
    }
    pub fn resolved_defaults(&self, id: u32) -> Option<ComponentData> {
        let Some(group) = self.parent(id) else {
            return self
                .generated
                .values()
                .find(|r| r.point.id == id)
                .map(|r| r.components.clone());
        };
        let slot = group.members.iter().position(|&m| m == id)?;
        Some(
            self.prefabs
                .get(group.prefab)?
                .parts
                .get(slot)?
                .resolved(&group.members),
        )
    }
    pub fn has_spatial_objects(&self) -> bool {
        self.components
            .values()
            .any(|d| d.contains_key(crate::scene::TRANSFORM))
    }
    /// All authored component sets, including inactive prefab definitions.
    pub fn component_sets(&self) -> impl Iterator<Item = &ComponentData> {
        self.components.values().chain(
            self.prefabs
                .iter()
                .flat_map(|p| p.parts.iter().map(|part| &part.components)),
        )
    }
    pub fn components(&self, id: u32) -> Option<&ComponentData> {
        self.components.get(&id)
    }
    pub(crate) fn without_actors(&self) -> Self {
        let mut scene = self.clone();
        scene.components.clear();
        scene.parents.clear();
        scene
    }
    // Used only while assembling a candidate. Validate the entire parent
    // graph at publication, after all concurrently added actors exist.
    pub(crate) fn stage_parent(&mut self, id: u32, parent: Option<u32>) {
        if let Some(parent) = parent {
            self.parents.insert(id, parent);
        } else {
            self.parents.remove(&id);
        }
    }
    pub(crate) fn assign(&mut self, id: u32, data: ComponentData) {
        if !data.contains_key("MaterialGraph") {
            self.material_calls.remove(&id);
        }
        if data.is_empty() {
            self.components.remove(&id);
        } else {
            self.components.insert(id, data);
        }
    }
    pub fn prefabs(&self) -> &[Prefab] {
        &self.prefabs
    }
    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }
    pub fn parent(&self, id: u32) -> Option<&Instance> {
        self.instances
            .iter()
            .find(|group| group.members.contains(&id))
    }
    pub fn overridden(&self, point: &Placement) -> bool {
        let Some(group) = self.parent(point.id) else {
            return false;
        };
        let Some(index) = group.members.iter().position(|&id| id == point.id) else {
            return false;
        };
        self.prefabs
            .get(group.prefab)
            .and_then(|prefab| prefab.parts.get(index))
            .is_some_and(|part| {
                let local = relative(self, point, group.origin);
                (!local.components.contains_key(crate::scene::TRANSFORM)
                    && local.offset != part.offset)
                    || local.kind != part.kind
                    || local.components != part.resolved(&group.members)
            })
    }
    pub fn detach(&mut self, id: u32) -> bool {
        let old = self.instances.len();
        if let Some(key) = self.parent(id).and_then(|g| g.tile_root) {
            for group in &mut self.instances {
                if group.tile_root == Some(key) {
                    group.tile_root = None;
                }
            }
        }
        self.instances.retain(|g| !g.members.contains(&id));
        old != self.instances.len()
    }
    pub(crate) fn validate(&self, map: &WorldMap) -> io::Result<()> {
        if self.gpu_models.len() > 128
            || self.gpu_models.iter().any(|(key, b)| {
                key.trim().is_empty()
                    || key.len() > 256
                    || !GeometryBudget::PRESETS.contains(&b.kib)
            })
        {
            return Err(invalid("invalid GPU model budget"));
        }
        if let Some(set) = &self.tileset {
            set.validate()?;
            if self.terrain.is_none() {
                return Err(invalid("Tile artwork requires a terrain grid"));
            }
        }
        if !self.tile_layers.is_empty() {
            let size = self
                .terrain
                .as_ref()
                .ok_or_else(|| invalid("Tile layers require terrain"))?
                .size();
            crate::atlas::validate_layers(&self.tile_layers, size)?;
        }
        self.validate_layers(map)?;
        if self.motion_sets.len() > 128 {
            return Err(invalid("Too many motion libraries"));
        }
        for (key, library) in &self.motion_sets {
            if key != &library.key {
                return Err(invalid("Motion library key mismatch"));
            }
            library.compile()?;
        }
        for (&id, calls) in &self.material_calls {
            if calls.len() > 64
                || !self
                    .components(id)
                    .is_some_and(|c| c.contains_key("MaterialGraph"))
                || calls.iter().any(|c| {
                    c.name.is_empty()
                        || c.name.len() > 144
                        || c.nodes.is_empty()
                        || c.nodes.len() > 64
                        || c.version == 0
                })
            {
                return Err(invalid("Invalid material function reference"));
            }
        }
        if let Some(film) = &self.cinematic {
            film.validate(|id| map.objects.iter().any(|p| p.id == id))?;
        }
        self.foliage
            .validate(map.extent().ok_or_else(|| invalid("invalid map size"))?)?;
        if self
            .foliage_meshes
            .values()
            .any(|key| key.trim().is_empty() || key.len() > 96)
        {
            return Err(invalid("invalid foliage asset key"));
        }
        if self.missions.len() > 64
            || self
                .missions
                .iter()
                .any(|m| m.target == 0 || m.objective.trim().is_empty() || m.objective.len() > 96)
        {
            return Err(invalid("invalid campaign objectives"));
        }
        if self.abilities.len() > 128
            || self
                .abilities
                .keys()
                .any(|s| s.trim().is_empty() || s.len() > 96)
        {
            return Err(invalid("invalid ability key"));
        }
        self.validate_sources()?;
        if self.prefabs.len() > 128 || self.instances.len() > 8192 {
            return Err(invalid("scene capacity exceeded"));
        }
        let extent = map.extent().ok_or_else(|| invalid("invalid map extent"))?;
        let mut expanded = Vec::<usize>::new();
        for (index, prefab) in self.prefabs.iter().enumerate() {
            if let Some(parent) = prefab.base
                && (parent >= index
                    || self.prefabs[parent].len() != prefab.len()
                    || self.prefabs[parent].links != prefab.links
                    || self.prefabs[parent].nested != prefab.nested)
            {
                return Err(invalid("invalid prefab variant parent"));
            }
            let mut size = prefab.len();
            for child in &prefab.nested {
                if child.parent >= prefab.len()
                    || child.prefab >= index
                    || self.prefabs[child.prefab].links.len() + 1
                        != self.prefabs[child.prefab].len()
                {
                    return Err(invalid("invalid nested prefab reference"));
                }
                size = size.saturating_add(expanded[child.prefab]);
            }
            if size > 8192 {
                return Err(invalid("nested prefab exceeds scene capacity"));
            }
            expanded.push(size);
            if prefab
                .links
                .iter()
                .any(|&(child, parent)| child >= prefab.len() || parent >= child)
                || prefab
                    .links
                    .iter()
                    .map(|p| p.0)
                    .collect::<BTreeSet<_>>()
                    .len()
                    != prefab.links.len()
            {
                return Err(invalid("prefab children must follow their parents"));
            }
            let mut source_ids = BTreeSet::new();
            if prefab
                .parts
                .iter()
                .any(|p| p.source_id != 0 && !source_ids.insert(p.source_id))
            {
                return Err(invalid("Duplicate prefab member identity"));
            }
            if prefab.is_empty()
                || prefab.len() > 256
                || prefab.name.trim().is_empty()
                || prefab.name.len() > 128
                || prefab.parts.iter().any(|p| {
                    p.references.iter().any(|(name, key, slot)| {
                        *slot >= prefab.len()
                            || !p.components.get(name).is_some_and(|f| f.contains_key(key))
                    }) || p.kind.trim().is_empty()
                        || p.kind.len() > 96
                        || (0..2).any(|i| p.offset[i].unsigned_abs() >= u64::from(extent[i]))
                })
            {
                return Err(invalid("invalid prefab definition"));
            }
        }
        let mut free: BTreeSet<_> = map.objects.iter().map(|p| p.id).collect();
        for (id, data) in &self.components {
            if !free.contains(id) {
                return Err(invalid("component references a missing point"));
            }
            check_data(data)?;
        }
        for part in self.prefabs.iter().flat_map(|p| &p.parts) {
            check_data(&part.components)?;
        }
        self.validate_links(&free)?;
        for group in &self.instances {
            if self
                .prefabs
                .get(group.prefab)
                .is_none_or(|p| p.len() != group.members.len())
                || (0..2).any(|i| group.origin[i] >= extent[i])
                || group.members.iter().any(|id| !free.remove(id))
            {
                return Err(invalid(
                    "invalid, missing or multiply parented prefab member",
                ));
            }
        }
        Ok(())
    }
    pub(crate) fn read(doc: &serde_json::Value) -> io::Result<Self> {
        let Some(props) = doc.get("properties") else {
            return Ok(Self::default());
        };
        let mut matches = props
            .as_array()
            .ok_or_else(|| invalid("invalid map properties"))?
            .iter()
            .filter(|p| p["name"] == KEY);
        let Some(row) = matches.next() else {
            return Ok(Self::default());
        };
        if matches.next().is_some() || row["type"] != "string" {
            return Err(invalid("invalid scene property"));
        }
        Ok(serde_json::from_str(
            row["value"]
                .as_str()
                .ok_or_else(|| invalid("invalid scene payload"))?,
        )?)
    }
    pub(crate) fn write(&self, doc: &mut serde_json::Value) -> io::Result<()> {
        if let Some(properties) = doc.get_mut("properties").and_then(|a| a.as_array_mut()) {
            properties.retain(|p| p["name"] != KEY);
        }
        // Settings can be authored before the first actor is placed. Keep
        // this check in sync with all present and future serialized fields.
        if self == &Self::default() {
            return Ok(());
        }
        if doc.get("properties").is_none() {
            doc["properties"] = serde_json::json!([]);
        }
        let props = doc["properties"]
            .as_array_mut()
            .ok_or_else(|| invalid("invalid map properties"))?;
        props.push(
            serde_json::json!({"name":KEY,"type":"string","value":serde_json::to_string(self)?}),
        );
        Ok(())
    }
}

impl WorldMap {
    /// Validate scene, native defaults and inactive prefab parts without
    /// allocating a second map or changing the authored document.
    pub fn validate_components(&self, registry: &xrack_ecs::Registry) -> io::Result<()> {
        for (&id, data) in &self.scene.components {
            registry
                .validate_data_detailed(data)
                .map_err(|e| invalid(&format!("object #{id}: {e}")))?;
        }
        for record in self.scene.generated.values() {
            registry
                .validate_data_detailed(&record.components)
                .map_err(|e| invalid(&format!("generated object #{}: {e}", record.point.id)))?;
        }
        for prefab in &self.scene.prefabs {
            for (i, part) in prefab.parts.iter().enumerate() {
                registry
                    .validate_data_detailed(&part.components)
                    .map_err(|e| invalid(&format!("prefab {} part {i}: {e}", prefab.name)))?;
            }
        }
        self.validate()
    }
    /// Check references in inactive templates as well as placed objects.
    pub fn validate_assets(
        &self,
        registry: &xrack_ecs::Registry,
        mut exists: impl FnMut(&str) -> bool,
    ) -> io::Result<()> {
        for layer in &self.scene.tile_layers {
            if !exists(&layer.image) {
                return Err(invalid(&format!(
                    "Missing tile layer image {}",
                    layer.image
                )));
            }
        }
        if let Some(set) = &self.scene.tileset
            && !exists(&set.image)
        {
            return Err(invalid(&format!("missing tileset image {}", set.image)));
        }
        for name in self.scene.gpu_models.keys() {
            if !exists(name) {
                return Err(invalid(&format!("missing GPU model {name}")));
            }
        }
        for (kind, key) in &self.scene.foliage_meshes {
            if !exists(key) {
                return Err(invalid(&format!("foliage {kind:?} · missing asset {key}")));
            }
        }
        let mut check = |data: &ComponentData, owner: &str| -> io::Result<()> {
            for (component, fields) in data {
                if registry.version(component).is_none() {
                    continue;
                }
                let inspected = registry
                    .inspect_fields(component, Some(fields), None)
                    .map_err(io::Error::other)?;
                for (path, p, key) in inspected.iter() {
                    if p.kind == xrack_ecs::FieldKind::Asset && !key.is_empty() && !exists(key) {
                        return Err(invalid(&format!(
                            "{owner} · {component}.{path} · missing asset {key}"
                        )));
                    }
                }
            }
            Ok(())
        };
        for (&id, data) in &self.scene.components {
            check(data, &format!("#{id}"))?;
        }
        for prefab in &self.scene.prefabs {
            for part in &prefab.parts {
                check(&part.components, &prefab.name)?;
            }
        }
        Ok(())
    }
    pub fn set_components(&mut self, id: u32, data: ComponentData) -> io::Result<()> {
        if !self.objects.iter().any(|o| o.id == id) {
            return Err(invalid("object not found"));
        }
        check_data(&data)?;
        let previous = self.scene.components(id);
        let spatial = data.get(crate::scene::TRANSFORM)
            != previous.and_then(|c| c.get(crate::scene::TRANSFORM))
            || (data.get("Motion") != previous.and_then(|c| c.get("Motion"))
                && self.scene.has_spatial_objects());
        if spatial {
            let old = self.scene.components(id).cloned().unwrap_or_default();
            self.scene.assign(id, data);
            if let Err(e) = self.sync_anchors() {
                self.scene.assign(id, old);
                return Err(e);
            }
        } else {
            self.scene.assign(id, data);
        }
        Ok(())
    }
    pub fn validate_references(&self, registry: &xrack_ecs::Registry) -> io::Result<()> {
        let ids: BTreeSet<_> = self.objects.iter().map(|o| o.id).collect();
        for (&id, components) in &self.scene.components {
            for (name, fields) in components {
                let inspected = registry
                    .inspect_fields(name, Some(fields), None)
                    .map_err(io::Error::other)?;
                for (path, property, value) in inspected.iter() {
                    if property.kind == xrack_ecs::FieldKind::Entity
                        && value != "0"
                        && !value
                            .parse::<u32>()
                            .is_ok_and(|target| ids.contains(&target))
                    {
                        return Err(invalid(&format!(
                            "#{id} · {name}.{path} · missing object #{value}"
                        )));
                    }
                }
            }
        }
        Ok(())
    }
    /// Snapshot the reflected runtime roster once. The source has already
    /// established the IDs. Never rescan the roster or solve the whole
    /// transform hierarchy after each captured object.
    pub fn capture_world_components(
        &self,
        registry: &xrack_ecs::Registry,
        world: &xrack_ecs::World,
        layer: &crate::map::ObjectLayer,
    ) -> io::Result<Self> {
        let mut snapshot = self.clone();
        let mut changed = false;
        for point in &self.objects {
            let entity = layer
                .entity(point.id)
                .ok_or_else(|| invalid("Missing runtime object"))?;
            let data = registry
                .capture_checked(world, entity)
                .map_err(io::Error::other)?;
            let original = self.scene.components(point.id);
            if original.map_or(data.is_empty(), |before| before == &data) {
                continue;
            }
            check_data(&data)?;
            changed |= [crate::scene::TRANSFORM, "Motion"]
                .iter()
                .any(|key| data.get(*key) != original.and_then(|d| d.get(*key)));
            snapshot.scene.assign(point.id, data);
        }
        if changed {
            snapshot.sync_anchors()?;
        }
        Ok(snapshot)
    }

    /// Decode into a fresh world, so a failed component decoder never
    /// replaces the live scene or mutates the editor's current document.
    pub fn instantiate_world(
        &self,
        registry: &xrack_ecs::Registry,
    ) -> io::Result<(xrack_ecs::World, crate::map::ObjectLayer)> {
        self.validate_references(registry)?;
        let mut w = xrack_ecs::World::new();
        let mut layer = crate::map::ObjectLayer::default();
        layer.sync(&mut w, self)?;
        for (&id, data) in &self.scene.components {
            let entity = layer
                .entity(id)
                .ok_or_else(|| invalid("unknown placement"))?;
            registry
                .apply(&mut w, entity, data)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        }
        if self.scene.has_spatial_objects() {
            let poses = self.scene_matrices(|_| 0.)?;
            for p in &self.objects {
                let entity = layer
                    .entity(p.id)
                    .ok_or_else(|| invalid("missing transform entity"))?;
                w.insert(entity, poses.local(p.id)?)
                    .map_err(|_| invalid("cannot install transform"))?;
            }
            crate::transform::TransformGraph::default().sync(&mut w, 0);
        }
        Ok((w, layer))
    }

    /// Capture a reusable definition and link the original selection.
    pub fn capture_prefab(&mut self, name: String, ids: &[u32]) -> io::Result<usize> {
        // A box selection follows object order. A user can parent an
        // existing object to a newer one, so emit ancestors first while
        // preserving already valid selection order and rejecting duplicates.
        if ids.is_empty() || ids.len() > 256 {
            return Err(invalid("invalid prefab selection size"));
        }
        let mut pending: BTreeSet<_> = ids.iter().copied().collect();
        if pending.len() != ids.len() {
            return Err(invalid("duplicate prefab member"));
        }
        let mut ordered = Vec::with_capacity(ids.len());
        for &id in ids {
            let mut chain = vec![];
            let mut at = id;
            while pending.remove(&at) {
                chain.push(at);
                let Some(parent) = self.scene.parent_id(at) else {
                    break;
                };
                at = parent;
            }
            ordered.extend(chain.into_iter().rev());
        }
        let ids = ordered.as_slice();
        let mut draft = self.clone();
        let by_id: BTreeMap<_, _> = draft.objects.iter().map(|o| (o.id, o)).collect();
        let points = ids
            .iter()
            .map(|id| {
                by_id
                    .get(id)
                    .copied()
                    .ok_or_else(|| invalid("missing object"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let origin = std::array::from_fn(|i| {
            (points.iter().map(|p| u64::from(p.at[i])).sum::<u64>() / points.len() as u64) as u32
        });
        let parts = points
            .into_iter()
            .map(|p| relative(&self.scene, p, origin))
            .collect();
        let prefab = draft.scene.prefabs.len();
        let links = ids
            .iter()
            .enumerate()
            .filter_map(|(i, &child)| {
                let parent = self.scene.parent_id(child)?;
                Some((i, ids.iter().position(|&v| v == parent)?))
            })
            .collect();
        draft.scene.prefabs.push(Prefab {
            name,
            spatial_origin: ids
                .iter()
                .any(|&id| {
                    self.scene
                        .components(id)
                        .is_some_and(|c| c.contains_key(crate::scene::TRANSFORM))
                })
                .then_some(origin),
            base: None,
            parts,
            links,
            nested: vec![],
        });
        draft.scene.instances.push(Instance {
            tile_root: None,
            translation: draft.scene.prefabs[prefab]
                .spatial_origin
                .map(|_| InstanceOffset([0.; 3])),
            prefab,
            origin,
            members: ids.to_vec(),
        });
        draft.validate()?;
        *self = draft;
        Ok(prefab)
    }
    pub fn capture_registered(
        &mut self,
        name: String,
        ids: &[u32],
        registry: &xrack_ecs::Registry,
    ) -> io::Result<usize> {
        let mut draft = self.clone();
        let index = draft.capture_prefab(name, ids)?;
        let members = &draft
            .scene
            .instances
            .last()
            .ok_or_else(|| invalid("missing instance"))?
            .members;
        for part in &mut draft.scene.prefabs[index].parts {
            part.link(members, registry)?;
        }
        *self = draft;
        Ok(index)
    }
    pub fn translate_group(&mut self, id: u32, delta: [i64; 2]) -> io::Result<()> {
        let mut draft = self.clone();
        let group = draft
            .scene
            .instances
            .iter_mut()
            .find(|g| g.members.contains(&id))
            .ok_or_else(|| invalid("no parent instance"))?;
        group.translation = group.shifted(delta, self.scene_units().2)?;
        group.origin = absolute(group.origin, delta)?;
        for p in &mut draft.objects {
            if group.members.contains(&p.id) {
                p.at = absolute(p.at, delta)?;
            }
        }
        draft.sync_anchors()?;
        draft.validate()?;
        *self = draft;
        Ok(())
    }
    /// Reset one entire instance, leaving all sibling overrides intact.
    pub fn reset_instance(&mut self, id: u32) -> io::Result<()> {
        self.validate()?;
        let group = self
            .scene
            .parent(id)
            .ok_or_else(|| invalid("no parent instance"))?;
        let mut draft = self.clone();
        for (&member, part) in group
            .members
            .iter()
            .zip(&self.scene.prefabs[group.prefab].parts)
        {
            let point = draft
                .get_mut(member)
                .ok_or_else(|| invalid("missing member"))?;
            if !part.components.contains_key(crate::scene::TRANSFORM) {
                point.at = absolute(group.origin, part.offset)?;
            }
            point.kind.clone_from(&part.kind);
            draft.scene.assign(member, part.resolved(&group.members));
        }
        draft.sync_anchors()?;
        draft.validate()?;
        *self = draft;
        Ok(())
    }
    /// Promote the selected instance to shared defaults. Only inherited
    /// fields in the other instances follow their corresponding defaults.
    pub fn apply_prefab(&mut self, id: u32) -> io::Result<()> {
        self.promote(id, None)
    }
    pub fn apply_registered(&mut self, id: u32, registry: &xrack_ecs::Registry) -> io::Result<()> {
        self.promote(id, Some(registry))
    }
    fn promote(&mut self, id: u32, registry: Option<&xrack_ecs::Registry>) -> io::Result<()> {
        self.validate()?;
        let group = self
            .scene
            .parent(id)
            .ok_or_else(|| invalid("no parent instance"))?;
        let index = group.prefab;
        let old = &self.scene.prefabs[index].parts;
        let points: BTreeMap<_, _> = self.objects.iter().map(|p| (p.id, p)).collect();
        let mut new = group
            .members
            .iter()
            .map(|key| {
                points
                    .get(key)
                    .map(|p| relative(&self.scene, p, group.origin))
                    .ok_or_else(|| invalid("missing prefab member"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        for (part, prev) in new.iter_mut().zip(old) {
            part.source_id = prev.source_id;
        }
        if let Some(registry) = registry {
            for part in &mut new {
                part.link(&group.members, registry)?;
            }
        } else if old.iter().any(|part| !part.references.is_empty()) {
            return Err(invalid("use apply_registered for linked entity references"));
        }
        self.replace_defaults(index, new)
    }
    fn replace_defaults(&mut self, index: usize, new: Vec<Part>) -> io::Result<()> {
        let changes = self.inherited_changes(index, new);
        let mut draft = self.clone();
        let mut targets: BTreeMap<_, _> = draft.objects.iter_mut().map(|p| (p.id, p)).collect();
        for instance in &self.scene.instances {
            let Some(new) = changes.get(&instance.prefab) else {
                continue;
            };
            let old = &self.scene.prefabs[instance.prefab].parts;
            for (i, member) in instance.members.iter().enumerate() {
                let point = targets
                    .get_mut(member)
                    .ok_or_else(|| invalid("missing member"))?;
                let local = relative(&self.scene, point, instance.origin);
                // Promote inherited fields only. Removing a component from
                // one copy is itself an override.
                let mut values = local.components;
                let previous = old[i].resolved(&instance.members);
                let promoted = new[i].resolved(&instance.members);
                variant::inherit_fields(&mut values, &previous, &promoted);
                draft.scene.assign(*member, values);
                let offset = std::array::from_fn(|axis| {
                    if local.offset[axis] == old[i].offset[axis] {
                        new[i].offset[axis]
                    } else {
                        local.offset[axis]
                    }
                });
                if !new[i].components.contains_key(crate::scene::TRANSFORM) {
                    point.at = absolute(instance.origin, offset)?;
                }
                if local.kind == old[i].kind {
                    point.kind.clone_from(&new[i].kind);
                }
            }
        }
        for (key, parts) in changes {
            draft.scene.prefabs[key].parts = parts;
        }
        draft.sync_anchors()?;
        draft.validate()?;
        *self = draft;
        Ok(())
    }
}

/// Scalar overrides are independent. A list whose structure changes is
/// inherited as a single unit if there are no local edits to that list.
fn merge_fields(
    fields: &mut xrack_ecs::Fields,
    defaults: &xrack_ecs::Fields,
    next: &xrack_ecs::Fields,
) {
    let mut protected = Vec::new();
    for key in defaults.keys().chain(next.keys()) {
        let Some(base) = key.strip_suffix(".len") else {
            continue;
        };
        if defaults.get(key) == next.get(key) && defaults.get(key) == fields.get(key) {
            continue;
        }
        let prefix = format!("{base}[");
        let inside = |name: &str| name == key || name.starts_with(&prefix);
        let overridden = fields
            .iter()
            .any(|(k, v)| inside(k) && defaults.get(k) != Some(v))
            || defaults
                .iter()
                .any(|(k, v)| inside(k) && fields.get(k) != Some(v));
        if overridden {
            protected.push((key, prefix));
        }
    }
    // Enum and optional selectors own all descendants. A local selector
    // change or a modified outgoing payload keeps that branch together.
    for key in defaults.keys().chain(next.keys()) {
        if defaults.get(key) == next.get(key) && defaults.get(key) == fields.get(key) {
            continue;
        }
        let prefix = format!("{key}.");
        if !defaults
            .keys()
            .chain(next.keys())
            .chain(fields.keys())
            .any(|k| k.starts_with(&prefix))
        {
            continue;
        }
        let inside = |name: &str| name == key || name.starts_with(&prefix);
        if fields
            .iter()
            .any(|(k, v)| inside(k) && defaults.get(k) != Some(v))
            || defaults
                .iter()
                .any(|(k, v)| inside(k) && fields.get(k) != Some(v))
        {
            protected.push((key, prefix));
        }
    }
    let locked = |k: &String| {
        protected
            .iter()
            .any(|(len, prefix)| *len == k || k.starts_with(prefix))
    };
    for (key, prior) in defaults {
        if !locked(key) && fields.get(key) == Some(prior) {
            if let Some(value) = next.get(key) {
                fields.insert(key.clone(), value.clone());
            } else {
                fields.remove(key);
            }
        }
    }
    for (key, value) in next {
        if !locked(key) && !defaults.contains_key(key) {
            fields.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
}

// Parent edges are independent of prefab membership. Points use world
// coordinates in Tiled, so reparenting always preserves their world pose.
impl Scene {
    pub fn parent_id(&self, id: u32) -> Option<u32> {
        self.parents.get(&id).copied()
    }
    pub(crate) fn unlink(&mut self, id: u32) {
        self.forget_layer_member(id);
        self.material_calls.remove(&id);
        self.components.remove(&id);
        self.parents.remove(&id);
        self.parents.retain(|_, parent| *parent != id);
    }
    fn validate_links(&self, ids: &BTreeSet<u32>) -> io::Result<()> {
        let mut done = BTreeSet::new();
        for &id in self.parents.keys() {
            let mut visiting = BTreeSet::new();
            let mut at = id;
            loop {
                if !ids.contains(&at) {
                    return Err(invalid("missing parent or child"));
                }
                if done.contains(&at) {
                    break;
                }
                if !visiting.insert(at) {
                    return Err(invalid("hierarchy cycle"));
                }
                let Some(parent) = self.parent_id(at) else {
                    break;
                };
                at = parent;
            }
            done.extend(visiting);
        }
        Ok(())
    }
}
impl WorldMap {
    pub fn reparent(&mut self, child: u32, parent: Option<u32>) -> io::Result<()> {
        if !self.objects.iter().any(|o| o.id == child) {
            return Err(invalid("missing child"));
        }
        let mut next = self.scene.clone();
        if let Some(parent) = parent {
            next.parents.insert(child, parent);
        } else {
            next.parents.remove(&child);
        }
        next.validate(self)?;
        if self.scene.parent_id(child) != parent && self.transform3d(child)?.is_some() {
            let local = self.relative_pose(child, self.world_pose(child)?, parent)?;
            let mut data = next.components(child).cloned().unwrap_or_default();
            data.insert(crate::scene::TRANSFORM.into(), local.fields()?);
            next.assign(child, data);
        }
        self.scene = next;
        Ok(())
    }
    /// Iterative preorder, stable even for very deep imported hierarchies.
    pub fn hierarchy(&self) -> Vec<(u32, usize)> {
        let mut children: BTreeMap<Option<u32>, Vec<u32>> = BTreeMap::new();
        for o in self.objects.iter().rev() {
            children
                .entry(self.scene.parent_id(o.id))
                .or_default()
                .push(o.id);
        }
        let mut stack = children
            .remove(&None)
            .unwrap_or_default()
            .into_iter()
            .map(|i| (i, 0))
            .collect::<Vec<_>>();
        let mut rows = Vec::with_capacity(self.objects.len());
        while let Some((id, depth)) = stack.pop() {
            rows.push((id, depth));
            if let Some(ids) = children.remove(&Some(id)) {
                stack.extend(ids.into_iter().map(|i| (i, depth + 1)));
            }
        }
        rows
    }
    pub fn move_subtree(&mut self, root: u32, delta: [i64; 2]) -> io::Result<()> {
        self.move_subtrees(&[root], delta)
    }
    /// A multi-selection may contain a root and one of its descendants.
    /// Walk the parent-first order once so a child never moves twice.
    pub fn move_subtrees(&mut self, roots: &[u32], delta: [i64; 2]) -> io::Result<()> {
        self.translate_roots(roots, delta).map(drop)
    }
    pub(crate) fn translate_roots(
        &mut self,
        roots: &[u32],
        delta: [i64; 2],
    ) -> io::Result<Translation> {
        self.validate()?;
        let mut ids: BTreeSet<u32> = roots.iter().copied().collect();
        let mut missing = ids.len();
        for (id, _) in self.hierarchy() {
            if ids.contains(&id) {
                missing -= 1;
            } else if self
                .scene
                .parent_id(id)
                .is_some_and(|parent| ids.contains(&parent))
            {
                ids.insert(id);
            }
        }
        if missing != 0 {
            return Err(invalid("missing root"));
        }
        let mut change = Translation::default();
        if delta == [0, 0] {
            return Ok(change);
        }
        for (index, o) in self.objects.iter().enumerate() {
            if ids.contains(&o.id) {
                change.points.push((index, absolute(o.at, delta)?));
            }
        }
        for (index, group) in self.scene.instances.iter().enumerate() {
            if group.members.iter().all(|id| ids.contains(id)) {
                change.origins.push((
                    index,
                    absolute(group.origin, delta)?,
                    group.shifted(delta, self.scene_units().2)?,
                ));
            }
        }
        if self.scene.has_spatial_objects() {
            change.spatial = self.spatial_moves(&ids, delta)?;
        }
        change.swap(self);
        if let Err(e) = self.validate() {
            change.swap(self);
            return Err(e);
        }
        Ok(change)
    }
}

/// Indices stay valid because intervening topology edits are always
/// undone first. Swapping the same slots supplies both undo and redo.
#[derive(Default)]
pub(crate) struct Translation {
    spatial: Vec<(u32, ComponentData)>,
    points: Vec<(usize, [u32; 2])>,
    origins: Vec<(usize, [u32; 2], Option<InstanceOffset>)>,
}
impl Translation {
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() && self.origins.is_empty()
    }
    pub fn swap(&mut self, map: &mut WorldMap) {
        for (id, data) in &mut self.spatial {
            if let Some(current) = map.scene.components.get_mut(id) {
                std::mem::swap(data, current);
            }
        }
        for (i, pos) in &mut self.points {
            std::mem::swap(pos, &mut map.objects[*i].at);
        }
        for (i, pos, offset) in &mut self.origins {
            std::mem::swap(offset, &mut map.scene.instances[*i].translation);
            std::mem::swap(pos, &mut map.scene.instances[*i].origin);
        }
    }
}

#[cfg(test)]
mod links {
    use crate::map::WorldMap;
    #[test]
    fn standalone_scene_settings_survive_tiled_round_trips() -> std::io::Result<()> {
        use super::{DetailBudget, GeometryBudget, IndirectLighting, StreamQuality};
        let blank = WorldMap::new([32, 20], [32, 32])?;
        let bytes = blank.to_tiled()?;
        let json: serde_json::Value = serde_json::from_slice(&bytes)?;
        assert!(json.get("properties").is_none());
        for i in 0..4 {
            let mut map = blank.clone();
            match i {
                0 => {
                    map.scene.gpu_models.insert(
                        "tile.obj".into(),
                        GeometryBudget {
                            kib: 128,
                            voxel: true,
                        },
                    );
                }
                1 => map.scene.indirect_light = IndirectLighting::High,
                2 => map.scene.detail_budget = DetailBudget::Small,
                _ => map.scene.stream_quality = StreamQuality::Economy,
            }
            assert_eq!(WorldMap::from_tiled(&map.to_tiled()?)?, map);
        }
        Ok(())
    }

    #[test]
    fn nested_subtrees_are_atomic_and_orphans_become_roots() -> std::io::Result<()> {
        let mut map = WorldMap::new([20, 20], [10, 10])?;
        let ids = (0..6)
            .map(|n| map.place("marker", [n * 12, 5]))
            .collect::<Result<Vec<_>, _>>()?;
        for pair in ids.windows(2) {
            map.reparent(pair[1], Some(pair[0]))?;
        }
        assert_eq!(map.hierarchy()[5], (ids[5], 5));
        let saved = map.clone();
        assert!(map.reparent(ids[0], Some(ids[5])).is_err());
        assert!(map.reparent(ids[1], Some(99)).is_err());
        assert!(map.move_subtree(ids[0], [150, 0]).is_err());
        assert_eq!(saved, map);
        map.move_subtree(ids[2], [3, 4])?;
        assert_eq!(map.objects[5].at, [63, 9]);
        assert_eq!(map.objects[1].at, [12, 5]);
        assert_eq!(map, WorldMap::from_tiled(&map.to_tiled()?)?);
        map.remove(ids[2]);
        assert!(map.scene.parent_id(ids[3]).is_none());
        map.validate()
    }
}

#[cfg(test)]
mod tests;
