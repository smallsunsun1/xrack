//! Distance LOD selection for authored scene subtrees.

use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

use super::{
    CameraEntry, LodChoice, LodSceneNodes, LodView, Parent, Pose, SceneGeometry, SceneNode,
    SceneVisibility, select_lod,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Scope {
    parent: u16,
    branch: Option<(usize, usize)>,
}

#[derive(Debug, PartialEq)]
struct Group {
    origin: [f32; 3],
    bias: f64,
    camera: Box<str>,
    local_eye: Option<LodEye>,
    fade: Option<f64>,
    // Sorted from the coarsest branch to the finest alternate.
    thresholds: Vec<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LodEye {
    position: [f32; 3],
    bias: f64,
}

impl From<&CameraEntry> for LodEye {
    fn from(entry: &CameraEntry) -> Self {
        Self {
            position: entry.pose.eye.into(),
            bias: entry.pose.lod_bias,
        }
    }
}

/// A composed scene's reference cameras for one independently prepared part.
#[derive(Debug)]
pub(super) struct ExternalLodCameras {
    eyes: Box<[Option<LodEye>]>,
    uses_view_eye: bool,
}

#[derive(Debug)]
pub(super) struct SubtreeLods {
    groups: Vec<Group>,
    scopes: Vec<Scope>,
    primary: Box<[Option<u8>]>,
    geometry: OnceLock<Arc<SceneGeometry>>,
    uses_view_eye: bool,
    uses_view_fade: bool,
    has_group_fade: bool,
    has_external_names: bool,
}

impl PartialEq for SubtreeLods {
    fn eq(&self, other: &Self) -> bool {
        self.groups == other.groups && self.scopes == other.scopes
    }
}

impl SubtreeLods {
    pub(super) fn prepare(
        nodes: &[SceneNode],
        parents: &[Parent],
        poses: &[Pose],
        subtrees: &[[u16; 2]],
    ) -> Option<Box<Self>> {
        let mut scopes = vec![Scope::default(); nodes.len() + 1];
        let mut candidates = vec![Vec::new(); nodes.len()];
        for (child, parent) in parents.iter().enumerate() {
            let Parent::Node(parent) = *parent else {
                continue;
            };
            let rank = subtrees[child][0];
            if rank == 0 {
                continue;
            }
            scopes[usize::from(rank)].parent = subtrees[parent][0];
            if nodes[parent].lod_switch {
                let distance = nodes[child].lod_min_distance;
                let distance = if distance.is_finite() && distance > 0.0 {
                    distance
                } else {
                    0.0
                };
                candidates[parent].push((rank, distance));
            }
        }
        let mut groups = Vec::new();
        for (index, mut children) in candidates.into_iter().enumerate() {
            let Pose::Ready(pose) = poses[index] else {
                continue;
            };
            if children.len() < 2 {
                continue;
            }
            let group = groups.len();
            // Stable sorting resolves equal thresholds in source order.
            children.sort_by(|a, b| b.1.total_cmp(&a.1));
            let first = children
                .iter()
                .position(|child| child.1 == children[children.len() - 1].1)?;
            let mut thresholds = Vec::new();
            let mut previous = None;
            for (index, (rank, distance)) in children.into_iter().enumerate() {
                let level = if previous == Some(distance) {
                    usize::MAX
                } else if index == first {
                    0
                } else {
                    thresholds.push(distance);
                    thresholds.len()
                };
                scopes[usize::from(rank)].branch = Some((group, level));
                previous = Some(distance);
            }
            groups.push(Group {
                origin: pose.transform.origin.into(),
                bias: nodes[index].lod_bias,
                camera: nodes[index].lod_camera.as_str().into(),
                local_eye: None,
                fade: nodes[index].lod_fade_distance,
                thresholds,
            });
        }
        if groups.is_empty() {
            return None;
        }
        let mut result = Box::new(Self {
            groups,
            scopes,
            primary: Box::default(),
            geometry: OnceLock::new(),
            uses_view_eye: true,
            uses_view_fade: false,
            has_group_fade: false,
            has_external_names: false,
        });
        result.primary = result.coverage(&[]).into_boxed_slice();
        Some(result)
    }

    pub(super) fn len(&self) -> usize {
        self.groups.len()
    }

    pub(super) fn resolve_local_cameras(&mut self, cameras: &BTreeMap<Arc<str>, CameraEntry>) {
        for group in &mut self.groups {
            group.local_eye = cameras.get(group.camera.as_ref()).map(LodEye::from);
        }
        self.uses_view_eye = self.groups.iter().any(|group| group.local_eye.is_none());
        self.uses_view_fade = self.groups.iter().any(|group| group.fade.is_none());
        self.has_group_fade = self
            .groups
            .iter()
            .any(|group| group.fade.is_some_and(|width| width > 0.0));
        self.has_external_names = self
            .groups
            .iter()
            .any(|group| group.local_eye.is_none() && !group.camera.is_empty());
    }

    pub(super) fn external_cameras<'a>(
        &self,
        mut resolve: impl FnMut(&str) -> Option<&'a CameraEntry>,
    ) -> Option<Arc<ExternalLodCameras>> {
        if !self.has_external_names {
            return None;
        }
        let mut uses_view_eye = false;
        let eyes: Box<[_]> = self
            .groups
            .iter()
            .map(|group| {
                if group.local_eye.is_some() {
                    return None;
                }
                let eye = (!group.camera.is_empty())
                    .then(|| resolve(&group.camera))
                    .flatten()
                    .map(LodEye::from);
                uses_view_eye |= eye.is_none();
                eye
            })
            .collect();
        eyes.iter().any(Option::is_some).then(|| {
            Arc::new(ExternalLodCameras {
                eyes,
                uses_view_eye,
            })
        })
    }

    pub(super) fn uses_view_eye(&self, external: Option<&ExternalLodCameras>) -> bool {
        external.map_or(self.uses_view_eye, |external| external.uses_view_eye)
    }

    pub(super) fn uses_view_fade(&self) -> bool {
        self.uses_view_fade
    }

    pub(super) fn can_fade(&self, view_width: f64) -> bool {
        self.has_group_fade || self.uses_view_fade && view_width > 0.0
    }

    pub(super) fn primary_contains(&self, rank: u16) -> bool {
        self.primary[usize::from(rank)].is_some()
    }

    pub(super) fn primary_geometry(&self, source: &Arc<SceneGeometry>) -> &Arc<SceneGeometry> {
        self.geometry.get_or_init(|| {
            let objects = if source
                .iter()
                .all(|object| self.primary_contains(object.lighting_index))
            {
                source.objects().clone()
            } else {
                source
                    .iter()
                    .filter(|object| self.primary_contains(object.lighting_index))
                    .cloned()
                    .collect()
            };
            SceneGeometry::with_lod_nodes(objects, 0, Some(dominant_nodes(&self.primary)))
        })
    }

    pub(super) fn choices<'a>(
        &'a self,
        view: &'a LodView,
        external: Option<&'a ExternalLodCameras>,
    ) -> impl Iterator<Item = LodChoice> + 'a {
        self.groups.iter().enumerate().map(move |(index, group)| {
            let reference = group
                .local_eye
                .or_else(|| external.and_then(|external| external.eyes[index]));
            let Some(eye) = reference.or_else(|| {
                view.eye.map(|position| LodEye {
                    position,
                    bias: view.subtree_bias,
                })
            }) else {
                return LodChoice::Single(0);
            };
            let bias = group.bias * eye.bias;
            if bias <= 0.0 {
                return LodChoice::Single(0);
            }
            let [x, y, z] = std::array::from_fn(|axis| {
                f64::from(group.origin[axis]) - f64::from(eye.position[axis])
            });
            let fade = if view.allow_subtree_fade {
                group.fade.unwrap_or(view.distance_fade)
            } else {
                0.0
            };
            select_lod(
                -x.hypot(y).hypot(z) * bias,
                fade * bias,
                [f64::NEG_INFINITY, 0.0],
                group.thresholds.iter().map(|distance| -distance),
            )
        })
    }

    pub(super) fn coverage(&self, choices: &[LodChoice]) -> Vec<Option<u8>> {
        let mut coverage = Vec::with_capacity(self.scopes.len());
        coverage.push(Some(0));
        for scope in &self.scopes[1..] {
            let inherited = coverage[usize::from(scope.parent)];
            let active = inherited.and_then(|inherited| {
                let Some((group, level)) = scope.branch else {
                    return Some(inherited);
                };
                let choice = choices.get(group).copied().unwrap_or(LodChoice::Single(0));
                // One complementary coverage pattern per object. A branch
                // inside a fading parent uses its own dominant level.
                if inherited != 0 {
                    return (choice.dominant() == level).then_some(inherited);
                }
                match choice {
                    LodChoice::Single(active) if active == level => Some(0),
                    LodChoice::Blend {
                        fine, coarse_steps, ..
                    } if fine == level => Some(coarse_steps | 128),
                    LodChoice::Blend {
                        coarse,
                        coarse_steps,
                        ..
                    } if coarse == level => Some(coarse_steps),
                    _ => None,
                }
            });
            coverage.push(active);
        }
        coverage
    }
}

