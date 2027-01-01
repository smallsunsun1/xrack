//! Select level-of-detail replacements and retain per-view transition history.

use super::*;

impl LodThreshold {
    /// Store choices from coarsest to finest in both coordinate systems.
    pub(super) fn cutoff(self, bias: f64) -> f64 {
        match self {
            Self::Projected(size) => size * bias,
            Self::Distance(distance) => -distance,
        }
    }
}

impl PartialEq for LodLevel {
    fn eq(&self, other: &Self) -> bool {
        self.threshold == other.threshold && self.mesh == other.mesh
    }
}

pub(super) fn deferred_lod_bounds(batch: &TableBatch) -> Option<(Bounds3D, f64)> {
    let [object] = batch.template.as_slice() else {
        return None;
    };
    let root = batch.mount.root.unwrap_or(batch.mount.world);
    if !root.translation_only() || !object.clone().relative_to(root)?.identity_placement() {
        return None;
    }
    let samples = batch.table.translated_rows(root)?;
    let (min, max) = object.render_bounds();
    let local = Bounds3D { min, max };
    let mut union = None;
    let mut radius = 0.0_f64;
    for i in 0..samples.len() {
        let mut pose = samples[i].transform;
        pose.origin += root.origin;
        let bounds = local.transform(pose.rows());
        radius = radius.max(LodProjection::Orthographic(1.).size(bounds));
        union = Some(union.map_or(bounds, |old: Bounds3D| old.union(bounds)));
    }
    Some((union?, radius))
}

pub(super) fn rigid_table_levels(
    rows: &mut [SceneObject],
    source: &SceneNode,
    levels: &[LodLevel],
    adaptive: bool,
    radius: f64,
    deferred: bool,
) -> Option<f64> {
    let [mesh] = source.mesh.as_ref()?.geometry_meshes() else {
        return None;
    };
    if (!deferred && rows.len() != source.placements.as_ref()?.len())
        || rows
            .iter()
            .any(|o| &o.mesh != mesh || o.skin_palette().is_some() || o.morph_weights().is_some())
    {
        return None;
    }
    let proxies: Arc<[_]> = levels
        .iter()
        .map(|level| {
            let [proxy] = level.mesh.geometry_meshes() else {
                return None;
            };
            Some((level.threshold.cutoff(source.lod_bias), proxy.clone()))
        })
        .collect::<Option<Vec<_>>>()?
        .into();
    if adaptive {
        for o in rows {
            o.instance_lods = Some(proxies.clone());
        }
    }
    Some(radius)
}

impl LodGroup {
    fn uses_distance(&self) -> bool {
        self.levels
            .first()
            .is_some_and(|level| matches!(level.threshold, LodThreshold::Distance(_)))
    }

    pub(super) fn select(&self, view: &LodView) -> LodChoice {
        use LodChoice::Single;
        if let Some(level) = self.fixed_level {
            return Single(level);
        }
        let bias = self.source.lod_bias * view.bias;
        if bias <= 0.0 {
            return Single(0);
        }
        // Both metrics use a decreasing value as the demand for detail falls.
        let (value, fade, min, max) = if self.uses_distance() {
            let Some(eye) = view.eye else {
                return Single(0);
            };
            let squared_distance = eye
                .into_iter()
                .enumerate()
                .map(|(axis, eye)| {
                    let center =
                        f64::from(self.bounds.min[axis]).midpoint(f64::from(self.bounds.max[axis]));
                    (center - f64::from(eye)).powi(2)
                })
                .sum::<f64>();
            (
                -squared_distance.sqrt() * bias,
                view.distance_fade * bias,
                f64::NEG_INFINITY,
                0.0,
            )
        } else {
            let Some((projection, fade)) = view.projected else {
                return Single(0);
            };
            (
                match (projection, self.instance_radius) {
                    (LodProjection::Orthographic(scale), Some(radius)) => scale * radius,
                    _ => projection.size(self.bounds),
                } * self.morph_error_scale,
                fade,
                0.0,
                f64::INFINITY,
            )
        };
        select_lod(
            value,
            fade,
            [min, max],
            self.levels.iter().map(|level| level.threshold.cutoff(bias)),
        )
    }

    pub(super) fn replacement(&self, selection: usize) -> Option<&[SceneObject]> {
        let level = self.levels.get(selection.checked_sub(1)?)?;
        let posed = level.posed.get_or_init(|| {
            let mut objects = Vec::new();
            self.source.clone().append_mesh(
                level.mesh.clone(),
                self.mount,
                Some(&mut objects),
                ImportAttachments::default(),
                &mut SceneMeshCache::default(),
                None,
            );
            objects.into()
        });
        (!posed.is_empty()).then_some(posed)
    }
}

