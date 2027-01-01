//! Materialize the producer order selected by XRG and the frame controller.
//! The forward pass exports its exact attachments to the lighting graph.
//! Private implementation details of a producer keep control edges.
use super::super::shadow::{AtlasWrite, ShadowAtlas};
use super::super::{occlusion::OcclusionFrame, render_world};
use super::{OpaqueSurfaces, ScreenLighting};
use crate::rdg::{Access, FrameGraph, Kind, PassKind, Pipe, Plan, RecordedRegion, Resource};
use std::collections::{BTreeMap, VecDeque};
use xrack_runtime::scene3d::forward_view::{Indirect, Pass, View};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GridBinding {
    uniform: u64,
    masks: Option<u64>,
    first: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    view: View,
    grid: Option<GridBinding>,
    ao_first: bool,
    geometry_first: bool,
    occlusion: Option<(Kind, u64)>,
    // Binding order is the same as screen lighting, including resolved
    // radiance for an MSAA surface. No device handles enter the cache.
    surfaces: Option<[Kind; 5]>,
}

impl Key {
    fn matches(self, other: Self) -> bool {
        // Receiver specialization and sample weights can change without a
        // change in the resources or the two final placement decisions.
        let shape = |k: Self| {
            (
                k.view.schedule_key(false).0,
                k.ao_first,
                k.geometry_first,
                k.occlusion,
                k.grid,
                k.surfaces,
            )
        };
        shape(self) == shape(other)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Atlas {
    depth: Kind,
    bytes: u64,
    writes: Vec<AtlasWrite>,
}

#[cfg(not(target_family = "wasm"))]
#[derive(PartialEq, Eq)]
struct Direct {
    color: Kind,
    depth: Kind,
    multisample: Option<Kind>,
    load: bool,
}
pub(super) struct Producers {
    #[cfg(not(target_family = "wasm"))]
    direct: Option<(Direct, crate::rdg::FrozenScene)>,
    resident: Vec<RecordedRegion>,
    key: Key,
    atlas: Option<Atlas>,
    geometry: Option<std::sync::Arc<render_world::indices::Layout>>,
    pub graph: FrameGraph,
    pub plan: Plan,
    pub attachments: Option<[Resource; 5]>,
    controls: (bool, bool),
}

impl Producers {
    fn build(resident: &[RecordedRegion], key: Key, atlas: Option<Atlas>) -> Result<Self, String> {
        Self::bound(resident, key, atlas, None)
    }

    fn bound(
        resident: &[RecordedRegion],
        key: Key,
        atlas: Option<Atlas>,
        geometry: Option<std::sync::Arc<render_world::indices::Layout>>,
    ) -> Result<Self, String> {
        use Pass::*;
        let mut declarations = Vec::new();
        // A resident or CPU-built grid is an import. Only a real GPU job
        // contributes a classifier, clear and copy to the submitted graph.
        let mut view = key.view;
        if key.grid.is_some_and(|g| g.masks.is_none()) {
            view.lights = 0;
        }
        let stages = view.describe(false, |p, inputs: &[Pass], _| {
            declarations.push((p, inputs.to_vec()));
            Ok(p)
        })?;
        // Expand the two already selected region moves. Neither a cost
        // estimate nor an independent host scheduler changes the decision.
        declarations.sort_by_key(|(p, _)| match p {
            Classify | Prefix | Emit if key.geometry_first => 0,
            Depth | Evaluate | Soften if key.ao_first => 1,
            Shadow => 2,
            Clusters if key.grid.is_some_and(|g| g.first) => 3,
            _ => 4,
        });
        let mut graph = FrameGraph::default();
        let (fixed, resident_ready, draws) = graph.resident_inputs(resident)?;
        let attachments = key.surfaces.map(|kinds| {
            let names = [
                "opaque radiance",
                "opaque depth",
                "surface",
                "factors",
                "probe",
            ];
            std::array::from_fn(|i| graph.resource(names[i], kinds[i], true))
        });
        let ao = key.occlusion.map(|(depth, bytes)| {
            let visibility = graph.history("AO visibility", Kind::Buffer { bytes });
            // The raw map remains in the AO cache. A softness-only edit
            // consumes a previous frame's raw map without evaluating again.
            let raw = if key.view.soften {
                graph.history("AO raw samples", Kind::Buffer { bytes })
            } else {
                visibility
            };
            let params = graph.frame_input(
                "AO parameters",
                Kind::Buffer {
                    bytes: (super::super::screen_depth::UNIFORM_BYTES + 32) as u64,
                },
            );
            (graph.history("AO depth", depth), raw, visibility, params)
        });
        if (key.view.evaluate || key.view.soften) && ao.is_none() {
            return Err("missing AO producer resources".into());
        }
        let shadow = atlas.as_ref().map(|a| {
            (
                graph.history("shadow depth array", a.depth),
                graph.history("packed shadow rows", Kind::Buffer { bytes: a.bytes }),
                a.writes.as_slice(),
            )
        });
        let mut packets = geometry
            .as_ref()
            .map(|g| g.declare(&mut graph))
            .unwrap_or_default();
        let mut stage_ids = BTreeMap::new();
        let mut grid = None;
        let uniform = key
            .grid
            .map(|g| graph.resource("forward lights", Kind::Buffer { bytes: g.uniform }, true));
        if let Some(g) = key.grid
            && let Some(bytes) = g.masks
        {
            if bytes == 0 || bytes >= g.uniform || stages.clusters.is_none() {
                return Err("invalid forward grid dispatch".into());
            }
            grid = Some((
                graph.resource("cluster masks", Kind::Buffer { bytes }, true),
                g.uniform - bytes,
                g.uniform,
            ));
        }
        let mut results = BTreeMap::<Pass, Resource>::new();
        for (pass, dependencies) in &declarations {
            let mut uses = Vec::new();
            for parent in dependencies {
                uses.push(
                    results
                        .get(parent)
                        .ok_or("missing forward producer")?
                        .all(Access::Read),
                );
            }
            if let Some((layers, buffer, writes)) = shadow {
                if *pass == Shadow {
                    for write in writes {
                        uses.push(match write {
                            AtlasWrite::Depth { layer, partial } => {
                                let z = u64::from(*layer);
                                layers.at(
                                    z..z + 1,
                                    if *partial {
                                        Access::DepthLoad
                                    } else {
                                        Access::DepthWrite
                                    },
                                )
                            }
                            AtlasWrite::Packed { bytes, copied } => buffer.at(
                                bytes.clone(),
                                if *copied {
                                    Access::CopyDst
                                } else {
                                    Access::StorageWrite
                                },
                            ),
                        });
                    }
                } else if *pass == Forward {
                    uses.push(layers.all(Access::Sample));
                    uses.push(buffer.all(Access::StorageRead));
                }
            }
            if let Some((depth, raw, visibility, params)) = ao {
                match pass {
                    Depth => uses.push(depth.all(Access::DepthWrite)),
                    Evaluate => {
                        uses.push(depth.all(Access::Sample));
                        uses.push(params.all(Access::Uniform));
                        uses.push(raw.all(Access::StorageWrite));
                    }
                    Soften => {
                        uses.push(raw.all(Access::StorageRead));
                        uses.push(params.all(Access::Uniform));
                        uses.push(visibility.all(Access::StorageWrite));
                    }
                    Forward => uses.push(visibility.all(Access::StorageRead)),
                    _ => {}
                }
            }
            match pass {
                Classify if !packets.clear.is_empty() => {
                    graph.builtin(
                        PassKind::ClearTriangleMasks,
                        Pipe::Copy,
                        std::mem::take(&mut packets.clear),
                        false,
                    );
                    uses.append(&mut packets.classify);
                }
                Prefix => uses.append(&mut packets.prefix),
                Emit => uses.append(&mut packets.emit),
                Forward => uses.append(&mut packets.draw),
                _ => {}
            }
            if *pass == Clusters
                && let Some((masks, start, _)) = grid
                && let Some(lights) = uniform
            {
                graph.builtin(
                    PassKind::ClearClusterMasks,
                    Pipe::Copy,
                    [masks.all(Access::CopyDst)],
                    false,
                );
                uses.push(lights.at(0..start, Access::Uniform));
                uses.push(masks.all(Access::StorageReadWrite));
            }
            if *pass == Forward {
                uses.extend(draws.iter().cloned());
                if let Some(lights) = uniform {
                    uses.push(lights.all(Access::Uniform));
                }
            }
            if *pass == Forward
                && let Some(ids) = attachments
            {
                for (i, image) in ids.into_iter().enumerate() {
                    uses.push(image.all(if i == 1 {
                        Access::DepthLoad
                    } else {
                        Access::Color
                    }));
                }
            }
            let kind = PassKind::View(*pass);
            let label = kind.label();
            let token = graph.resource(format!("{label} ready"), Kind::Token, false);
            uses.push(token.all(Access::Write));
            let pipe = match pass {
                Evaluate | Soften | Clusters | Classify | Prefix | Emit => Pipe::Compute,
                _ => Pipe::Graphics,
            };
            let index = graph.builtin(kind, pipe, uses, *pass == Forward);
            if matches!(pass, World | Shadow) {
                for &producer in &resident_ready {
                    graph.depends_on(index, producer)?;
                }
            }
            stage_ids.insert(index, *pass);
            if *pass == Clusters
                && let Some((masks, start, end)) = grid
                && let Some(lights) = uniform
            {
                graph.builtin(
                    PassKind::CopyClusterMasks,
                    Pipe::Copy,
                    [
                        masks.all(Access::CopySrc),
                        lights.at(start..end, Access::CopyDst),
                    ],
                    false,
                );
            }
            results.insert(*pass, token);
        }
        let plan = if key.grid.is_some() || geometry.is_some() {
            graph.compile_recording("forward", &[])?
        } else {
            graph.compile(false)?
        };
        let order = plan
            .passes
            .iter()
            .skip(fixed)
            .filter_map(|p| stage_ids.get(&p.index).copied())
            .collect::<Vec<_>>();
        let controls = stages.execution_order(&order)?;
        if controls != (key.ao_first, key.geometry_first) || !plan.culled.is_empty() {
            return Err("inconsistent forward recording order".into());
        }
        Ok(Self {
            #[cfg(not(target_family = "wasm"))]
            direct: None,
            resident: resident.to_vec(),
            key,
            atlas,
            geometry,
            graph,
            plan,
            attachments,
            controls,
        })
    }
}

#[derive(Default)]
pub(super) struct Cache {
    entries: VecDeque<Producers>,
    selected: Option<usize>,
}
impl Cache {
    pub fn clear(&mut self) {
        self.selected = None;
    }
    pub fn current(&self) -> Option<&Producers> {
        self.entries
            .get(self.selected?)
            .filter(|p| p.attachments.is_some())
    }
    fn select(&mut self, resident: &[RecordedRegion], key: Key) -> Result<&Producers, String> {
        self.clear();
        let hit = self.entries.iter().position(|p| {
            p.key.matches(key)
                && p.resident == resident
                && p.atlas.is_none()
                && p.geometry.is_none()
        });
        let i = if let Some(i) = hit {
            i
        } else {
            let program = Producers::build(resident, key, None)?;
            self.entries.truncate(15);
            self.entries.push_front(program);
            0
        };
        self.selected = Some(i);
        crate::rdg::event(|| {
            serde_json::json!({"type":"forward_plan","cached":hit.is_some(),
            "ao_first":key.ao_first,"geometry_first":key.geometry_first,"ao":key.occlusion.is_some(),
            "screen_attachments":key.surfaces.is_some(),"worlds":resident.len()})
        });
        Ok(&self.entries[i])
    }
}

impl ScreenLighting {
    #[cfg(not(target_family = "wasm"))]
    pub(in crate::scene3d) fn direct_prefix(
        &mut self,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        multisample: Option<&wgpu::TextureView>,
        load: bool,
    ) -> Option<crate::rdg::FrozenScene> {
        let cache = &mut self.frames.forward;
        let entry = cache.entries.get_mut(cache.selected?)?;
        if entry.attachments.is_some() {
            return None;
        }
        let kind = |v: &wgpu::TextureView| Kind::attachment(v.texture());
        let key = Direct {
            color: kind(color),
            depth: kind(depth),
            multisample: multisample.map(kind),
            load,
        };
        if let Some((prior, prefix)) = &entry.direct
            && prior == &key
        {
            return Some(prefix.clone());
        }
        let prefix = crate::rdg::FrozenScene::forward(
            entry.graph.clone(),
            key.color,
            key.depth,
            key.multisample,
            key.load,
        )
        .map_err(|e| {
            crate::rdg::event(|| serde_json::json!({"type":"submission_error","reason":e}));
        })
        .ok()?;
        entry.direct = Some((key, prefix.clone()));
        Some(prefix)
    }
    /// The ordered-index path can reuse some packets while rebuilding
    /// others. Only the latter own mask, scan and emission work this frame.
    pub(in crate::scene3d) fn bind_geometry(
        &mut self,
        layout: render_world::indices::Layout,
    ) -> bool {
        let cache = &mut self.frames.forward;
        let Some(i) = cache.selected else {
            return false;
        };
        let mut key = cache.entries[i].key;
        key.view.geometry = layout.active();
        key.geometry_first &= key.view.geometry;
        let hit = cache.entries.iter().position(|p| {
            p.key.matches(key)
                && p.resident == cache.entries[i].resident
                && p.atlas == cache.entries[i].atlas
                && p.geometry.as_deref() == Some(&layout)
        });
        let index = if let Some(index) = hit {
            index
        } else {
            let entry = &cache.entries[i];
            let program = match Producers::bound(
                &entry.resident,
                key,
                entry.atlas.clone(),
                Some(layout.into()),
            ) {
                Ok(p) => p,
                Err(error) => {
                    cache.clear();
                    tracing::warn!(%error,"failed to bind resident triangle packets");
                    return false;
                }
            };
            cache.entries.truncate(15);
            cache.entries.push_front(program);
            0
        };
        cache.selected = Some(index);
        if key.grid.is_some() {
            crate::rdg::observe("forward geometry", &cache.entries[index].plan);
        }
        crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native && key.view.geometry
    }

    /// Bind the exact atlas writes and cluster packet before either the
    /// classifier or the forward consumer is encoded. Only independent late
    /// AO and clustering work may swap. Existing commands stay in place.
    pub(in crate::scene3d) fn bind_lighting(
        &mut self,
        shadow: Option<(&ShadowAtlas, &[AtlasWrite])>,
        lights: &wgpu::Buffer,
        masks: Option<u64>,
        queue_grid: bool,
        size: [u32; 2],
        workload: impl std::hash::Hash,
    ) -> bool {
        let cache = &mut self.frames.forward;
        let Some(selected) = cache.selected else {
            return true;
        };
        let mut key = cache.entries[selected].key;
        let first = if masks.is_some()
            && !queue_grid
            && !key.ao_first
            && (key.view.evaluate || key.view.soften)
            && crate::rdg::adaptive()
        {
            crate::specialization::Family::new(
                "cluster and AO order",
                1,
                ("clusters first", true),
                ("AO first", false),
            )
            .choose_frame(
                size,
                (
                    workload,
                    key.view.schedule_key(false),
                    key.view.lights,
                    key.view.samples,
                ),
            )
        } else {
            true
        };
        key.grid = Some(GridBinding {
            uniform: lights.size(),
            masks,
            first,
        });
        let observed = shadow.map(|(atlas, writes)| {
            let texture = atlas.depth.texture();
            let depth = Kind::Image {
                size: [texture.width(), texture.height()],
                format: texture.format(),
                mips: texture.mip_level_count(),
                layers: texture.depth_or_array_layers(),
            };
            (depth, atlas.packed.size(), writes)
        });
        let hit = cache.entries.iter().position(|p| {
            p.key.matches(key)
                && p.resident == cache.entries[selected].resident
                && p.geometry == cache.entries[selected].geometry
                && p.atlas
                    .as_ref()
                    .map(|a| (a.depth, a.bytes, a.writes.as_slice()))
                    == observed
        });
        let index = if let Some(i) = hit {
            i
        } else {
            let atlas = observed.map(|(depth, bytes, writes)| Atlas {
                depth,
                bytes,
                writes: writes.to_vec(),
            });
            let program = match Producers::bound(
                &cache.entries[selected].resident,
                key,
                atlas,
                cache.entries[selected].geometry.clone(),
            ) {
                Ok(p) => p,
                Err(error) => {
                    cache.clear();
                    tracing::warn!(%error,"failed to bind lighting resources to the forward graph");
                    return true;
                }
            };
            cache.entries.truncate(15);
            cache.entries.push_front(program);
            0
        };
        cache.selected = Some(index);
        crate::rdg::observe("forward dependencies", &cache.entries[index].plan);
        if let Some((Kind::Image { layers, .. }, bytes, writes)) = observed {
            crate::rdg::event(|| {
                serde_json::json!({"type":"shadow_bindings","cached":hit.is_some(),
                "layers":layers,"packed_bytes":bytes,"writes":writes.len()})
            });
        }
        crate::rdg::event(|| {
            serde_json::json!({"type":"forward_lighting","cached":hit.is_some(),
            "mask_bytes":masks,"uniform_bytes":lights.size(),"clusters_first":first})
        });
        first
    }

    pub(in crate::scene3d) fn plan_forward(
        &mut self,
        resident: &[RecordedRegion],
        view: Option<View>,
        mut selected: render_world::Plan,
        occlusion: Option<&OcclusionFrame>,
        surfaces: Option<&OpaqueSurfaces>,
        depth: &wgpu::TextureView,
    ) -> render_world::Plan {
        self.frames.forward.clear();
        let Some(view) = view else {
            return selected;
        };
        let key = Key {
            grid: None,
            // Screen and display passes are supplied by the actual shader
            // declarations below, never also by the approximate suffix.
            view: View {
                indirect: Indirect::Off,
                resolve: false,
                ..view
            },
            ao_first: selected.ao_first,
            geometry_first: selected.geometry_first,
            occlusion: occlusion.map(|a| (Kind::attachment(a.depth.texture()), a.map.size())),
            surfaces: surfaces.map(|s| {
                [
                    Kind::attachment(s.radiance.texture()),
                    Kind::attachment(depth.texture()),
                    Kind::attachment(s.data[0].texture()),
                    Kind::attachment(s.data[1].texture()),
                    Kind::attachment(s.data[2].texture()),
                ]
            }),
        };
        match self.frames.forward.select(resident, key) {
            Ok(prefix) => {
                (selected.ao_first, selected.geometry_first) = prefix.controls;
            }
            Err(e) => {
                tracing::warn!(%e,"declared forward resources cannot authorize early recording");
                selected.ao_first = false;
                selected.geometry_first = false;
            }
        }
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape() -> Key {
        let color = Kind::Attachment {
            size: [1920, 1080],
            format: wgpu::TextureFormat::Rgba16Float,
            samples: 1,
        };
        let depth = Kind::Attachment {
            size: [1920, 1080],
            format: wgpu::TextureFormat::Depth32Float,
            samples: 1,
        };
        Key {
            grid: None,
            view: View {
                geometry: true,
                shadow: true,
                depth: true,
                evaluate: true,
                soften: true,
                lights: 20,
                ..Default::default()
            },
            ao_first: true,
            geometry_first: true,
            occlusion: Some((depth, 4096)),
            surfaces: Some([color, depth, color, color, color]),
        }
    }

    #[test]
    fn rdg_forward_order_uses_selected_geometry_and_ao_before_shared_surfaces() -> Result<(), String>
    {
        let mut cache = Cache::default();
        let key = shape();
        let early = cache.select(&[], key)?;
        assert_eq!(early.controls, (true, true));
        let names = early
            .plan
            .passes
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                "Classify", "Prefix", "Emit", "Depth", "Evaluate", "Soften", "Shadow", "Clusters",
                "Forward"
            ]
        );
        let ids = early.attachments.ok_or("surface bindings")?;
        let mut joined = early.graph.clone();
        joined.pass(
            "SSR and GI",
            Pipe::Graphics,
            [ids[0].all(Access::Sample), ids[1].all(Access::Sample)],
            true,
        );
        let plan = joined.compile(false)?;
        let forward = early.plan.passes.last().ok_or("missing forward")?;
        assert!(forward.dependencies.contains(&5) && forward.dependencies.contains(&6));
        assert_eq!(plan.passes.last().unwrap().dependencies, [forward.index]);
        assert!(ids.iter().all(|&id| plan.lifetime(id).unwrap().imported));
        assert_eq!(cache.select(&[], key)?.attachments, Some(ids));
        let reweighted = Key {
            view: View {
                samples: 23,
                lights: 22,
                pcf: 12,
                ..key.view
            },
            ..key
        };
        assert_eq!(cache.select(&[], reweighted)?.attachments, Some(ids));
        let blocked = Key {
            view: View {
                world: true,
                ..key.view
            },
            ..key
        };
        assert!(cache.select(&[], blocked).is_err());
        assert!(cache.current().is_none());
        let normal = cache.select(
            &[],
            Key {
                geometry_first: false,
                ao_first: false,
                ..blocked
            },
        )?;
        assert_eq!(normal.controls, (false, false));
        assert_eq!(normal.plan.passes[0].name, "Shadow");
        assert_ne!(normal.attachments, Some(ids));
        Ok(())
    }

    #[test]
    fn rdg_forward_shadow_versions_preserve_cached_layers_and_packed_ranges() -> Result<(), String>
    {
        let key = shape();
        let atlas = |writes| Atlas {
            depth: Kind::Image {
                size: [256, 256],
                format: wgpu::TextureFormat::Depth32Float,
                mips: 1,
                layers: 4,
            },
            bytes: 8192,
            writes,
        };
        for updates in [
            vec![],
            vec![
                AtlasWrite::Depth {
                    layer: 1,
                    partial: true,
                },
                AtlasWrite::Depth {
                    layer: 3,
                    partial: false,
                },
                AtlasWrite::Packed {
                    bytes: 0..2048,
                    copied: true,
                },
                AtlasWrite::Packed {
                    bytes: 4096..8192,
                    copied: false,
                },
            ],
        ] {
            let active = !updates.is_empty();
            let prefix = Producers::build(&[], key, Some(atlas(updates)))?;
            let shadow = prefix
                .plan
                .passes
                .iter()
                .find(|p| p.name == "Shadow")
                .ok_or("no shadow pass")?;
            let forward = prefix.plan.passes.last().ok_or("missing forward")?;
            let writes = shadow
                .barriers
                .iter()
                .map(|b| (b.to, b.range.clone()))
                .collect::<Vec<_>>();
            if active {
                assert!(writes.contains(&(Access::DepthLoad, 1..2)));
                assert!(writes.contains(&(Access::DepthWrite, 3..4)));
                assert!(writes.contains(&(Access::CopyDst, 0..2048)));
                assert!(writes.contains(&(Access::StorageWrite, 4096..8192)));
            } else {
                assert!(writes.is_empty());
            }
            assert!(forward.barriers.iter().any(|b| b.to == Access::Sample));
            assert!(
                forward
                    .barriers
                    .iter()
                    .any(|b| b.to == Access::StorageRead && b.range.contains(&3000))
            );
        }
        assert!(
            Producers::build(
                &[],
                key,
                Some(atlas(vec![AtlasWrite::Depth {
                    layer: 4,
                    partial: false
                }]))
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn rdg_resident_world_reuses_only_the_bound_compute_schedule() -> Result<(), String> {
        let assemble = |size| {
            let mut g = FrameGraph::default();
            let args = g.resource("draw counters", Kind::Buffer { bytes: size }, true);
            g.pass(
                "visibility",
                Pipe::Compute,
                [args.all(Access::StorageWrite)],
                true,
            );
            g.pass("opaque", Pipe::Graphics, [args.all(Access::Indirect)], true);
            Ok::<_, String>(RecordedRegion {
                plan: g.compile(false)?.into(),
                prepared: 1,
            })
        };
        let first = assemble(64)?;
        let other = assemble(128)?;
        let mut cache = Cache::default();
        let key = Key {
            view: View {
                world: true,
                ..Default::default()
            },
            ao_first: false,
            geometry_first: false,
            ..shape()
        };
        let a = cache.select(std::slice::from_ref(&first), key)?;
        let attachment = a.attachments;
        let draw = a
            .plan
            .passes
            .iter()
            .find(|p| p.name == "Forward")
            .ok_or("no forward consumer")?;
        assert!(draw.dependencies.contains(&0));
        assert!(
            draw.barriers
                .iter()
                .any(|t| t.to == Access::Indirect && t.range == (0..64))
        );
        assert_eq!(cache.select(&[first], key)?.attachments, attachment);
        let b = cache.select(&[other], key)?;
        assert_ne!(b.attachments, attachment);
        assert!(
            b.plan
                .passes
                .iter()
                .flat_map(|p| &p.barriers)
                .any(|t| t.to == Access::Indirect && t.range == (0..128))
        );
        Ok(())
    }

    #[test]
    fn rdg_forward_grid_and_ao_live_ranges_match_the_packet() -> Result<(), String> {
        for first in [false, true] {
            let key = Key {
                geometry_first: false,
                ao_first: false,
                grid: Some(GridBinding {
                    uniform: 16384,
                    masks: Some(3840),
                    first,
                }),
                ..shape()
            };
            let p = Producers::build(&[], key, None)?;
            let id = |name: &str| {
                p.plan
                    .passes
                    .iter()
                    .position(|p| p.name == name)
                    .ok_or("missing pass")
            };
            let classify = id("Clusters")?;
            let copy = id("copy cluster masks")?;
            assert_eq!(id("clear cluster masks")? + 1, classify);
            assert_eq!(classify + 1, copy);
            assert_eq!(copy < id("Depth")?, first);
            assert!(p.plan.passes[copy].dependencies.contains(&classify));
            let draw = &p.plan.passes[id("Forward")?];
            assert!(draw.dependencies.contains(&copy));
            assert!(draw.barriers.iter().any(|b| b.to == Access::Uniform
                && b.from == Some(Access::CopyDst)
                && b.range == (12544..16384)));
            let raw = p
                .plan
                .resources
                .iter()
                .flatten()
                .find(|v| v.name == "AO raw samples")
                .ok_or("missing AO raw")?;
            assert_eq!((raw.first, raw.last), (id("Evaluate")?, id("Soften")?));
            let loaded = Producers::build(
                &[],
                Key {
                    grid: Some(GridBinding {
                        uniform: 16384,
                        masks: None,
                        first: true,
                    }),
                    view: View {
                        depth: false,
                        evaluate: false,
                        ..key.view
                    },
                    ..key
                },
                None,
            )?;
            assert!(
                !loaded
                    .plan
                    .passes
                    .iter()
                    .any(|p| p.name.contains("cluster") || p.name == "Clusters")
            );
            assert!(
                loaded
                    .plan
                    .resources
                    .iter()
                    .flatten()
                    .any(|v| v.name == "AO raw samples" && v.first == v.last && v.imported)
            );
        }
        Ok(())
    }

    #[test]
    fn rdg_forward_clean_ao_map_is_a_read_only_import() -> Result<(), String> {
        let key = shape();
        let prefix = Producers::build(
            &[],
            Key {
                view: View::default(),
                ao_first: false,
                geometry_first: false,
                ..key
            },
            None,
        )?;
        assert_eq!(prefix.plan.passes.len(), 1);
        let values = prefix
            .plan
            .resources
            .iter()
            .flatten()
            .find(|v| v.name == "AO visibility")
            .ok_or("missing AO import")?;
        assert!(values.imported && values.slot.is_none());
        assert_eq!(values.bytes, 4096);
        assert!(
            prefix.plan.passes[0]
                .barriers
                .iter()
                .any(|b| b.to == Access::StorageRead)
        );
        assert!(
            Producers::build(
                &[],
                Key {
                    occlusion: None,
                    ..key
                },
                None
            )
            .is_err()
        );
        Ok(())
    }
}
