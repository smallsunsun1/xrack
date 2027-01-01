//! Connect immutable animation assets to live queries and model bindings.
use super::*;
use crate::{
    Point3D, Quaternion3D, RecordValue, Value, VecModel,
    scene3d::{
        mesh::authored::SceneMeshInputs,
        particles::track::{
            MAX_EMISSION_KEYS, MAX_EMISSION_TIME, ParticleEmissionAnimation, ParticleEmissionTrack,
        },
    },
};

impl MeshAsset {
    pub fn texture_selectors(&self) -> crate::VecModel<String> {
        self.node_catalog()
            .map_or_else(crate::VecModel::default, |catalog| {
                catalog
                    .textures()
                    .iter()
                    .map(|entry| entry.selector.clone())
                    .collect::<Vec<_>>()
                    .into()
            })
    }

    pub fn material_slot_selectors(&self, variant: &str) -> crate::VecModel<String> {
        self.material_slot_catalog(variant).to_vec().into()
    }

    pub fn material(&self, slot: &str, variant: &str) -> crate::MeshMaterial3D {
        match self {
            Self::Lods(lods) => lods.primary().material(slot, variant),
            Self::Variants(variants) => variants.select(variant).material(slot, ""),
            _ => crate::MeshMaterial3D::find(
                self.geometry_meshes(),
                self.material_slot_catalog(""),
                slot,
            ),
        }
    }

    pub fn material_variant_selectors(&self) -> crate::VecModel<String> {
        self.material_variant_catalog().to_vec().into()
    }

    pub fn animation_clip_selectors(&self) -> crate::VecModel<String> {
        let Some(rig) = self.animated_primary() else {
            return crate::VecModel::default();
        };
        rig.clip_selectors
            .get_or_init(|| {
                crate::scene3d::mesh::catalog::indexed_selectors(
                    rig.clips()
                        .iter()
                        .map(|clip| (clip.index, clip.name.as_deref())),
                    |name| {
                        name.strip_prefix('#')
                            .is_some_and(|index| index.parse::<usize>().is_ok())
                    },
                )
            })
            .to_vec()
            .into()
    }

    pub fn node_indices(&self, kind: &str) -> crate::VecModel<i64> {
        self.node_catalog()
            .map_or_else(crate::VecModel::default, |catalog| catalog.indices(kind))
    }
}

impl MeshAnimationLayer {
    pub(crate) fn from_record(row: &RecordValue) -> Option<Self> {
        let string = |name| match row.field(name) {
            Some(Value::String(value)) => Some(value.as_str()),
            _ => None,
        };
        let number = |name| match row.field(name) {
            Some(Value::Float(value)) => Some(*value),
            _ => None,
        };
        Self::new(
            MeshPlayback {
                clip: string("clip")?.to_owned(),
                time: number("time").unwrap_or(0.0),
                looping: row.field("looping") == Some(&Value::Bool(true)),
            },
            string("root-node").unwrap_or_default().to_owned(),
            number("weight").unwrap_or(1.0),
            string("mode").unwrap_or("override"),
        )
    }
}

impl ImportedCameraOverride {
    pub(crate) fn from_record(entry: &RecordValue) -> Self {
        let number = |name| match entry.field(name) {
            Some(Value::Float(value)) => Some(*value),
            _ => None,
        };
        let text = |name| match entry.field(name) {
            Some(Value::String(value)) => value.as_str().to_owned(),
            _ => String::new(),
        };
        Self {
            node: text("node"),
            enabled: entry.field("enabled") != Some(&Value::Bool(false)),
            fov: number("camera-fov"),
            fov_axis: text("camera-fov-axis"),
            width: number("camera-width"),
            height: number("camera-height"),
            aspect_ratio: number("camera-aspect-ratio"),
            near: number("camera-near"),
            far: number("camera-far"),
            reverse_depth: entry.field("camera-reverse-depth") == Some(&Value::Bool(true)),
            frustum_culling: match entry.field("camera-frustum-culling") {
                Some(Value::Bool(enabled)) => Some(*enabled),
                _ => None,
            },
        }
    }
}