/// Thresholds run from coarsest to finest. Level zero is the primary.
pub(super) fn select_lod(
    value: f64,
    fade: f64,
    [min, max]: [f64; 2],
    thresholds: impl Iterator<Item = f64>,
) -> LodChoice {
    use LodChoice::Single;
    if !value.is_finite() {
        return Single(0);
    }
    let mut thresholds = thresholds.enumerate().peekable();
    let mut previous = min;
    while let Some((index, threshold)) = thresholds.next() {
        let coarse = index + 1;
        if fade > 0.0 && threshold.is_finite() {
            let next = thresholds.peek();
            let gap = next.map_or(max, |&(_, value)| value) - threshold;
            let half = 0.5 * fade.min(threshold - previous).min(gap);
            if half > 0.0 && (value - threshold).abs() < half {
                let coarse_steps =
                    ((0.5 + (threshold - value) / (2.0 * half)) * 64.0).round() as u8;
                let fine = next.map_or(0, |_| coarse + 1);
                return match coarse_steps {
                    0 => Single(fine),
                    64 => Single(coarse),
                    _ => LodChoice::Blend {
                        fine,
                        coarse,
                        coarse_steps,
                    },
                };
            }
        }
        if value <= threshold {
            return Single(coarse);
        }
        previous = threshold;
    }
    Single(0)
}

impl ScenePreloadCursor {
    pub fn pending(&self, model: &SceneModel) -> bool {
        model.preload_object(self.primary).is_some() || self.lod_group(model).is_some()
    }

    pub(super) fn lod_group<'a>(&self, model: &'a SceneModel) -> Option<&'a LodGroup> {
        match model.composition() {
            Some(parts) => parts.lod_group(self.group),
            None => model.lod_groups.get(self.group),
        }
    }

    pub fn advance<'a>(
        &mut self,
        model: &'a SceneModel,
        new_lod_poses: &mut usize,
    ) -> Option<ScenePreloadStep<'a>> {
        if let Some(object) = model.preload_object(self.primary) {
            self.primary += 1;
            return Some(ScenePreloadStep::Mesh(&object.mesh));
        }

        let group = self.lod_group(model)?;
        let selection = group.fixed_level.unwrap_or(self.level + 1);
        let Some(level) = selection
            .checked_sub(1)
            .and_then(|index| group.levels.get(index))
        else {
            self.group += 1;
            return Some(ScenePreloadStep::Skipped);
        };
        if level.posed.get().is_none() {
            if *new_lod_poses == 0 {
                return Some(ScenePreloadStep::Deferred);
            }
            *new_lod_poses -= 1;
        }

        // Use the same posed objects as drawing so the replacement's
        // deformation and per-slot material bindings share their GPU keys.
        let objects = group.replacement(selection).unwrap_or_default();
        let mesh = objects.get(self.row).map(|object| &object.mesh);
        self.row += 1;
        if self.row >= objects.len() {
            self.row = 0;
            self.level += 1;
            if group.fixed_level.is_some() || self.level == group.levels.len() {
                self.group += 1;
                self.level = 0;
            }
        }
        Some(mesh.map_or(ScenePreloadStep::Skipped, ScenePreloadStep::Mesh))
    }
}

impl LodChoice {
    pub(super) fn dominant(self) -> usize {
        match self {
            Self::Single(level) => level,
            Self::Blend {
                fine,
                coarse,
                coarse_steps,
            } => {
                if coarse_steps >= 32 {
                    coarse
                } else {
                    fine
                }
            }
        }
    }
}

impl SceneLodFade {
    pub fn from_node(node: &crate::Node) -> Self {
        Self {
            pixels: f64::from(node.length("lod-fade-width").unwrap_or_default()),
            distance: node.number("lod-fade-distance").unwrap_or_default(),
        }
    }
}

impl From<f64> for SceneLodFade {
    fn from(pixels: f64) -> Self {
        Self {
            pixels,
            distance: 0.0,
        }
    }
}

impl ViewSelections {
    pub(super) fn view(
        &mut self,
        view: &LodView,
        references: Option<&Arc<ExternalLodCameras>>,
    ) -> Option<Arc<SceneGeometry>> {
        let index = self.views.iter().position(|cached| {
            cached.view == *view
                && cached.references.as_ref().map(Weak::as_ptr) == references.map(Arc::as_ptr)
        })?;
        let entry = self.views.remove(index)?;
        let geometry = entry.geometry.upgrade()?;
        self.views.push_front(entry);
        if let Some(index) = self
            .variants
            .iter()
            .position(|(_, old)| Arc::ptr_eq(old, &geometry))
            && let Some(entry) = self.variants.remove(index)
        {
            self.variants.push_front(entry);
        }
        Some(geometry)
    }

    pub(super) fn remember_view(
        &mut self,
        view: LodView,
        references: Option<&Arc<ExternalLodCameras>>,
        geometry: &Arc<SceneGeometry>,
    ) {
        // Views also reference the primary mesh. Their weak pointers do not
        // extend the existing budget of four retained alternate geometries.
        self.views.truncate(7);
        self.views.push_front(CachedLodView {
            view,
            references: references.map(Arc::downgrade),
            geometry: Arc::downgrade(geometry),
        });
    }
}

impl SceneLodSelection {
    pub(super) fn for_groups(groups: &[LodGroup], has_subtree_lods: bool) -> Self {
        let mut uses_projected = false;
        let mut mesh_uses_distance = false;
        for group in groups.iter().filter(|group| group.fixed_level.is_none()) {
            if group.uses_distance() {
                mesh_uses_distance = true;
            } else {
                uses_projected = true;
            }
        }
        if uses_projected || mesh_uses_distance || has_subtree_lods {
            Self::Adaptive {
                cache: Mutex::default(),
                uses_projected,
                mesh_uses_distance,
            }
        } else if groups.iter().any(|group| group.fixed_level != Some(0)) {
            Self::Fixed(OnceLock::new())
        } else {
            Self::Primary
        }
    }
}
