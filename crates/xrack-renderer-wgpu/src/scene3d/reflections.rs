//! Prepare reflection probes and record the faces requested by this frame.

use super::*;

impl SceneRenderer {
    pub(crate) fn capture_reflections(
        &mut self,
        node: &Node,
        (device, queue, encoder): (&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder),
        (owner, texture_size): (effect_history::Owner<'_>, [u32; 2]),
        camera: Option<SceneCamera>,
        paint: crate::PaintContext<'_>,
        (additional, panels): (&BTreeSet<CaptureRead>, &[spatial_capture::Panel]),
    ) -> ReflectionFrame {
        let path = owner.path;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = node.properties.get("model")
        else {
            return ReflectionFrame::default();
        };
        if !model.has_spatial_reflections() && !has_scene_reflections(node) {
            return ReflectionFrame::default();
        }
        let plan_for = |requested| {
            CapturePlan::for_view(
                node,
                (
                    device,
                    self.postprocess.effects.formats,
                    &self.item_textures,
                ),
                (texture_size, [paint.bounds.width, paint.bounds.height]),
                camera,
                requested,
                (&self.sample_support, self.per_sample_shading),
            )
        };
        let definitions = match node.properties.get("scene-captures") {
            Some(xrack_runtime::PropertyRef::SceneCaptures(definitions))
                if !definitions.is_empty() =>
            {
                Some(definitions)
            }
            _ => None,
        };
        let mut plan = definitions.map(|_| plan_for(additional));
        let scene = self.scene.get_or_insert_with(|| {
            SceneGpu::new(
                device,
                queue,
                &self.item_textures,
                (
                    self.postprocess.effects.images.clone(),
                    self.postprocess.effects.projections.clone(),
                    self.native_anisotropy,
                ),
                (self.compute_instances, self.storage_geometry),
            )
        });
        let fade = xrack_runtime::scene3d::SceneLodFade::from_node(node);
        let mut jobs = BTreeMap::new();
        let mut collect = |camera: SceneCamera, material, renderables, models: &CaptureModels| {
            let layers = camera.layer_mask();
            let geometry = model.render_geometry(&camera, fade);
            let Some(probes) =
                viewport_reflections(node, Some(model), Some(&geometry), layers, true)
            else {
                return;
            };
            if !probes
                .iter()
                .any(|probe| matches!(probe.source, ReflectionSource::Scene(_)))
            {
                return;
            }
            let geometry = geometry.for_capture(model, layers, renderables, material, models);
            let Some(slots) = scene
                .environment
                .assignments(&probes, geometry.objects(), layers)
            else {
                return;
            };
            let visible = geometry.distance_visibility(camera.eye_position());
            let used = slots
                .iter()
                .enumerate()
                .filter(|&(index, _)| {
                    visible
                        .as_ref()
                        .is_none_or(|mask| mask.contains(index as u32))
                })
                .fold(0u16, |mask, (_, &slot)| mask | (1 << slot));
            for (index, probe) in probes.iter().enumerate() {
                if used & (1 << (index + 1)) != 0
                    && let ReflectionSource::Scene(capture) = probe.source
                {
                    jobs.entry((probe.capture_id(), probe.layers & layers))
                        .or_insert_with(|| (probe.clone(), capture));
                }
            }
        };
        if let Some(camera) = camera.filter(|_| !node.scene_internal_passes_disabled()) {
            let all_models = CaptureModels::default();
            collect(
                camera,
                None,
                CaptureRenderables::All,
                viewport_models(node).unwrap_or(&all_models),
            );
        }
        if let Some(plan) = &plan {
            for stage in &plan.stages {
                if !stage.target.geometry
                    && stage.draws_materials()
                    && stage.attachments() & (1 << CaptureAttachment::Color.index()) != 0
                {
                    for draw in stage.renderable_stages() {
                        if draw.renderables.includes_3d() {
                            collect(draw.camera, draw.material, draw.renderables, draw.models);
                        }
                    }
                }
            }
        }
        let mut captures = PreparedCaptures::default();
        if jobs.is_empty() {
            self.reflections.idle_view(owner);
            captures.plan = plan;
            return ReflectionFrame {
                captures,
                ..ReflectionFrame::default()
            };
        }
        let has_items = !self.item_textures.is_empty();
        let mut feed_names = Vec::with_capacity(jobs.len());
        let mut item_inputs = Vec::with_capacity(jobs.len());
        let mut panel_inputs = Vec::with_capacity(jobs.len());
        let mut sources = Vec::with_capacity(jobs.len());
        let jobs: Vec<_> = jobs.into_iter().collect();
        for ((index, layers), (probe, capture)) in &jobs {
            let (layers, capture) = (*layers, *capture);
            let filter = match node.properties.get("model") {
                Some(xrack_runtime::PropertyRef::SceneObjects(model)) if !panels.is_empty() => {
                    SceneCamera::reflection_face(probe.position, 0, layers)
                        .map(|camera| model.spatial_item_filter(&camera, None))
                }
                _ => None,
            };
            let probe_panels: spatial_capture::Panels = panels
                .iter()
                .filter(|panel| {
                    panel.layers & layers != 0
                        && filter
                            .as_ref()
                            .is_none_or(|filter| filter(&panel.name, &panel.source_name))
                })
                .cloned()
                .collect();
            let source = capture_node(node, layers, probe, !probe_panels.is_empty());
            panel_inputs.push(probe_panels);
            let mut feeds = BTreeSet::new();
            let mut item_names = BTreeSet::new();
            if !source.solid
                && (plan.is_some() || has_items)
                && !self
                    .reflections
                    .first_frame_ready((owner, index, layers), probe, capture)
                && let Some(face) = SceneCamera::reflection_face(probe.position, 0, layers)
            {
                // All cubemap faces share the same inputs and unmodified mesh LOD.
                feeds = material_sources(
                    &source.node,
                    Some(model),
                    device,
                    face,
                    (CaptureRenderables::All, false),
                    MaterialSourceModels::Reflection,
                    has_items.then_some(&mut item_names),
                )
                .iter()
                .filter_map(|read| {
                    if item_textures::is_published_request(read) {
                        Some(item_textures::published_capture_request(&self.item_textures, read)?.0)
                    } else {
                        read.builtin_read()
                            .filter(|read| read.attachment != CaptureAttachment::Stencil)
                            .or_else(|| read.resolve_sampled(definitions?))
                    }
                })
                .collect();
            }
            feed_names.push(feeds);
            item_inputs.push(
                item_names
                    .into_iter()
                    .filter_map(|name| {
                        let view = self.item_textures.get(&name)?.clone();
                        Some((name, view))
                    })
                    .collect(),
            );
            sources.push(source);
        }
        let roots: BTreeSet<_> = feed_names.iter().flatten().cloned().collect();
        if !roots.is_empty() {
            let requested: BTreeSet<_> = roots.union(additional).cloned().collect();
            let mut prepared = plan_for(&requested);
            let upstream = prepared.take_dependencies(&roots);
            captures.record_extensions(&upstream);
            // Render dependencies first without scene-derived reflections so
            // they cannot feed back into the cubemaps that consume them.
            captures.animated_effects |= self.draw_color_captures(
                node,
                CaptureContext {
                    synchronize_clock: false,
                    device,
                    queue,
                    encoder: &mut *encoder,
                    owner,
                    paint,
                    panels,
                },
                None,
                upstream,
                &mut captures.ready,
            );
            plan = Some(prepared);
        }
        captures.plan = plan;
        let mut reflections = std::mem::take(&mut self.reflections);
        let mut budget = reflections.frame_budget(owner, ProbeBudget::from_node(node));
        let mut order: Vec<_> = (0..jobs.len()).collect();
        if budget.limited() {
            order.sort_by_key(|&job| {
                let ((index, layers), _) = &jobs[job];
                (reflections.last_work((owner, index, *layers)), job)
            });
        }
        let mut needs_redraw = false;
        let mut pending = Vec::new();
        let mut cubes = Vec::with_capacity(jobs.len());
        for job in order {
            let ((index, layers), (probe, capture)) = &jobs[job];
            let layers = *layers;
            let feeds: CaptureViews = feed_names[job]
                .iter()
                .filter_map(|name| {
                    let view = captures
                        .ready
                        .get(name)
                        .or_else(|| item_textures::published_capture(&self.item_textures, name))?;
                    Some((name.clone(), view.clone()))
                })
                .collect();
            let prepared = reflections.prepare(
                (device, |retired: &wgpu::TextureView| {
                    if let Some(scene) = &mut self.scene {
                        scene
                            .environment
                            .retain_captured_bindings(|view| view != retired);
                    }
                }),
                reflection_capture::ProbeInputs {
                    scene: &sources[job],
                    feeds: &feeds,
                    items: &item_inputs[job],
                    panels: &panel_inputs[job],
                },
                (owner, index, layers),
                probe,
                *capture,
                &mut budget,
            );
            needs_redraw |= prepared.needs_redraw;
            if budget.tracks_window_work() && !prepared.pending.is_empty() {
                budget.note_pending_work(&prepared.pending);
                pending.push(prepared.pending);
            }
            if let Some(step) = prepared.step {
                if !step.faces.is_empty() {
                    self.stats.reflection_last_face_size = step.cube.size();
                }
                let particle_camera = (!step.faces.is_empty())
                    .then(|| step.camera(0, layers))
                    .flatten();
                let lod = particle_camera.as_ref().and_then(|camera| {
                    match step.scene.properties.get("model") {
                        Some(xrack_runtime::PropertyRef::SceneObjects(model))
                            if model.has_subtree_lods() =>
                        {
                            Some(model.render_geometry(
                                camera,
                                xrack_runtime::scene3d::SceneLodFade::from_node(&step.scene),
                            ))
                        }
                        _ => None,
                    }
                });
                let particle_draw = particle_camera
                    .as_ref()
                    .and_then(|camera| ParticleDraw::sample(&step.scene, camera, lod.as_deref()));
                let mut particle_batches =
                    particle_draw
                        .as_ref()
                        .zip(particle_camera)
                        .map(|(draw, camera)| {
                            let weighted = draw.has_model_transparency()
                                || step.scene.boolean("order-independent-transparency", false);
                            let batches = self.particles.prepare(
                                draw,
                                (device, queue, encoder),
                                (camera.layer_mask(), None, lod.as_deref()),
                                (weighted, step.scene.boolean("shadows", false)),
                            );
                            self.stats.particle_reflection_instances += batches
                                .models
                                .iter()
                                .map(|batch| u64::from(batch.count))
                                .sum::<u64>();
                            self.stats.particle_reflection_sprite_batches +=
                                (batches.direct.len() + batches.weighted.len()) as u64;
                            (
                                self.stats.particle_trail_dispatches,
                                self.stats.particle_trail_allocations,
                            ) = self.particles.trail_work();
                            batches
                        });
                let empty = CaptureViews::new();
                let face_inputs = if let Some(frozen) = &step.frozen_inputs {
                    &frozen.feeds.views
                } else if step.use_feeds {
                    &feeds
                } else {
                    &empty
                };
                let panels: Vec<_> = step.panels.iter().collect();
                for face in step.faces.clone() {
                    let face_view = step.cube.face(face);
                    let face_camera = step.camera(face as usize, layers);
                    let view =
                        face_camera
                            .zip(particle_batches.as_mut())
                            .and_then(|(camera, batches)| {
                                let weight = if batches.weighted.is_empty() {
                                    0.0
                                } else {
                                    transparency_weight_scale(&camera)
                                };
                                self.particles.reflection_view(
                                    (device, encoder),
                                    batches,
                                    camera,
                                    weight,
                                )
                            });
                    if view.is_some()
                        && let Some(batches) = &particle_batches
                    {
                        self.stats.particle_reflection_sprite_draws +=
                            (batches.direct.len() + batches.weighted.len()) as u64;
                    }
                    self.stats.particle_sort_dispatches = self.particles.sort_dispatches();
                    self.stats.particle_view_uploads = self.particles.view_uploads();
                    self.stats.particle_lighting_uploads = self.particles.lighting_uploads();
                    let face_particles = particle_draw.as_ref().zip(particle_batches.as_ref()).map(
                        |(draw, batches)| ReflectionParticles {
                            draw,
                            batches,
                            view: view.as_ref(),
                        },
                    );
                    let size = [step.cube.size(); 2];
                    self.draw_target(
                        &step.scene,
                        GpuPaintContext {
                            paint,
                            device,
                            encoder: &mut *encoder,
                            target: face_view,
                            size,
                            format: HDR_FORMAT,
                        },
                        queue,
                        path,
                        face_camera,
                        DrawTarget {
                            cubes: &[],
                            captures: face_inputs,
                            panels: &panels,
                            output: Destination::Reflection {
                                particles: face_particles,
                                items: step.frozen_inputs.as_ref().map(|frozen| &frozen.items),
                            },
                        },
                    );
                }
                let passes = reflections.prefilter(device, encoder, &step);
                self.stats.reflection_cubemap_updates = self
                    .stats
                    .reflection_cubemap_updates
                    .saturating_add(u64::from(step.complete));
                self.stats.reflection_capture_faces = self
                    .stats
                    .reflection_capture_faces
                    .saturating_add(step.faces.len() as u64);
                self.stats.reflection_capture_texels = self
                    .stats
                    .reflection_capture_texels
                    .saturating_add(step.capture_texels);
                self.stats.reflection_prefilter_passes = self
                    .stats
                    .reflection_prefilter_passes
                    .saturating_add(passes);
                self.stats.reflection_prefilter_texels = self
                    .stats
                    .reflection_prefilter_texels
                    .saturating_add(step.filter_texels);
            }
            if let Some(cube) = prepared.output {
                cubes.push(ProbeCube {
                    key: (index.clone(), layers),
                    cube,
                });
            }
        }
        cubes.sort_unstable_by(|left, right| left.key.cmp(&right.key));
        reflections.store_budget(owner, budget, &pending);
        self.reflections = reflections;
        ReflectionFrame {
            cubes,
            needs_redraw,
            captures,
        }
    }
}
