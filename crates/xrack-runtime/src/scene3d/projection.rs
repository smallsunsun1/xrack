//! Reuse prepared 3D geometry and spatial queries throughout one program.
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::{Arc, Weak},
};

use crate::{
    Quaternion3D, RecordList, RotationTrack3D, Value, VecModel,
    scene3d::camera::{CameraMatrixCache, SceneCameraSettings},
    scene3d::hierarchy::{
        FragmentPlacementRow, RepeatProjectionCache, SceneAttachmentCache, SceneModel, SceneNode,
        SceneNodeDefinition, ScenePreparation, SceneRecordColumns, model_nodes,
        prepare_cached_model, prepare_record_scene, rest_mesh_objects,
    },
    scene3d::instance_table::{InstanceTable3D, InstanceTableRow},
    scene3d::mesh::animation::{AnimatedMesh, MeshAsset},
    scene3d::mesh::authored::SceneMeshInputs,
    scene3d::particles::bursts::{ParticleBurstDefinition, ParticleBurstSchedule},
    scene3d::particles::surface::{ParticleMeshSurface, ParticleSurfaceCache, SceneSurfaceTables},
    scene3d::particles::track::{ParticleEmissionAnimation, ParticleEmissionTrack},
    scene3d::{
        MAX_IMPORTED_VERTICES, Mesh3D, ParticleInstanceModel, ParticleModelSource,
        ParticlePointCloud, SceneObject, TextureAsset3D,
    },
};

const CAPACITY: usize = 6;
const MAX_PRELOAD_MESH_SOURCES: usize = 4096;

/// Resources and readiness for an explicit list of mesh keys.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SceneMeshPreload {
    pub model: Arc<SceneModel>,
    pub valid: bool,
}

struct MeshPreloadProjection {
    keys: Vec<String>,
    truncated: bool,
    meshes: SceneMeshPreload,
}

/// Invalidated by stable row key, even for edits through another handle.
/// Cache the authored node before assigning its current index or resolving
/// hierarchy edges. Inserts, sorting and removals still rebuild those edges.
type RowNodes = HashMap<crate::RowKey, Option<Box<SceneNode>>>;

#[derive(Clone)]
pub(crate) struct ProjectedRows {
    nodes: Rc<RefCell<RowNodes>>,
    _observer: Rc<crate::component::model::RowKeyObserver>,
    pub(super) hierarchy: Rc<RefCell<super::hierarchy::RetainedHierarchy>>,
}

impl ProjectedRows {
    fn new<T>(model: &VecModel<T>) -> Self {
        let nodes = Rc::new(RefCell::new(HashMap::new()));
        let dirty = nodes.clone();
        let hierarchy = Rc::new(RefCell::new(super::hierarchy::RetainedHierarchy::default()));
        let changes = hierarchy.clone();
        let observer: Rc<crate::component::model::RowKeyObserver> = Rc::new(move |key| {
            if dirty.borrow_mut().remove(&key).is_some() {
                changes.borrow_mut().invalidate(key);
            }
        });
        model.observe_row_keys(&observer);
        Self {
            nodes,
            _observer: observer,
            hierarchy,
        }
    }

    pub(super) fn remember(&self, scene: &Arc<SceneModel>) {
        let nodes = self.nodes.borrow();
        self.hierarchy
            .borrow_mut()
            .remember(scene, |key| nodes.get(&key)?.as_deref());
    }

    pub(super) fn project(
        &self,
        key: crate::RowKey,
        build: impl FnOnce() -> Option<SceneNode>,
    ) -> Option<SceneNode> {
        if let Some(node) = self.nodes.borrow().get(&key) {
            return node.as_deref().cloned();
        }
        let node = build();
        self.nodes
            .borrow_mut()
            .insert(key, node.clone().map(Box::new));
        node
    }
}