impl AnimatedMesh {
    /// Sample the selected ancestor chain without evaluating skinning or unrelated nodes.
    pub(crate) fn emission_track(
        &self,
        settings: &ParticleEmissionAnimation,
    ) -> Option<ParticleEmissionTrack> {
        let ordinal = self.node_catalog()?.selector_ordinal(&settings.node)?;
        let clip_index = self.clip(&settings.clip)?;
        let clip = self.clips.get(clip_index)?;
        let duration = self.clip_durations[clip_index];
        if !(1.0..=240.0).contains(&settings.sample_rate)
            || !(0.0..=MAX_EMISSION_TIME).contains(&f64::from(duration))
        {
            return None;
        }
        let scale = [settings.scale.x, settings.scale.y, settings.scale.z];
        let position = [
            settings.position.x,
            settings.position.y,
            settings.position.z,
        ];
        if !scale
            .into_iter()
            .chain(position)
            .all(|value| value.abs() <= 1.0e8)
        {
            return None;
        }
        let [qx, qy, qz, qw] = settings.orientation.components().map(|value| value as f32);
        let orientation = quaternion([qx, qy, qz, qw])?;
        let placement = Translation3::from(Vector3::from(position.map(|value| value as f32)))
            .to_homogeneous()
            * orientation.to_homogeneous()
            * Matrix4::new_nonuniform_scaling(&Vector3::from(scale.map(|value| value as f32)));

        let mut chain = Vec::new();
        let mut next = Some(ordinal);
        while let Some(index) = next {
            let node = self.nodes.get(index)?;
            let start = clip.tracks.partition_point(|track| track.node < index);
            let end = clip.tracks.partition_point(|track| track.node <= index);
            let rest_orientation = match node.transform {
                MeshNodeTransform::Matrix(_) => Some(matrix_orientation(node.transform.matrix()?)?),
                MeshNodeTransform::Trs { .. } => None,
            };
            chain.push((node.transform, rest_orientation, &clip.tracks[start..end]));
            next = node.parent;
        }

        // Nonnegative f32 bit patterns sort in time order. Retain both sides
        // of each step even when regular samples fall on neither side.
        let mut times = BTreeSet::from([0]);
        if chain.iter().any(|(_, _, tracks)| !tracks.is_empty()) {
            times.insert(duration.to_bits());
            for (_, _, tracks) in &chain {
                for track in *tracks {
                    for (index, &time) in track.times.iter().enumerate() {
                        times.insert(if time == 0.0 { 0 } else { time.to_bits() });
                        if index > 0 && time > 0.0 && track.interpolation == MeshInterpolation::Step
                        {
                            times.insert(time.next_down().to_bits());
                        }
                        if times.len() > MAX_EMISSION_KEYS {
                            return None;
                        }
                    }
                }
            }
            let intervals = ((f64::from(duration) * settings.sample_rate).ceil() as usize)
                .min(MAX_EMISSION_KEYS - times.len() + 1);
            for index in 1..intervals {
                let time = (f64::from(duration) * index as f64 / intervals as f64) as f32;
                times.insert(time.to_bits());
            }
        }

        ParticleEmissionTrack::from_frames(times.into_iter().map(|bits| {
            let time = f32::from_bits(bits);
            let mut world = placement;
            let mut rotation = orientation;
            for &(mut local, rest_orientation, tracks) in chain.iter().rev() {
                for track in tracks {
                    local.set_channel(track.property, track.sample(time)?);
                }
                world *= local.matrix()?;
                let axis = match local {
                    MeshNodeTransform::Trs { rotation, .. } => quaternion(rotation)?,
                    MeshNodeTransform::Matrix(_) => rest_orientation?,
                };
                rotation *= axis;
            }
            let point = Point3D::new(
                f64::from(world[(0, 3)]),
                f64::from(world[(1, 3)]),
                f64::from(world[(2, 3)]),
            );
            Some((
                f64::from(time),
                point,
                Quaternion3D::new(
                    f64::from(rotation.i),
                    f64::from(rotation.j),
                    f64::from(rotation.k),
                    f64::from(rotation.w),
                ),
            ))
        }))
    }

    /// Asset-space node transforms, in the same order as `nodes()`. This uses
    /// the renderer's crossfade, layer masks and node overrides so a rig
    /// controller can solve against the pose being displayed.
    pub fn sampled_transforms(
        &self,
        motion: &MeshAnimationBlend,
    ) -> Vec<Option<crate::scene3d::Transform3D>> {
        self.sample_pose(motion, false)
            .matrices
            .into_iter()
            .map(|matrix| {
                let m = matrix?;
                Some(crate::scene3d::Transform3D::from_coefficients(
                    std::array::from_fn(|i| f64::from(m[(i % 3, i / 3)])),
                ))
            })
            .collect()
    }
}

#[doc(hidden)]
pub fn prepare_animation_layers<T: 'static>(
    inputs: &SceneMeshInputs,
    model: &VecModel<T>,
    prepare: impl FnMut(&T) -> Option<MeshAnimationLayer>,
) -> Arc<[MeshAnimationLayer]> {
    inputs.remember(model);
    let (_, layers) = model.inspect_rows(0, MAX_ANIMATION_LAYERS, prepare);
    layers.into_iter().flatten().collect()
}
impl MeshAnimationNodeOverride {
    pub(crate) fn from_record(row: &RecordValue) -> Option<Self> {
        let Value::String(selector) = row.field("node")? else {
            return None;
        };
        let vector = |field| match row.field(field) {
            Some(Value::Vector3D(vector)) => Some(*vector),
            _ => None,
        };
        let rotation = match row.field("rotation") {
            Some(Value::Quaternion3D(rotation)) => Some(*rotation),
            _ => None,
        };
        let weight = match row.field("weight") {
            Some(Value::Float(weight)) => *weight,
            _ => 1.0,
        };
        Self::new(
            selector,
            vector("translation"),
            rotation,
            vector("scale"),
            weight,
        )
    }
}

#[doc(hidden)]
pub fn prepare_animation_node_overrides<T: 'static>(
    inputs: &SceneMeshInputs,
    model: &VecModel<T>,
    prepare: impl FnMut(&T) -> Option<MeshAnimationNodeOverride>,
) -> Arc<[MeshAnimationNodeOverride]> {
    inputs.remember(model);
    let (_, overrides) = model.inspect_rows(0, MAX_ANIMATION_NODES, prepare);
    overrides.into_iter().flatten().collect()
}
