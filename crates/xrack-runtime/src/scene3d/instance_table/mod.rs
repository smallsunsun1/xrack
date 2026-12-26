//! Immutable instance-table resources shared by the 3D backends.

use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, OnceLock},
};

use nalgebra::Rotation3;

use crate::{
    Color, Instance3D, ListModel, Point3D, Quaternion3D, RecordValue, RowKey, RowLifetime, Value,
    VecModel, Vector3D,
    scene3d::hierarchy::SceneTransform,
    scene3d::lighting::linear_color,
    scene3d::random_instances::{
        InstancePlacement, InstanceTint, RandomInstances, SceneRandomInstances,
    },
};

/// The typed projection of an authored instance-table record.
#[doc(hidden)]
pub struct InstanceTableRow {
    pub position: Point3D,
    pub scale: Vector3D,
    pub rotation: Vector3D,
    pub orientation: Option<Quaternion3D>,
    pub color: Color,
    pub data: [f64; 4],
}

impl Default for InstanceTableRow {
    fn default() -> Self {
        Self {
            position: Point3D::default(),
            scale: Vector3D::new(1.0, 1.0, 1.0),
            rotation: Vector3D::default(),
            orientation: None,
            color: Color(0xffffffff),
            data: [0.0; 4],
        }
    }
}

impl InstanceTableRow {
    pub(super) fn pose_from_record(row: &RecordValue) -> Self {
        let mut result = Self::default();
        if let Some(Value::Point3D(position)) = row.field("position") {
            result.position = *position;
        }
        if let Some(Value::Vector3D(scale)) = row.field("scale") {
            result.scale = *scale;
        }
        if let Some(Value::Vector3D(rotation)) = row.field("rotation") {
            result.rotation = *rotation;
        }
        if let Some(Value::Quaternion3D(orientation)) = row.field("orientation") {
            result.orientation = Some(*orientation);
        }
        result
    }

    pub(crate) fn from_record(row: &RecordValue) -> Self {
        let mut result = Self::pose_from_record(row);
        if let Some(Value::Color(color)) = row.field("color") {
            result.color = *color;
        }
        result.data = ["data-x", "data-y", "data-z", "data-w"].map(|name| match row.field(name) {
            Some(Value::Float(value)) => *value,
            _ => 0.0,
        });
        result
    }

    pub(super) fn local_pose(&self) -> Option<(SceneTransform, Rotation3<f32>)> {
        let scale = self.scale;
        let rotation = self.rotation;
        let position = self.position.narrow()?;
        if position
            .iter()
            .any(|v| v.abs() > super::hierarchy::MAX_LOCAL_OFFSET)
        {
            return None;
        }
        let scale = [scale.x as f32, scale.y as f32, scale.z as f32];
        if let Some(orientation) = self.orientation {
            SceneTransform::local_with_rotation(
                position,
                scale,
                [0.0; 3],
                orientation.rotation_f32(),
            )
        } else {
            SceneTransform::local(
                position,
                scale,
                [rotation.y as f32, rotation.x as f32, rotation.z as f32],
                [0.0; 3],
            )
        }
    }

    fn placement(self) -> Option<InstancePlacement> {
        let (transform, _) = self.local_pose()?;
        let data = self.data.map(|value| value as f32);
        let [r, g, b] = linear_color(self.color);
        data.into_iter()
            .all(f32::is_finite)
            .then_some(InstancePlacement {
                transform,
                tint: InstanceTint::Linear([r, g, b, f32::from(self.color.0 as u8) / 255.0]),
                data: Some(data),
            })
    }
}

mod chunks;
mod streaming;
pub use chunks::InstanceChunks3D;
pub use streaming::{ChunkRequest3D, ChunkSpec3D, InstanceStream3D, StreamBudget3D, StreamFrame3D};
mod pool;
pub use pool::{InstanceHandle3D, InstancePool3D};

/// An immutable table of decoded or procedurally generated placements.
#[derive(Clone, Debug, Default)]
pub struct InstanceTable3D {
    source: Option<InstanceSource>,
    revision: Option<Arc<pool::Revision>>,
    // Shared by all windows over the same immutable backing storage.
    origin_bounds: Option<Arc<OnceLock<[[f32; 3]; 2]>>>,
    id: u64,
    rows: Range<usize>,
    source_rows: Option<Arc<SourceRows>>,
}