struct Projection {
    source: (u64, Option<u64>),
    revision: u64,
    schema: Box<str>,
    renderables: bool,
    preparation: ScenePreparation,
    mesh_inputs: SceneMeshInputs,
    scene: Arc<SceneModel>,
}

struct SceneCombination {
    inputs: [Weak<SceneModel>; 2],
    scene: Arc<SceneModel>,
}

/// Short-lived projections for a single compiled module or interpreted program.
///
/// Generated code uses one stable scene projector per record schema and one
/// immutable mesh resolver per cache. No model handles are kept alive here.
#[doc(hidden)]
#[derive(Default)]
pub struct SceneProjectionCache {
    projections: RefCell<VecDeque<Projection>>,
    combinations: RefCell<VecDeque<SceneCombination>>,
    attachments: RefCell<SceneAttachmentCache>,
    repeats: RepeatProjectionCache,
    camera_matrices: CameraMatrixCache,
    record_columns: SceneRecordColumns,
    instance_tables: ModelProjectionCache<InstanceTable3D>,
    rotation_tracks: ModelProjectionCache<RotationTrack3D>,
    emission_tracks: ModelProjectionCache<Option<ParticleEmissionTrack>>,
    particle_bursts: ModelProjectionCache<Option<ParticleBurstSchedule>>,
    animation_tracks: RefCell<VecDeque<AnimationTrackProjection>>,
    particle_surfaces: ParticleSurfaceCache,
    scene_surface_tables: OnceCell<Arc<SceneSurfaceTables>>,
    particle_models: RefCell<VecDeque<CachedParticleModel>>,
    preload_meshes: RefCell<VecDeque<MeshPreloadProjection>>,
}

#[derive(Default)]
struct ModelProjectionCache<V>(RefCell<VecDeque<CachedModelProjection<V>>>);

struct CachedModelProjection<V> {
    source: (u64, Option<u64>),
    revision: u64,
    value: V,
}

impl<V: Clone> ModelProjectionCache<V> {
    const fn new() -> Self {
        Self(RefCell::new(VecDeque::new()))
    }

    fn get<T>(&self, model: &VecModel<T>, project: impl FnOnce() -> V) -> V {
        if !model.is_shared() {
            return project();
        }
        let (_, revision) = model.contents_stamp();
        let source = model.row_cache_identity();
        {
            let mut cache = self.0.borrow_mut();
            if let Some(index) = cache
                .iter()
                .position(|entry| entry.source == source && entry.revision == revision)
                && let Some(entry) = cache.remove(index)
            {
                let value = entry.value.clone();
                cache.push_front(entry);
                return value;
            }
        }
        let value = project();
        let mut cache = self.0.borrow_mut();
        cache.retain(|entry| entry.source != source);
        cache.truncate(CAPACITY - 1);
        cache.push_front(CachedModelProjection {
            source,
            revision,
            value: value.clone(),
        });
        value
    }
}

struct AnimationTrackProjection {
    rig: Arc<AnimatedMesh>,
    settings: ParticleEmissionAnimation,
    track: Option<ParticleEmissionTrack>,
}

struct CachedParticleModel {
    key: ParticleModelKey,
    meshes: Option<Arc<[Mesh3D]>>,
}

enum ParticleModelKey {
    Asset(String),
    Scene(Arc<[SceneObject]>),
}

impl ParticleModelKey {
    fn matches(&self, source: &ParticleModelSource<'_>) -> bool {
        match (self, source) {
            (Self::Asset(key), ParticleModelSource::Asset(asset)) => key == asset,
            (Self::Scene(objects), ParticleModelSource::Scene(scene)) => {
                Arc::ptr_eq(objects, scene.objects())
                    || objects.as_ref() == scene.objects().as_ref()
            }
            _ => false,
        }
    }
}

