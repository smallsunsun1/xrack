use crate::{
    Color, InstanceTable3D, MeshAsset3D, Property, VecModel,
    scene3d::{
        MAIN_LAYER, MeshImportOptions, SceneModel, SceneMountPlacement, SceneNodeDefinition,
        model_nodes,
    },
};
use std::{
    cell::{OnceCell, RefCell},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{Arc, OnceLock, Weak as WorkerToken, mpsc},
    time::Duration,
};
use web_time::Instant;

type Import = fn(&Path, MeshImportOptions) -> Result<MeshAsset3D, String>;
static IMPORT: OnceLock<Import> = OnceLock::new();

/// Install the Rust scene importer for declarative loaders on this host.
#[doc(hidden)]
pub fn register_mesh_importer(import: Import) {
    let _ = IMPORT.set(import);
}

#[derive(Clone, PartialEq)]
struct Input {
    path: PathBuf,
    revision: i64,
    options: MeshImportOptions,
}

#[derive(Clone, Default, PartialEq)]
enum Output {
    #[default]
    Empty,
    Loading,
    Ready(Rc<LoadedAsset>),
    Failed(String),
}

struct LoadedAsset {
    asset: MeshAsset3D,
    scene: OnceCell<LoadedScene>,
}

impl PartialEq for LoadedAsset {
    fn eq(&self, other: &Self) -> bool {
        // Each completed request owns its own scene node identity.
        std::ptr::eq(self, other)
    }
}

struct LoadedScene {
    identity: VecModel<()>,
    prepared: RefCell<Option<(InstanceTable3D, SceneMountPlacement, Arc<SceneModel>)>>,
}

#[derive(Default)]
struct State {
    input: RefCell<Option<Input>>,
    job: RefCell<Option<Arc<()>>>,
    request_revision: Property<i64>,
    output: Property<Output>,
    instances: Property<InstanceTable3D>,
}

#[derive(Clone, Default)]
#[doc(hidden)]
pub struct MeshLoader3D(Rc<State>);

struct Pending {
    target: Weak<State>,
    token: WorkerToken<()>,
    result: mpsc::Receiver<Result<MeshAsset3D, String>>,
}

thread_local! {
    static PENDING: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
}

impl MeshLoader3D {
    pub fn configure(
        &self,
        declaration: &str,
        source: &str,
        active: bool,
        revision: i64,
        options: MeshImportOptions,
    ) {
        let input = (active && !source.is_empty()).then(|| Input {
            path: Path::new(declaration)
                .parent()
                .unwrap_or_else(|| Path::new(""))
                .join(source),
            revision,
            options,
        });
        if *self.0.input.borrow() == input {
            return;
        }
        self.0.job.take();
        self.0.input.replace(input.clone());
        let request_revision = input.as_ref().map_or(0, |request| request.revision);
        let output = match input {
            None => Output::Empty,
            Some(input) => match self.submit(input) {
                Ok(()) => Output::Loading,
                Err(error) => Output::Failed(error),
            },
        };
        self.0.output.set_if_changed(output);
        self.0.request_revision.set_if_changed(request_revision);
    }

    pub fn asset(&self) -> MeshAsset3D {
        match self.0.output.get(Output::default) {
            Output::Ready(loaded) => loaded.asset.clone(),
            _ => MeshAsset3D::default(),
        }
    }

    pub fn set_instance_table(&self, table: InstanceTable3D) {
        self.0
            .instances
            .set_if_changed_by(table, InstanceTable3D::same_scene_instances);
    }

    /// The prepared local scene of the completed import, ready to mount or render.
    pub fn scene_model(&self) -> Arc<SceneModel> {
        self.scene_model_placed(SceneMountPlacement::default())
    }

    /// Place this import in its parent scene using the loader's local settings.
    pub fn scene_model_placed(&self, placement: SceneMountPlacement) -> Arc<SceneModel> {
        let Output::Ready(loaded) = self.0.output.get(Output::default) else {
            return Arc::default();
        };
        let table = self.0.instances.get(InstanceTable3D::default);
        let scene = loaded.scene.get_or_init(|| LoadedScene {
            identity: vec![()].into(),
            prepared: RefCell::default(),
        });
        let mut prepared = scene.prepared.borrow_mut();
        if let Some((previous_table, previous_placement, model)) = prepared.as_ref()
            && previous_table.same_scene_instances(&table)
            && *previous_placement == placement
        {
            return model.clone();
        }
        let transform = placement.transform;
        let model = model_nodes(&scene.identity, |()| {
            SceneNodeDefinition {
                id: "asset".into(),
                mesh_asset: Some(&loaded.asset),
                position: [
                    transform.position.x,
                    transform.position.y,
                    transform.position.z,
                ],
                orientation: Some(transform.orientation),
                scale: [transform.scale.x, transform.scale.y, transform.scale.z],
                pivot: [transform.pivot.x, transform.pivot.y, transform.pivot.z],
                visible: placement.visible,
                opacity: placement.opacity,
                instance_table: table.clone(),
                instance_count_override: -1,
                color: Color(0xffffffff),
                layers: MAIN_LAYER,
                pickable: true,
                collidable: true,
                casts_shadow: true,
                receives_shadow: true,
                casts_reflections: true,
                receives_reflections: true,
                motion_vector_enabled: true,
                motion_vector_scale: 1.0,
                instancing_lod_range: [0.0, -1.0],
                instancing_lod_factor: -1.0,
                lod_bias: 1.0,
                camera_lod_bias: 1.0,
                ..SceneNodeDefinition::default()
            }
            .prepare(|_| None, true)
        });
        *prepared = Some((table, placement, model.clone()));
        model
    }