#[derive(Debug)]
struct SourceRows {
    keys: Keys,
    indices: OnceLock<HashMap<RowKey, usize>>,
}

#[derive(Debug)]
enum Keys {
    Flat(Arc<[RowKey]>),
    Pages(Arc<pool::Pages>),
}
impl Keys {
    fn get(&self, i: usize) -> Option<&RowKey> {
        match self {
            Self::Flat(rows) => rows.get(i),
            Self::Pages(p) => Some(&p.row(i)?.0),
        }
    }
    fn len(&self) -> usize {
        match self {
            Self::Flat(rows) => rows.len(),
            Self::Pages(p) => p.len,
        }
    }
}
impl PartialEq for SourceRows {
    fn eq(&self, other: &Self) -> bool {
        match (&self.keys, &other.keys) {
            (Keys::Flat(a), Keys::Flat(b)) => Arc::ptr_eq(a, b) || a == b,
            (Keys::Pages(a), Keys::Pages(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl SourceRows {
    fn index(&self, key: RowKey) -> Option<usize> {
        self.indices
            .get_or_init(|| {
                (0..self.keys.len())
                    .filter_map(|index| Some((*self.keys.get(index)?, index)))
                    .collect()
            })
            .get(&key)
            .copied()
    }
}

/// Affine placement for a delegate spawned from an instance table.
#[derive(Clone, Copy, PartialEq)]
#[doc(hidden)]
pub struct SceneInstancePlacement(pub(super) SceneTransform);

#[derive(Clone, Debug)]
enum InstanceSource {
    Rows(Arc<[InstancePlacement]>),
    Paged(Arc<pool::Pages>),
    Random(Arc<RandomInstances>),
}

impl PartialEq for InstanceTable3D {
    fn eq(&self, other: &Self) -> bool {
        if self.revision.is_some() || other.revision.is_some() {
            return self.id == other.id && self.rows == other.rows;
        }
        self.rows == other.rows
            && match (&self.source, &other.source) {
                (Some(InstanceSource::Rows(a)), Some(InstanceSource::Rows(b))) => {
                    Arc::ptr_eq(a, b) || a == b
                }
                (Some(InstanceSource::Random(a)), Some(InstanceSource::Random(b))) => {
                    Arc::ptr_eq(a, b) || a == b
                }
                (None, None) => true,
                _ => false,
            }
    }
}

impl InstanceTable3D {
    pub(super) fn same_scene_instances(&self, other: &Self) -> bool {
        self == other && self.source_rows == other.source_rows
    }

    fn new(source: InstanceSource) -> Self {
        let count = match &source {
            InstanceSource::Rows(rows) => rows.len(),
            InstanceSource::Paged(pages) => pages.len,
            InstanceSource::Random(random) => random.len(),
        };
        Self {
            origin_bounds: matches!(source, InstanceSource::Rows(_)).then(Arc::default),
            source: Some(source),
            revision: None,
            id: crate::model::next_model_id(),
            rows: 0..count,
            source_rows: None,
        }
    }

    /// Prepare a seeded table. Placements are generated only when requested.
    /// A disabled generator returns an unloaded table.
    #[doc(hidden)]
    pub fn from_random(settings: SceneRandomInstances) -> Self {
        if settings.enabled == Some(false) {
            return Self::default();
        }
        Self::new(InstanceSource::Random(Arc::new(
            settings.prepare(crate::scene3d::MAX_MESH_INSTANCES),
        )))
    }

    /// Take a window of this table while sharing its placements and source row identities.
    /// A negative start is clamped to zero. A negative count takes the remaining rows.
    pub fn slice(&self, start: i64, count: i64) -> Self {
        Self {
            rows: self.source_indices(InstanceRange::new(start, count)),
            ..self.clone()
        }
    }

    /// Read a row by its zero-based index in this window. The returned instance
    /// keeps its original source index. Out-of-range reads return an invalid value.
    pub fn instance(&self, index: i64) -> Instance3D {
        self.row_at(index).unwrap_or_default()
    }

    /// Read a valid row for read-only model queries, with absence distinct from a fallback.
    #[doc(hidden)]
    pub fn row_at(&self, index: i64) -> Option<Instance3D> {
        let index = self.source_index(usize::try_from(index).ok()?)?;
        let row = self.sample_source(index)?;
        Some(Instance3D::from_placement(
            String::new(),
            [-1, -1, index as i64],
            row.tint.apply(Color(0xffffffff)),
            row.transform,
            row.data.unwrap_or_default(),
        ))
    }

    /// Iterate a frozen table without materializing all its rows.
    #[doc(hidden)]
    pub fn into_instances(self) -> impl Iterator<Item = Instance3D> {
        (0..self.count()).map(move |index| self.instance(index))
    }

    pub(crate) fn from_model<T>(
        model: &VecModel<T>,
        mut project: impl FnMut(&T) -> InstanceTableRow,
    ) -> Self {
        let count = model.len();
        if count > crate::scene3d::MAX_MESH_INSTANCES {
            return Self::default();
        }
        let mut placements = Vec::with_capacity(count);
        let mut keys = Vec::with_capacity(count);
        model.visit_row_data(count, |index, key, row| {
            if placements.len() == index
                && let Some(placement) = project(row).placement()
            {
                placements.push(placement);
                keys.push(key);
            }
        });
        if placements.len() == count {
            Self {
                source_rows: Some(Arc::new(SourceRows {
                    keys: Keys::Flat(keys.into()),
                    indices: OnceLock::new(),
                })),
                ..Self::new(InstanceSource::Rows(placements.into()))
            }
        } else {
            Self::default()
        }
    }

    /// Decode a resource from 20 little-endian floats per row, without a file header.
    #[doc(hidden)]
    pub fn from_packed(bytes: &[u8]) -> Option<Self> {
        let (rows, remainder) = bytes.as_chunks::<80>();
        if !remainder.is_empty() || rows.len() > crate::scene3d::MAX_MESH_INSTANCES {
            return None;
        }
        Self::from_rows(rows.iter().map(|row| {
            let (words, _) = row.as_chunks::<4>();
            std::array::from_fn(|part| {
                std::array::from_fn(|lane| f32::from_le_bytes(words[part * 4 + lane]))
            })
        }))
    }

    /// Decode three affine rows, a linear RGBA tint and four custom channels.
    #[doc(hidden)]
    pub fn from_rows(rows: impl ExactSizeIterator<Item = [[f32; 4]; 5]>) -> Option<Self> {
        if rows.len() > crate::scene3d::MAX_MESH_INSTANCES {
            return None;
        }
        let placements = rows
            .map(|[x, y, z, tint, data]| {
                let transform = SceneTransform::from_instance_rows([x, y, z])?;
                if !tint.iter().all(|value| (0.0..=1.0).contains(value))
                    || !data.iter().all(|value| value.is_finite())
                {
                    return None;
                }
                Some(InstancePlacement {
                    transform,
                    tint: InstanceTint::Linear(tint),
                    data: Some(data),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self::new(InstanceSource::Rows(placements.into())))
    }

    #[doc(hidden)]
    pub fn packed_words(&self) -> impl Iterator<Item = f32> + '_ {
        self.rows
            .clone()
            .filter_map(|index| self.sample_source(index))
            .flat_map(|entry| {
                entry
                    .transform
                    .rows()
                    .into_iter()
                    .chain([entry.tint.linear(), entry.data.unwrap_or_default()])
                    .flatten()
            })
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    #[doc(hidden)]
    pub fn count(&self) -> i64 {
        self.len() as i64
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn is_loaded(&self) -> bool {
        self.source.is_some()
    }

    fn source_indices(&self, range: InstanceRange) -> Range<usize> {
        let local = range.indices(self.rows.len());
        self.rows.start + local.start..self.rows.start + local.end
    }

    fn source_index(&self, index: usize) -> Option<usize> {
        (index < self.rows.len()).then(|| self.rows.start + index)
    }

    fn sample_source(&self, index: usize) -> Option<InstancePlacement> {
        match self.source.as_ref()? {
            InstanceSource::Rows(rows) => rows.get(index).copied(),
            InstanceSource::Paged(pages) => Some(pages.row(index)?.1),
            InstanceSource::Random(random) if index < random.len() => random.sample(index),
            _ => None,
        }
    }

    pub(crate) fn transform(&self, index: usize) -> Option<SceneTransform> {
        self.transform_source(self.source_index(index)?)
    }

    fn transform_source(&self, index: usize) -> Option<SceneTransform> {
        match self.source.as_ref()? {
            InstanceSource::Rows(rows) => Some(rows.get(index)?.transform),
            InstanceSource::Paged(pages) => Some(pages.row(index)?.1.transform),
            InstanceSource::Random(random) if index < random.len() => random.transform(index),
            _ => None,
        }
    }
}

impl ListModel for InstanceTable3D {
    type Item = Instance3D;

    fn row_count(&self) -> usize {
        self.len()
    }

    fn item(&self, row: usize) -> Self::Item {
        self.instance(row as i64)
    }

    fn track_item(&self, _: usize) {}

    fn row_key(&self, row: usize) -> RowKey {
        if let Some(key) = self
            .source_index(row)
            .and_then(|index| self.source_rows.as_ref()?.keys.get(index))
        {
            return *key;
        }
        RowKey {
            model: self.id,
            row: (self.rows.start + row) as u64,
            scope: 0,
        }
    }

    fn index_of_key(&self, key: RowKey) -> Option<usize> {
        let index = if let Some(source) = &self.source_rows {
            source.index(key)?
        } else if key.model == self.id {
            usize::try_from(key.row).ok()?
        } else {
            return None;
        };
        self.rows.contains(&index).then(|| index - self.rows.start)
    }

    fn row_lifetime(&self, _: RowKey) -> RowLifetime {
        RowLifetime(None)
    }

    fn structure_stamp(&self) -> (u64, u64) {
        // Source tables have at most MAX_MESH_INSTANCES rows, so both bounds
        // fit independently in this stamp.
        (
            self.id,
            (self.rows.start as u64) << 32 | self.rows.end as u64,
        )
    }

    fn scene_instance_placement(&self, row: usize) -> Option<SceneInstancePlacement> {
        self.transform(row).map(SceneInstancePlacement)
    }
}

/// A window in the original source table, preserving its row indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct InstanceRange {
    start: usize,
    count: usize,
}

impl InstanceRange {
    pub fn new(start: i64, count: i64) -> Self {
        Self {
            start: usize::try_from(start.max(0)).unwrap_or(usize::MAX),
            count: usize::try_from(count).unwrap_or(usize::MAX),
        }
    }

    pub fn indices(self, rows: usize) -> Range<usize> {
        let start = self.start.min(rows);
        start..start + self.count.min(rows - start)
    }
}

impl Default for InstanceRange {
    fn default() -> Self {
        Self::new(0, -1)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct InstancePlacements {
    table: InstanceTable3D,
    rows: Range<usize>,
}

impl PartialEq for InstancePlacements {
    fn eq(&self, other: &Self) -> bool {
        self.rows == other.rows && self.table.same_scene_instances(&other.table)
    }
}

/// Immutable local-space input shared by copies of a single rigid mesh.
/// CPU world transforms remain available to picking, collision and culling.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TableParent {
    pub table: InstancePlacements,
    pub world: SceneTransform,
    pub deferred_basis: bool,
}

pub(super) enum DenseRows<'a> {
    Flat(&'a [InstancePlacement]),
    Paged(&'a pool::Pages, Range<usize>),
}
impl DenseRows<'_> {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Flat(rows) => rows.len(),
            Self::Paged(_, range) => range.len(),
        }
    }
}
impl std::ops::Index<usize> for DenseRows<'_> {
    type Output = InstancePlacement;
    fn index(&self, i: usize) -> &Self::Output {
        match self {
            Self::Flat(rows) => &rows[i],
            Self::Paged(pages, range) => {
                assert!(i < range.len());
                pages.placement(range.start + i)
            }
        }
    }
}
impl InstancePlacements {
    pub(super) fn edits(&self) -> Option<(u64, u64, &[Range<usize>])> {
        let rev = self.table.revision.as_ref()?;
        Some((rev.lineage, rev.previous, &rev.ranges))
    }

    pub(super) fn resource_id(&self) -> u64 {
        self.table.id
    }

    pub fn new(
        table: InstanceTable3D,
        random: Option<SceneRandomInstances>,
        range: InstanceRange,
        scene_limit: usize,
    ) -> Option<Self> {
        let table = if table.is_loaded() {
            table
        } else {
            InstanceTable3D::from_random(random?)
        };
        let mut rows = table.source_indices(range);
        rows.end = rows.end.min(rows.start.saturating_add(scene_limit));
        table.is_loaded().then_some(Self { table, rows })
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn indices(&self) -> Range<usize> {
        self.rows.clone()
    }

    pub fn sample(&self, index: usize) -> Option<InstancePlacement> {
        self.table.sample_source(index)
    }

    /// Translation is monotone on each axis. Checking both extremes proves
    /// the same rounded origin bound as checking every translated point.
    pub(super) fn translated_rows(&self, root: SceneTransform) -> Option<DenseRows<'_>> {
        let (bounds, rows) = match self.table.source.as_ref()? {
            InstanceSource::Rows(all) => {
                let bounds = self
                    .table
                    .origin_bounds
                    .as_ref()?
                    .get_or_init(|| pool::extrema(all.iter()));
                (bounds, DenseRows::Flat(all.get(self.rows.clone())?))
            }
            InstanceSource::Paged(pages) => {
                (&pages.bounds, DenseRows::Paged(pages, self.rows.clone()))
            }
            InstanceSource::Random(_) => return None,
        };
        // A slice can exclude the extremum. Let the ordinary expander decide
        // in that case. Never publish an incorrect count or truncate a table.
        for corner in bounds {
            let mut translated = root;
            translated.origin += nalgebra::Vector3::from(*corner);
            translated.checked_origin()?;
        }
        Some(rows)
    }

    pub(super) fn surface_instance_source(
        &self,
        nested: bool,
        uses_item_texture: bool,
        parent: Option<SceneTransform>,
    ) -> Option<SurfaceInstanceSource> {
        let keys = self.table.source_rows.clone();
        if keys.is_none() && parent.is_none() {
            return None;
        }
        Some(SurfaceInstanceSource {
            uses_item_texture: keys.is_some() && uses_item_texture,
            keys,
            nested,
            parent: parent.map(|world| TableParent {
                table: self.clone(),
                deferred_basis: !world.translation_only(),
                world,
            }),
        })
    }

    pub fn transform(&self, index: usize) -> Option<SceneTransform> {
        self.table.transform_source(index)
    }
}

/// Share the local table and picking keys through a single Arc. A scene
/// copy must not incur a second atomic reference update per instance.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SurfaceInstanceSource {
    keys: Option<Arc<SourceRows>>,
    pub(super) parent: Option<TableParent>,
    pub(super) nested: bool,
    pub(super) uses_item_texture: bool,
}

impl SurfaceInstanceSource {
    pub(super) fn key(&self, index: u32) -> Option<RowKey> {
        self.keys.as_ref()?.keys.get(index as usize).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene3d::projection::SceneProjectionCache;

    #[test]
    fn shared_extrema_prove_translated_table_bounds_without_hiding_overflow() {
        let table = InstanceTable3D::from_rows([-999_994., 0., 999_996.].into_iter().map(|x| {
            [
                [1., 0., 0., x],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [1.; 4],
                [0.; 4],
            ]
        }))
        .unwrap();
        let all =
            InstancePlacements::new(table.clone(), None, InstanceRange::default(), 3).unwrap();
        let mut root = SceneTransform::identity();
        root.origin.x = 4.;
        assert_eq!(all.translated_rows(root).unwrap().len(), 3);
        assert!(table.origin_bounds.as_ref().unwrap().get().is_some());
        root.origin.x = 5.;
        assert!(all.translated_rows(root).is_none());
        root.origin.x = -7.;
        assert!(all.translated_rows(root).is_none());
    }

    #[test]
    fn projected_tables_use_record_row_keys_even_when_placements_are_identical() {
        let rows = VecModel::from(vec![(), ()]);
        let cache = SceneProjectionCache::new();
        let original = cache.instance_table(&rows, |_| InstanceTableRow::default());
        let first = original.row_key(0);
        let second = original.row_key(1);
        assert_eq!(Some(first), rows.row_key(0));
        assert!(rows.move_row(0, 1));

        let reordered = cache.instance_table(&rows, |_| InstanceTableRow::default());
        assert_eq!(reordered, original);
        assert!(!reordered.same_scene_instances(&original));
        assert_eq!(reordered.row_key(0), second);
        assert_eq!(reordered.row_key(1), first);
        assert_eq!(reordered.index_of_key(first), Some(1));
        assert_eq!(original.index_of_key(first), Some(0));
        let window = reordered.slice(1, 1);
        assert_eq!(window.index_of_key(first), Some(0));
        assert_eq!(window.index_of_key(second), None);
        assert!(
            window
                .row_lifetime(first)
                .is_live(first, &window, window.structure_stamp().0)
        );
        assert!(
            !window
                .row_lifetime(second)
                .is_live(second, &window, window.structure_stamp().0)
        );
    }

    #[test]
    fn slices_share_samples_and_match_rows_by_source_index() {
        let pool = InstanceTable3D::from_random(SceneRandomInstances {
            count: 6,
            ..SceneRandomInstances::default()
        });
        let nested = pool.slice(1, 4).slice(1, -1);
        let direct = pool.slice(2, 3);
        assert_eq!(nested, direct);
        let Some(InstanceSource::Random(a)) = &pool.source else {
            panic!("missing base instances");
        };
        let Some(InstanceSource::Random(b)) = &nested.source else {
            panic!("missing shared instances");
        };
        assert!(Arc::ptr_eq(a, b));
        let placements = InstancePlacements::new(nested.clone(), None, InstanceRange::new(1, 2), 1)
            .expect("sliced placements");
        assert_eq!(placements.indices(), 3..4);
        assert_eq!(placements.transform(3), pool.transform(3));
        assert_eq!(nested.instance(0), pool.instance(2));
        assert_eq!(nested.instance(2), pool.instance(4));
        assert!(!nested.instance(-1).valid);
        assert!(!nested.instance(3).valid);
        assert_eq!(nested.row_key(1), pool.row_key(3));
        assert_eq!(nested.index_of_key(pool.row_key(3)), Some(1));
        assert_eq!(nested.index_of_key(pool.row_key(1)), None);
        assert_eq!(nested.structure_stamp(), direct.structure_stamp());
        assert_ne!(nested.structure_stamp(), pool.slice(1, 3).structure_stamp());
        assert_eq!(pool.slice(i64::MIN, i64::MAX), pool);
        let empty = pool.slice(i64::MAX, 1);
        assert!(empty.is_loaded() && empty.is_empty());
        assert!(!InstanceTable3D::default().slice(4, -1).is_loaded());
    }

    #[test]
    fn model_projection_reuses_one_revision_and_keeps_older_tables_immutable() {
        let model = VecModel::from(vec![1.0, 2.0]);
        let shared = model.clone();
        let cache = SceneProjectionCache::new();
        let mut projected = 0;
        let mut row = |x: &f64| {
            projected += 1;
            InstanceTableRow {
                position: Point3D::new(*x, 0.0, 0.0),
                ..InstanceTableRow::default()
            }
        };
        let first = cache.instance_table(&model, &mut row);
        let same = cache.instance_table(&shared, &mut row);
        assert_eq!(first, same);
        assert!(model.set_row(1, 3.0));
        let after = cache.instance_table(&shared, &mut row);
        assert_eq!(projected, 4);
        assert_eq!(first.packed_words().nth(23), Some(2.0));
        assert_eq!(after.packed_words().nth(23), Some(3.0));
        assert_eq!(after.packed_words().next(), Some(1.0));
    }
}
