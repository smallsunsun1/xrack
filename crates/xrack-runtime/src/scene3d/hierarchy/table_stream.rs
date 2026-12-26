//! Write dense, translated instance tables straight into the shared scene
//! slice. A count is exact only after every placement has been validated.
//! Procedural, multi-part and filtered tables use the ordinary expander.
use super::{
    Arc, InstanceOrder, InstancePlacement, InstancePlacements, MAX_NODES, NO_MESH_NODE,
    SceneGeometry, SceneObject, SceneTransform, TableScene,
};
use crate::scene3d::instance_table::SurfaceInstanceSource;

type Source = Option<Arc<SurfaceInstanceSource>>;

pub(super) fn identity(
    part: &SceneObject,
    table: &InstancePlacements,
    rigid: bool,
    root: SceneTransform,
) -> Source {
    let nested = part
        .imported_placement()
        .is_some_and(|(_, instance)| instance.is_some());
    let parent =
        (rigid && part.skin_palette().is_none() && part.morph_weights().is_none()).then_some(root);
    table
        .surface_instance_source(nested, part.mesh.uses_base_items(), parent)
        .map(Arc::new)
}

pub(super) fn stamp(
    object: &mut SceneObject,
    identity: &Source,
    row: u32,
    world: SceneTransform,
    depth_sorting: bool,
    shadow_bounds: &Option<Arc<[[f32; 3]; 2]>>,
    index: u32,
    sample: InstancePlacement,
) {
    let (node, inner) = object.imported_placement().unwrap_or((NO_MESH_NODE, None));
    let ordinal = inner.map_or(index, |inner| {
        index * crate::scene3d::MAX_MESH_INSTANCES as u32 + inner
    });
    object.imported_placement = Some((node, Some(ordinal)));
    object.surface_instances.clone_from(identity);
    object.instance_order = Some(InstanceOrder {
        group: [row, NO_MESH_NODE],
        ordinal: index,
        group_origin: world.origin.into(),
        origin: sample.transform.origin.into(),
        depth_sorting,
    });
    object.instance_shadow_bounds.clone_from(shadow_bounds);
    object.color = sample.tint.apply(object.color);
    object.instance_data = sample.data.or(object.instance_data);
}

