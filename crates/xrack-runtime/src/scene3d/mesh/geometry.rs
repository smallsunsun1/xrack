//! Shared preparation and background jobs for extruded outlines.

mod jobs;

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use super::{
    authored::SceneMeshInputs,
    extrusion::{FilledOutline, extrude_fill},
    path::PathOutline,
    text::TextOutline,
};
use crate::scene3d::Mesh3D;
pub(super) use jobs::{GeometryRequest, geometry_jobs_pending, poll_geometry_jobs};

const CACHE_VERTICES: usize = 360_000;
const CACHE_ENTRIES: usize = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GeometryStatus {
    #[default]
    Empty,
    Loading,
    Ready,
    Error(&'static str),
}

impl GeometryStatus {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Loading => "loading",
            Self::Ready => "ready",
            Self::Error(_) => "error",
        }
    }

    pub(crate) fn error(self) -> &'static str {
        match self {
            Self::Error(error) => error,
            _ => "",
        }
    }
}

#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreparedGeometry {
    pub(crate) mesh: Option<Mesh3D>,
    pub(crate) status: GeometryStatus,
}

impl PreparedGeometry {
    fn loading() -> Self {
        Self {
            status: GeometryStatus::Loading,
            mesh: None,
        }
    }

    fn error(error: &'static str) -> Self {
        Self {
            status: GeometryStatus::Error(error),
            mesh: None,
        }
    }

    fn ready(mesh: Mesh3D) -> Self {
        Self {
            status: GeometryStatus::Ready,
            mesh: Some(mesh),
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum OutlineSource {
    Text(TextOutline),
    Path(PathOutline),
}

impl OutlineSource {
    fn fill(&self) -> Result<Arc<FilledOutline>, &'static str> {
        type Entry = (OutlineSource, Arc<FilledOutline>);
        static OUTLINES: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
        if let Ok(mut cache) = OUTLINES.lock()
            && let Some(index) = cache.iter().position(|(source, _)| source == self)
            && let Some(entry) = cache.remove(index)
        {
            let fill = entry.1.clone();
            cache.push_front(entry);
            return Ok(fill);
        }
        let filled = Arc::new(match self {
            Self::Text(text) => text
                .fill()
                .ok_or("Text did not produce a usable outline mesh")?,
            Self::Path(path) => path.fill()?,
        });
        if let Ok(mut cache) = OUTLINES.lock() {
            cache.truncate(7);
            cache.push_front((self.clone(), filled.clone()));
        }
        Ok(filled)
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct GeometryRecipe {
    pub source: OutlineSource,
    pub scale: f32,
    pub depth: f32,
}

#[derive(Default)]
pub(in crate::scene3d) struct GeometryCache<Key, const VERTICES: usize> {
    entries: VecDeque<(Key, Mesh3D)>,
    vertices: usize,
}

impl<Key: PartialEq, const VERTICES: usize> GeometryCache<Key, VERTICES> {
    pub(in crate::scene3d) const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            vertices: 0,
        }
    }

    pub(in crate::scene3d) fn get(&mut self, recipe: &Key) -> Option<Mesh3D> {
        let index = self.entries.iter().position(|entry| &entry.0 == recipe)?;
        let entry = self.entries.remove(index)?;
        let mesh = entry.1.clone();
        self.entries.push_front(entry);
        Some(mesh)
    }

    pub(in crate::scene3d) fn insert(&mut self, recipe: Key, mesh: Mesh3D) {
        let vertices = mesh.vertices().len();
        while self.entries.len() >= CACHE_ENTRIES || self.vertices + vertices > VERTICES {
            let Some((_, removed)) = self.entries.pop_back() else {
                return;
            };
            self.vertices -= removed.vertices().len();
        }
        self.vertices += vertices;
        self.entries.push_front((recipe, mesh));
    }
}

static CACHE: Mutex<GeometryCache<GeometryRecipe, CACHE_VERTICES>> =
    Mutex::new(GeometryCache::new());

impl GeometryRecipe {
    fn cached(&self) -> Option<Mesh3D> {
        CACHE.lock().ok().and_then(|mut cache| cache.get(self))
    }

    fn prepare_sync(self) -> PreparedGeometry {
        if let Some(mesh) = self.cached() {
            return PreparedGeometry::ready(mesh);
        }
        let mesh = self.source.fill().and_then(|outline| {
            extrude_fill(&outline, self.scale, self.depth)
                .and_then(Mesh3D::prepare_procedural)
                .ok_or("3D outline did not produce a usable mesh")
        });
        match mesh {
            Ok(mesh) => {
                if let Ok(mut cache) = CACHE.lock() {
                    if let Some(existing) = cache.get(&self) {
                        return PreparedGeometry::ready(existing);
                    }
                    cache.insert(self, mesh.clone());
                }
                PreparedGeometry::ready(mesh)
            }
            Err(error) => PreparedGeometry::error(error),
        }
    }
}

pub(super) fn prepare_outline(
    recipe: Result<Option<GeometryRecipe>, &'static str>,
    asynchronous: bool,
    inputs: Option<&SceneMeshInputs>,
) -> PreparedGeometry {
    match recipe {
        Ok(Some(recipe)) => match inputs.filter(|_| asynchronous) {
            Some(inputs) => jobs::prepare(recipe, inputs),
            None => recipe.prepare_sync(),
        },
        Ok(None) => PreparedGeometry::default(),
        Err(error) => PreparedGeometry::error(error),
    }
}