impl SceneProjectionCache {
    pub const fn new() -> Self {
        Self {
            projections: RefCell::new(VecDeque::new()),
            combinations: RefCell::new(VecDeque::new()),
            attachments: RefCell::new(SceneAttachmentCache::new()),
            repeats: RepeatProjectionCache::new(),
            camera_matrices: CameraMatrixCache::new(),
            record_columns: SceneRecordColumns::new(),
            instance_tables: ModelProjectionCache::new(),
            rotation_tracks: ModelProjectionCache::new(),
            emission_tracks: ModelProjectionCache::new(),
            particle_bursts: ModelProjectionCache::new(),
            animation_tracks: RefCell::new(VecDeque::new()),
            particle_surfaces: ParticleSurfaceCache::new(),
            scene_surface_tables: OnceCell::new(),
            particle_models: RefCell::new(VecDeque::new()),
            preload_meshes: RefCell::new(VecDeque::new()),
        }
    }

    /// Prepare mesh resources without needing application scene rows.
    pub fn preload_meshes(
        &self,
        sources: &VecModel<String>,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> SceneMeshPreload {
        sources.contents_stamp();
        let (count, keys) = sources.inspect_rows(0, MAX_PRELOAD_MESH_SOURCES, String::clone);
        let truncated = count > keys.len();
        let mut cache = self.preload_meshes.borrow_mut();
        if let Some(index) = cache
            .iter()
            .position(|entry| entry.truncated == truncated && entry.keys == keys)
            && let Some(hit) = cache.remove(index)
        {
            let meshes = hit.meshes.clone();
            cache.push_front(hit);
            return meshes;
        }

        let valid = Cell::new(!truncated);
        let mut seen = std::collections::BTreeSet::new();
        let sources = keys
            .iter()
            .filter(|&key| !key.is_empty() && seen.insert(key.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        let model = model_nodes(&sources.into(), |key| {
            let node = SceneNodeDefinition {
                mesh: &key,
                scale: [1.0; 3],
                visible: true,
                opacity: 1.0,
                color: crate::Color(0xffffffff),
                layers: super::MAIN_LAYER,
                instance_count_override: -1,
                instancing_lod_range: [0.0, -1.0],
                instancing_lod_factor: -1.0,
                lod_bias: 1.0,
                camera_lod_bias: 1.0,
                ..SceneNodeDefinition::default()
            }
            .prepare(&imported, true);
            if node.is_none() {
                valid.set(false);
            }
            node
        });
        let meshes = SceneMeshPreload {
            model,
            valid: valid.get(),
        };
        cache.truncate(CAPACITY - 1);
        cache.push_front(MeshPreloadProjection {
            keys,
            truncated,
            meshes: meshes.clone(),
        });
        meshes
    }

    fn share_particle_surface_tables(&self, scene: &SceneModel) {
        scene
            .scene_particle_surfaces
            .share(self.scene_surface_tables.get_or_init(Default::default));
    }

    pub fn combine_scenes(
        &self,
        shared: &Arc<SceneModel>,
        local: &Arc<SceneModel>,
    ) -> Arc<SceneModel> {
        let mut combinations = self.combinations.borrow_mut();
        let index = combinations
            .iter()
            .position(|entry| {
                entry.inputs[0].as_ptr() == Arc::as_ptr(shared)
                    && entry.inputs[1].as_ptr() == Arc::as_ptr(local)
            })
            .or_else(|| {
                // Inline record lists can produce an equivalent local snapshot
                // with a fresh identity. Compare a stable input by identity first.
                combinations.iter().position(|entry| {
                    let (previous, current) = if entry.inputs[0].as_ptr() == Arc::as_ptr(shared) {
                        (&entry.inputs[1], local)
                    } else if entry.inputs[1].as_ptr() == Arc::as_ptr(local) {
                        (&entry.inputs[0], shared)
                    } else {
                        return false;
                    };
                    previous
                        .upgrade()
                        .is_some_and(|scene| scene == *current && scene.same_node_sources(current))
                })
            });
        if let Some(entry) = index.and_then(|index| combinations.remove(index)) {
            let scene = entry.scene.clone();
            combinations.push_front(entry);
            crate::update_profile::scene_projection(true);
            return scene;
        }
        let scene = SceneModel::combine(shared, local);
        self.share_particle_surface_tables(&scene);
        crate::update_profile::scene_projection(false);
        combinations.truncate(CAPACITY - 1);
        combinations.push_front(SceneCombination {
            inputs: [Arc::downgrade(shared), Arc::downgrade(local)],
            scene: scene.clone(),
        });
        scene
    }

    pub fn custom_camera(
        &self,
        rows: [[f64; 4]; 4],
        clip_space: &str,
    ) -> Option<SceneCameraSettings> {
        self.camera_matrices.get(rows, clip_space)
    }

    pub fn instance_table<T>(
        &self,
        model: &VecModel<T>,
        project: impl FnMut(&T) -> InstanceTableRow,
    ) -> InstanceTable3D {
        self.instance_tables
            .get(model, || InstanceTable3D::from_model(model, project))
    }

    pub fn record_instance_table(&self, model: &RecordList) -> InstanceTable3D {
        self.instance_table(model.model(), InstanceTableRow::from_record)
    }

    pub fn attach_scene(
        &self,
        base: &Arc<SceneModel>,
        parent: &str,
        child: &Arc<SceneModel>,
        key: &str,
        active: bool,
    ) -> Arc<SceneModel> {
        let scene = self
            .attachments
            .borrow_mut()
            .attach(base, parent, child, key, active);
        self.share_particle_surface_tables(&scene);
        scene
    }

    pub fn repeat_fragment_rows<T>(
        &self,
        fragment: &Arc<SceneModel>,
        rows: &VecModel<T>,
        project: impl for<'a> FnMut(&'a T) -> FragmentPlacementRow<'a>,
    ) -> Arc<SceneModel> {
        let scene = self.repeats.project(fragment, rows, project);
        self.share_particle_surface_tables(&scene);
        scene
    }

    pub fn repeat_record_rows(
        &self,
        fragment: &Arc<SceneModel>,
        rows: &RecordList,
    ) -> Arc<SceneModel> {
        self.repeat_fragment_rows(fragment, rows.model(), |row| {
            FragmentPlacementRow::from_record(row)
        })
    }

    pub fn rotation_track<T>(
        &self,
        model: &VecModel<T>,
        project: impl FnMut(&T) -> Option<(f64, Quaternion3D)>,
    ) -> RotationTrack3D {
        self.rotation_tracks
            .get(model, || RotationTrack3D::from_model(model, project))
    }

    pub fn record_rotation_track(&self, model: &RecordList) -> RotationTrack3D {
        self.rotation_track(model.model(), |row| {
            let (Value::Float(time), Value::Quaternion3D(orientation)) =
                (row.field("time")?, row.field("orientation")?)
            else {
                return None;
            };
            Some((*time, *orientation))
        })
    }

    pub fn particle_burst_schedule<T>(
        &self,
        rows: &VecModel<T>,
        project: impl FnMut(&T) -> Option<ParticleBurstDefinition>,
    ) -> Option<ParticleBurstSchedule> {
        self.particle_bursts
            .get(rows, || ParticleBurstSchedule::from_model(rows, project))
    }

    pub(crate) fn record_particle_bursts(
        &self,
        rows: &RecordList,
    ) -> Option<ParticleBurstSchedule> {
        self.particle_burst_schedule(rows.model(), ParticleBurstDefinition::from_record)
    }

    pub fn particle_emission_track<T>(
        &self,
        rows: &VecModel<T>,
        project: impl FnMut(&T) -> Option<(f64, crate::Point3D, Quaternion3D)>,
    ) -> Option<ParticleEmissionTrack> {
        self.emission_tracks
            .get(rows, || ParticleEmissionTrack::from_model(rows, project))
    }

    pub fn record_emission_track(&self, rows: &RecordList) -> Option<ParticleEmissionTrack> {
        self.particle_emission_track(rows.model(), |row| {
            let (Value::Float(time), Value::Point3D(position)) =
                (row.field("time")?, row.field("position")?)
            else {
                return None;
            };
            let rotation = match row.field("orientation") {
                Some(Value::Quaternion3D(value)) => *value,
                None => Quaternion3D::IDENTITY,
                _ => return None,
            };
            Some((*time, *position, rotation))
        })
    }

    pub fn particle_animation_track(
        &self,
        asset: &MeshAsset,
        settings: ParticleEmissionAnimation,
    ) -> Option<ParticleEmissionTrack> {
        let rig = asset.animated_primary()?;
        let mut tracks = self.animation_tracks.borrow_mut();
        if let Some(index) = tracks
            .iter()
            .position(|entry| Arc::ptr_eq(rig, &entry.rig) && entry.settings == settings)
            && let Some(entry) = tracks.remove(index)
        {
            let track = entry.track.clone();
            tracks.push_front(entry);
            return track;
        }
        let track = rig.emission_track(&settings);
        tracks.truncate(CAPACITY - 1);
        tracks.push_front(AnimationTrackProjection {
            rig: rig.clone(),
            settings,
            track: track.clone(),
        });
        track
    }

    pub fn particle_surface(
        &self,
        key: &str,
        scale: [f32; 3],
        imported: impl FnOnce(&str) -> Option<MeshAsset>,
    ) -> Option<Arc<ParticleMeshSurface>> {
        self.particle_surfaces.surface(key, scale, imported)
    }

    pub fn particle_points(
        &self,
        key: &str,
        scale: [f32; 3],
        shuffle: Option<u32>,
        imported: impl FnOnce(&str) -> Option<ParticlePointCloud>,
    ) -> Option<Arc<ParticleMeshSurface>> {
        self.particle_surfaces.points(key, scale, shuffle, imported)
    }

    pub fn particle_model(
        &self,
        source: ParticleModelSource<'_>,
        imported: impl FnOnce(&str) -> Option<MeshAsset>,
    ) -> Option<Arc<[Mesh3D]>> {
        {
            let mut models = self.particle_models.borrow_mut();
            if let Some(index) = models.iter().position(|entry| entry.key.matches(&source))
                && let Some(entry) = models.remove(index)
            {
                let meshes = entry.meshes.clone();
                models.push_front(entry);
                return meshes;
            }
        }
        let (key, meshes) = match source {
            ParticleModelSource::Asset(key) => {
                let meshes = MeshAsset::resolve(key, imported).and_then(|asset| {
                    let asset = asset.select_material_variant("");
                    if let MeshAsset::Static(mesh) = asset {
                        return Some(Arc::from([mesh]));
                    }
                    bake_particle_meshes(&rest_mesh_objects(&asset), |_, _| None)
                });
                (ParticleModelKey::Asset(key.into()), meshes)
            }
            ParticleModelSource::Scene(scene) => {
                let objects = scene.objects();
                let previous: Vec<_> = self
                    .particle_models
                    .borrow()
                    .iter()
                    .filter_map(|entry| {
                        let ParticleModelKey::Scene(source) = &entry.key else {
                            return None;
                        };
                        Some((source.clone(), entry.meshes.as_ref()?.clone()))
                    })
                    .collect();
                let meshes = bake_particle_meshes(objects, |index, object| {
                    previous.iter().find_map(|(source, baked)| {
                        (source.get(index)? == object).then(|| baked[index].clone())
                    })
                });
                (ParticleModelKey::Scene(objects.clone()), meshes)
            }
        };
        let mut models = self.particle_models.borrow_mut();
        models.truncate(CAPACITY - 1);
        models.push_front(CachedParticleModel {
            key,
            meshes: meshes.clone(),
        });
        meshes
    }

    pub fn particle_instance_models<T>(
        &self,
        model: &VecModel<T>,
        mut project: impl FnMut(&T) -> Option<(String, Arc<SceneModel>)>,
    ) -> Arc<[ParticleInstanceModel]> {
        let mut links = Vec::new();
        model.visit_row_data(super::hierarchy::MAX_NODES, |_, _, value| {
            if let Some((emitter, scene)) = project(value)
                && !emitter.is_empty()
                && let Some(meshes) =
                    self.particle_model(ParticleModelSource::Scene(&scene), |_| None)
            {
                links.push(ParticleInstanceModel { emitter, meshes });
            }
        });
        links.into()
    }

    pub fn record_particle_instance_models(
        &self,
        model: &RecordList,
    ) -> Arc<[ParticleInstanceModel]> {
        self.particle_instance_models(model.model(), |row| {
            let (Some(Value::String(emitter)), Some(Value::SceneObjects(scene))) =
                (row.field("emitter"), row.field("model"))
            else {
                return None;
            };
            Some((emitter.clone(), scene.clone()))
        })
    }

    pub fn model_nodes<T: Clone>(
        &self,
        model: VecModel<T>,
        schema: &str,
        project: impl Fn(T, &SceneMeshInputs) -> Option<SceneNode>,
    ) -> Arc<SceneModel> {
        self.project_nodes(model, schema, project, ScenePreparation::Geometry)
    }

    pub fn model_fragment<T: Clone>(
        &self,
        model: VecModel<T>,
        schema: &str,
        project: impl Fn(T, &SceneMeshInputs) -> Option<SceneNode>,
    ) -> Arc<SceneModel> {
        self.project_nodes(model, schema, project, ScenePreparation::Fragment)
    }

    pub fn model_mountable<T: Clone>(
        &self,
        model: VecModel<T>,
        schema: &str,
        project: impl Fn(T, &SceneMeshInputs) -> Option<SceneNode>,
    ) -> Arc<SceneModel> {
        self.project_nodes(model, schema, project, ScenePreparation::Mountable)
    }

    fn project_nodes<T: Clone>(
        &self,
        model: VecModel<T>,
        schema: &str,
        project: impl Fn(T, &SceneMeshInputs) -> Option<SceneNode>,
        preparation: ScenePreparation,
    ) -> Arc<SceneModel> {
        self.get(
            &model,
            schema,
            (true, preparation),
            |inputs, observe_rows| {
                prepare_cached_model(
                    inputs.rows.as_ref(),
                    &model,
                    |row| project(row, inputs),
                    true,
                    (observe_rows, preparation),
                )
            },
        )
    }

    pub fn model_cameras<T: Clone>(
        &self,
        model: VecModel<T>,
        schema: &str,
        project: impl Fn(T, &SceneMeshInputs) -> Option<SceneNode>,
    ) -> Arc<SceneModel> {
        self.get(
            &model,
            schema,
            (false, ScenePreparation::Geometry),
            |inputs, observe_rows| {
                prepare_cached_model(
                    inputs.rows.as_ref(),
                    &model,
                    |row| project(row, inputs),
                    false,
                    (observe_rows, ScenePreparation::Geometry),
                )
            },
        )
    }

    /// The interpreter passes its evaluated argument; other handles to a
    /// live record list keep its rows observable.
    pub fn record_objects(
        &self,
        model: &RecordList,
        imported: impl Fn(&str) -> Option<MeshAsset>,
        assets: (
            impl Fn(&str) -> Option<TextureAsset3D>,
            impl Fn(&str) -> Option<Arc<str>>,
            impl Fn(&str) -> Option<Arc<super::EnvironmentProbe>>,
        ),
        text_fonts: super::SceneTextFonts<'_>,
        retain_fragment: bool,
    ) -> Arc<SceneModel> {
        let preparation = if retain_fragment {
            ScenePreparation::Fragment
        } else {
            ScenePreparation::Geometry
        };
        self.record_objects_as(model, imported, assets, text_fonts, preparation)
    }

    pub fn record_objects_as(
        &self,
        model: &RecordList,
        imported: impl Fn(&str) -> Option<MeshAsset>,
        assets: (
            impl Fn(&str) -> Option<TextureAsset3D>,
            impl Fn(&str) -> Option<Arc<str>>,
            impl Fn(&str) -> Option<Arc<super::EnvironmentProbe>>,
        ),
        text_fonts: super::SceneTextFonts<'_>,
        preparation: ScenePreparation,
    ) -> Arc<SceneModel> {
        self.get(
            model.model(),
            model.name(),
            (true, preparation),
            |inputs, observe_rows| {
                prepare_record_scene(
                    model,
                    imported,
                    assets,
                    (true, observe_rows, preparation),
                    inputs,
                    (&self.camera_matrices, &self.record_columns),
                    text_fonts,
                )
            },
        )
    }

    pub fn record_cameras(
        &self,
        model: &RecordList,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> Arc<SceneModel> {
        self.get(
            model.model(),
            model.name(),
            (false, ScenePreparation::Geometry),
            |inputs, observe_rows| {
                prepare_record_scene(
                    model,
                    imported,
                    (|_| None, |_| None, |_| None),
                    (false, observe_rows, ScenePreparation::Geometry),
                    inputs,
                    (&self.camera_matrices, &self.record_columns),
                    Default::default(),
                )
            },
        )
    }

    fn get<T>(
        &self,
        model: &VecModel<T>,
        schema: &str,
        (renderables, preparation): (bool, ScenePreparation),
        build: impl FnOnce(&SceneMeshInputs, bool) -> Arc<SceneModel>,
    ) -> Arc<SceneModel> {
        if !model.is_shared() {
            crate::update_profile::scene_projection(false);
            // Its dependency signals would be dropped with the evaluated
            // argument, immediately invalidating the prepared scene.
            let scene = build(&SceneMeshInputs::transient(), false);
            if renderables {
                self.share_particle_surface_tables(&scene);
            }
            return scene;
        }
        // Register the model dependency even when this binding gets a cache
        // hit prepared earlier by a different binding or a ray query.
        let (_, revision) = model.contents_stamp();
        let source = model.row_cache_identity();
        {
            let mut projections = self.projections.borrow_mut();
            let existing = projections.iter().position(|projection| {
                projection.source == source
                    && projection.revision == revision
                    && projection.schema.as_ref() == schema
                    && (projection.renderables || !renderables)
                    && (projection.preparation == preparation
                        || (preparation == ScenePreparation::Geometry
                            && projection.preparation == ScenePreparation::Mountable))
                    && projection.mesh_inputs.current()
            });
            if let Some(projection) = existing.and_then(|index| projections.remove(index)) {
                let scene = projection.scene.clone();
                projections.push_front(projection);
                crate::update_profile::scene_projection(true);
                return scene;
            }
        }
        crate::update_profile::scene_projection(false);
        let mut mesh_inputs = SceneMeshInputs::default();
        // SceneNode owns substantial authoring state. Bound the second copy
        // across the six cached projections, even for very large models.
        if source.1.is_none() && model.len() <= 16_384 {
            // Release the cache's reference before looking for an exclusive
            // snapshot. Live views and outstanding queries keep their own Arc.
            let mut projections = self.projections.borrow_mut();
            let rows = projections
                .iter()
                .position(|old| {
                    old.source == source
                        && old.schema.as_ref() == schema
                        && old.renderables == renderables
                        && old.preparation == preparation
                })
                .and_then(|index| projections.remove(index)?.mesh_inputs.rows);
            mesh_inputs.rows = Some(rows.unwrap_or_else(|| ProjectedRows::new(model)));
        }
        let scene = build(&mesh_inputs, true);
        mesh_inputs.finish_rows();
        if renderables {
            self.share_particle_surface_tables(&scene);
        }
        if model.edit_stamp().1 == revision {
            let mut projections = self.projections.borrow_mut();
            // A complete scene can serve camera-only queries as well.
            projections.retain(|projection| {
                projection.source != source
                    || projection.schema.as_ref() != schema
                    || (projection.preparation != preparation
                        && !(preparation == ScenePreparation::Mountable
                            && projection.preparation == ScenePreparation::Geometry))
                    || (projection.revision == revision && projection.renderables && !renderables)
            });
            projections.truncate(CAPACITY - 1);
            projections.push_front(Projection {
                source,
                revision,
                schema: schema.into(),
                renderables,
                preparation,
                mesh_inputs,
                scene: scene.clone(),
            });
        }
        scene
    }
}

fn bake_particle_meshes(
    objects: &[SceneObject],
    reuse: impl Fn(usize, &SceneObject) -> Option<Mesh3D>,
) -> Option<Arc<[Mesh3D]>> {
    if objects.is_empty()
        || objects
            .iter()
            .map(|object| object.mesh.vertices().len())
            .sum::<usize>()
            > MAX_IMPORTED_VERTICES
    {
        return None;
    }
    objects
        .iter()
        .enumerate()
        .map(|(index, object)| reuse(index, object).or_else(|| object.particle_prototype()))
        .collect()
}

#[cfg(test)]
mod temporary_inputs {
    use super::*;
    use crate::Property;

    #[test]
    fn shared_scene_only_projects_changed_keys_and_rechecks_nested_models() {
        let cache = SceneProjectionCache::default();
        let model = VecModel::from(vec![1_i64, 2, 3]);
        let calls = RefCell::new(Vec::new());
        let evaluate = || {
            cache.model_nodes(model.clone(), "Rows", |row, _| {
                calls.borrow_mut().push(row);
                None
            });
            calls.take()
        };
        assert_eq!(evaluate(), [1, 2, 3]);
        assert!(evaluate().is_empty());
        assert!(model.set_row(1, 20));
        assert_eq!(evaluate(), [20]);
        assert!(model.insert(1, 10));
        assert_eq!(evaluate(), [10]);
        assert_eq!(model.remove(0), Some(1));
        assert!(evaluate().is_empty());
        let nested = VecModel::from(vec![1_i64]);
        let read_nested = || {
            cache.model_nodes(model.clone(), "Nested", |row, inputs| {
                inputs.remember(&nested);
                calls.borrow_mut().push(row);
                None
            });
            calls.take()
        };
        assert_eq!(read_nested(), [10, 20, 3]);
        nested.push(2);
        assert_eq!(read_nested(), [10, 20, 3]);
    }

    #[test]
    fn inline_scene_observes_nested_edits_but_not_temporary_list_destruction() {
        let cache = SceneProjectionCache::default();
        let binding = Property::default();
        let nested = VecModel::from(vec![1_i64]);
        let read = || {
            binding.get(|| {
                let sum = Cell::new(0);
                cache.model_mountable(
                    VecModel::from(vec![nested.clone(), VecModel::<i64>::default()]),
                    "Inline",
                    |values, inputs| {
                        inputs.remember(&values);
                        sum.set(sum.get() + values.snapshot_untracked().iter().sum::<i64>());
                        None
                    },
                );
                sum.get()
            })
        };
        assert_eq!(read(), 1);
        assert!(!binding.is_dirty());
        assert_eq!(binding.get(|| panic!("rebuilding a clean scene")), 1);
        nested.push(3);
        assert!(binding.is_dirty());
        assert_eq!(read(), 4);
        assert!(nested.set_row(0, 5));
        assert_eq!(read(), 8);
        assert!(!binding.is_dirty());
    }
}