/// Non-fading attachments use the same dominant branch as picking.
pub(super) fn dominant_nodes(coverage: &[Option<u8>]) -> Arc<LodSceneNodes> {
    let excluded = coverage.iter().enumerate().filter_map(|(rank, value)| {
        let included = value.is_some_and(|value| match value {
            0 => true,
            value if value & 128 != 0 => (value & 127) < 32,
            value => value >= 32,
        });
        (!included).then_some(rank)
    });
    LodSceneNodes::new(SceneVisibility::excluding(coverage.len(), excluded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_branches_propagate_visibility_and_outer_fade() {
        let scopes = vec![
            Scope::default(),
            Scope {
                parent: 0,
                branch: Some((0, 0)),
            },
            Scope {
                parent: 1,
                branch: Some((1, 0)),
            },
            Scope {
                parent: 1,
                branch: Some((1, 1)),
            },
            Scope {
                parent: 0,
                branch: Some((0, 1)),
            },
            Scope {
                parent: 4,
                branch: None,
            },
            Scope {
                parent: 0,
                branch: Some((0, usize::MAX)),
            },
        ];
        let lods = SubtreeLods {
            groups: Vec::new(),
            scopes,
            primary: Box::default(),
            geometry: OnceLock::new(),
            uses_view_eye: true,
            uses_view_fade: false,
            has_group_fade: false,
            has_external_names: false,
        };
        assert_eq!(
            lods.coverage(&[]),
            [Some(0), Some(0), Some(0), None, None, None, None]
        );
        assert_eq!(
            lods.coverage(&[
                LodChoice::Blend {
                    fine: 0,
                    coarse: 1,
                    coarse_steps: 32
                },
                LodChoice::Blend {
                    fine: 0,
                    coarse: 1,
                    coarse_steps: 48
                },
            ]),
            [
                Some(0),
                Some(160),
                None,
                Some(160),
                Some(32),
                Some(32),
                None
            ],
        );
    }
}