struct Dense<'a> {
    part: SceneObject,
    source: Source,
    batch: &'a super::TableBatch,
    samples: &'a [InstancePlacement],
    row: u32,
}
enum Run<'a> {
    Table(Box<Dense<'a>>),
    Objects(&'a [SceneObject], u32, u16),
}

impl Run<'_> {
    fn object(&self, index: usize) -> SceneObject {
        match self {
            Self::Objects(objects, rows, scopes) => {
                let mut object = objects[index].clone();
                object.relocate(*rows, *scopes);
                object
            }
            Self::Table(run) => {
                let b = run.batch;
                let mut sample = run.samples[index];
                sample.transform.origin += b.mount.root.unwrap_or(b.mount.world).origin;
                let mut object = run.part.clone().at_placement(sample.transform);
                stamp(
                    &mut object,
                    &run.source,
                    run.row,
                    b.mount.world,
                    b.depth_sorting,
                    &b.shadow_bounds,
                    (b.table.indices().start + index) as u32,
                    sample,
                );
                object
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Expansion<'a> {
    runs: Vec<(usize, Run<'a>)>,
    count: usize,
}

impl<'a> Expansion<'a> {
    pub(super) fn tables(source: &'a TableScene) -> Option<Arc<SceneGeometry>> {
        let mut output = Self::default();
        output.extend(source, 0, 0)?;
        output.finish()
    }

    fn push(&mut self, len: usize, run: Run<'a>) -> Option<()> {
        self.count = self.count.checked_add(len)?;
        if self.count > MAX_NODES {
            return None;
        }
        if len != 0 {
            self.runs.push((self.count, run));
        }
        Some(())
    }

    pub(super) fn ordinary(
        &mut self,
        objects: &'a [SceneObject],
        rows: u32,
        scopes: u16,
    ) -> Option<()> {
        self.push(objects.len(), Run::Objects(objects, rows, scopes))
    }

    pub(super) fn extend(&mut self, source: &'a TableScene, rows: u32, scopes: u16) -> Option<()> {
        for batch in &source.batches {
            let [template] = batch.template.as_slice() else {
                return None;
            };
            let root = batch.mount.root.unwrap_or(batch.mount.world);
            if !root.translation_only() {
                return None;
            }
            let samples = batch.table.translated_rows(root)?;
            if samples.len() < 128 {
                return None;
            }
            let mut part = template.clone();
            part.relocate(rows, scopes);
            let part = part.relative_to(root)?;
            if !part.identity_placement() {
                return None;
            }
            let source = identity(&part, &batch.table, true, root);
            self.push(
                samples.len(),
                Run::Table(Box::new(Dense {
                    part,
                    source,
                    batch,
                    samples,
                    row: batch.row + rows,
                })),
            )?;
        }
        Some(())
    }

    pub(super) fn finish(self) -> Option<Arc<SceneGeometry>> {
        // The exact range lets Arc allocate the final slice once. Advance
        // a single run cursor, preserving authored order across mixtures.
        let mut summary = super::GeometrySummary::empty();
        let mut inputs = Vec::with_capacity(self.runs.len());
        let mut start = 0;
        for (end, run) in &self.runs {
            match run {
                Run::Table(dense) => {
                    summary.include(&dense.part, start..*end);
                    inputs.push(start as u32);
                }
                Run::Objects(objects, ..) => {
                    for (i, object) in (start..*end).zip(*objects) {
                        summary.include(object, i..i + 1);
                        inputs.push(i as u32);
                    }
                }
            }
            start = *end;
        }
        let mut cursor = 0;
        start = 0;
        let objects = (0..self.count)
            .map(|index| {
                if index == self.runs[cursor].0 {
                    cursor += 1;
                    start = index;
                }
                self.runs[cursor].1.object(index - start)
            })
            .collect::<Arc<[_]>>();
        Some(SceneGeometry::from_summary(
            objects,
            0,
            None,
            summary,
            Some(inputs.into_boxed_slice()),
        ))
    }
}

/// Compact, validated view of an immutable table layout. The local templates
/// are independent of the current pose. Only ordinary siblings need a current
/// world-space object for screen-space occlusion.
#[doc(hidden)]
#[derive(Debug)]
pub struct TableProjection {
    runs: Vec<TableRun>,
    count: usize,
}

#[derive(Debug)]
struct TableRun {
    start: usize,
    count: usize,
    key: Option<(u64, u32)>,
    local: SceneObject,
    head: SceneObject,
}

impl TableProjection {
    pub fn row_count(&self) -> usize {
        self.count
    }
    pub fn matches_layout(&self, other: &Self) -> bool {
        self.count == other.count
            && self.runs.len() == other.runs.len()
            && self.runs.iter().zip(&other.runs).all(|(a, b)| {
                a.key == b.key
                    && a.count == b.count
                    && a.local == b.local
                    && a.head.is_reflected() == b.head.is_reflected()
            })
    }
    pub fn runs(&self) -> impl ExactSizeIterator<Item = (usize, usize, &SceneObject)> {
        self.runs
            .iter()
            .map(|run| (run.start, run.count, &run.head))
    }
    pub fn ordinary(&self, index: usize) -> Option<&SceneObject> {
        let i = self.runs.binary_search_by_key(&index, |r| r.start).ok()?;
        self.runs[i].key.is_none().then_some(&self.runs[i].head)
    }
    pub(super) fn inputs(&self) -> impl Iterator<Item = &SceneObject> {
        self.runs.iter().map(|r| &r.head)
    }
}

impl Expansion<'_> {
    pub(super) fn projection(self) -> Option<Arc<TableProjection>> {
        let mut runs = Vec::with_capacity(self.runs.len());
        let mut start = 0;
        for (end, run) in &self.runs {
            match run {
                Run::Table(dense) => {
                    // Blockers use a world-space box for each placement.
                    if matches!(dense.part.mesh, super::Mesh3D::Box) || dense.batch.depth_sorting {
                        return None;
                    }
                    let head = run.object(0);
                    let (id, first, _) = head.table_parent()?;
                    runs.push(TableRun {
                        start,
                        count: end - start,
                        key: Some((id, first)),
                        local: dense.part.clone(),
                        head,
                    });
                }
                Run::Objects(objects, ..) => {
                    if runs.len() + objects.len() > 64 {
                        return None;
                    }
                    for offset in 0..objects.len() {
                        let head = run.object(offset);
                        if head.instance_order().is_some()
                            || !matches!(head.mesh, super::Mesh3D::Box)
                        {
                            return None;
                        }
                        let local = head.clone().at_placement(SceneTransform::identity());
                        runs.push(TableRun {
                            start: start + offset,
                            count: 1,
                            key: None,
                            local,
                            head,
                        });
                    }
                }
            }
            if runs.len() > 64 {
                return None;
            }
            start = *end;
        }
        Some(Arc::new(TableProjection {
            runs,
            count: self.count,
        }))
    }
}