    pub fn bounds(&self) -> crate::Bounds3D {
        self.asset().bounds()
    }

    pub fn world_bounds(&self, placement: SceneMountPlacement) -> crate::Bounds3D {
        self.scene_model_placed(placement).bounds(Some(-1))
    }

    pub fn status(&self) -> String {
        match self.0.output.get(Output::default) {
            Output::Empty => "empty",
            Output::Loading => "loading",
            Output::Ready(_) => "ready",
            Output::Failed(_) => "error",
        }
        .into()
    }

    /// The revision of the input currently configured on this loader.
    pub fn request_revision(&self) -> i64 {
        self.0.request_revision.get(i64::default)
    }

    pub fn error(&self) -> String {
        match self.0.output.get(Output::default) {
            Output::Failed(error) => error,
            _ => String::new(),
        }
    }

    /// Keep the prepared asset across a layout reload. The next configuration
    /// still decides whether the source and options match.
    pub fn copy_completed(&self) -> Option<Self> {
        let input = self.0.input.borrow().clone()?;
        let output @ Output::Ready(_) = self.0.output.cached_value()? else {
            return None;
        };
        let copy = Self::default();
        copy.0.request_revision.set(input.revision);
        copy.0.input.replace(Some(input));
        copy.0.output.set(output);
        if let Some(instances) = self.0.instances.cached_value() {
            copy.0.instances.set(instances);
        }
        Some(copy)
    }

    fn submit(&self, input: Input) -> Result<(), String> {
        let import = *IMPORT
            .get()
            .ok_or("3D file importing is unavailable on this host")?;
        let token = Arc::new(());
        let weak = Arc::downgrade(&token);
        let worker_token = weak.clone();
        let (send, result) = mpsc::channel();
        super::worker::submit(move || {
            if worker_token.strong_count() != 0 {
                let value = import(&input.path, input.options);
                if worker_token.strong_count() != 0 {
                    let _ = send.send(value);
                }
            }
        })
        .map_err(|error| {
            match error {
                super::worker::SubmitError::Busy => "3D importer is busy",
                super::worker::SubmitError::Stopped => "3D importer has stopped",
            }
            .to_owned()
        })?;
        self.0.job.replace(Some(token));
        PENDING.with_borrow_mut(|pending| {
            pending.retain(|job| job.token.strong_count() != 0);
            pending.push(Pending {
                target: Rc::downgrade(&self.0),
                token: weak,
                result,
            });
        });
        Ok(())
    }
}

/// Deliver completed mesh imports and generated geometry on the UI thread.
#[doc(hidden)]
pub fn poll_mesh_loaders() {
    let completed = PENDING.with_borrow_mut(|pending| {
        let mut completed = Vec::new();
        pending.retain(|request| {
            let (Some(target), Some(token)) = (request.target.upgrade(), request.token.upgrade())
            else {
                return false;
            };
            let output = match request.result.try_recv() {
                Ok(Ok(asset)) => Output::Ready(Rc::new(LoadedAsset {
                    asset,
                    scene: OnceCell::new(),
                })),
                Ok(Err(error)) => Output::Failed(error),
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => Output::Failed("3D import stopped".into()),
            };
            completed.push((target, token, output));
            false
        });
        completed
    });
    for (target, token, output) in completed {
        if target
            .job
            .borrow()
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &token))
        {
            target.job.take();
            target.output.set_if_changed(output);
        }
    }
    super::geometry::poll_geometry_jobs();
}

#[doc(hidden)]
pub fn mesh_loader_deadline(now: Instant) -> Option<Instant> {
    let importing =
        PENDING.with_borrow(|pending| pending.iter().any(|job| job.token.strong_count() != 0));
    (importing || super::geometry::geometry_jobs_pending())
        .then_some(now + Duration::from_millis(25))
}
