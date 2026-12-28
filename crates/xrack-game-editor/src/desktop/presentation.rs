//! Project document and play state into Studio models, viewports and effects.
use super::{
    BTreeMap, Color, Editor, Entry, Marker, Studio, actor_effect, dimensions, district, materials,
    play, route_screen, spatial, workbench, world,
};

use crate::studio_ui::{ActorStamp, ArtLayer, AtlasSheet, PlayerView};
crate::board_projection!(AtlasSheet, ActorStamp, ArtLayer, PlayerView);

/// Show the running simulation first, then an unfinished drag, then the saved edit history.
fn displayed_map<'a>(
    session: Option<&'a play::Session>,
    drag: Option<&'a (u32, super::WorldMap)>,
    document: &'a super::WorldMap,
) -> &'a super::WorldMap {
    if let Some(session) = session {
        &session.scene
    } else {
        drag.map_or(document, |(_, draft)| draft)
    }
}

/// The marker pass projects all three lists from the same camera and play time.
struct SceneRows {
    markers: Vec<Marker>,
    effects: Vec<crate::studio_ui::FxLayer>,
    lamps: Vec<crate::studio_ui::SceneLamp>,
}
impl Editor {
    pub(super) fn draw(&mut self, ui: &mut Studio, simulation_only: bool) {
        if self.devtools.is_some() {
            self.refresh_devtools(ui);
        }
        if let Err(error) = self.show_project_hud(ui) {
            ui.set_failed(true);
            ui.set_notice(error.to_string());
        }
        self.sync_viewport(ui);
        ui.set_cell_scope(self.file.cell_session().map_or_else(String::new, |s| {
            s.cells()
                .iter()
                .take(4)
                .map(|[x, z]| format!("({x}, {z})"))
                .collect::<Vec<_>>()
                .join("  ")
        }));
        self.show_details_window(ui);
        self.draw_motion_regions(ui);
        self.draw_tools(ui);
        let hit = self.show_breakpoint(ui);
        let simulation_only = simulation_only && !hit;
        let source = self.source_cell();
        let temporary = self
            .session
            .as_ref()
            .and_then(|s| s.preview_dir.as_ref())
            .map(|d| d.path().join("preview.xrscene"));
        let map_path = temporary.as_deref().unwrap_or(self.file.path());
        if let Some(session) = self.session.as_mut()
            && session.scene.scene.scenery.is_some()
        {
            let revision = session.runtime.app.world.revision();
            if !self.streamed.0.same_world(revision) {
                self.streamed = (revision, Default::default());
            }
            if let Err(e) = self.streamed.1.update(
                ui,
                world::ScenerySource {
                    scene: &session.scene,
                    registry: self.inspector.registry(),
                    assets: &self.assets,
                    path: map_path,
                },
                &mut session.runtime,
                source,
            ) {
                ui.set_scenery_error(e.to_string());
            }
        } else if !ui.get_terrain_tiles().is_empty()
            || !ui.get_static_ids().is_empty()
            || ui.get_distant_count() != 0
            || ui.get_deferred_cells() != 0
            || ui.get_scenery_pending() != 0
            || !ui.get_scenery_error().is_empty()
        {
            ui.set_terrain_tiles(vec![]);
            ui.set_scenery_pending(0);
            ui.set_static_ids(vec![]);
            ui.set_distant_batches(vec![]);
            ui.set_distant_count(0);
            ui.set_scenery_error(String::new());
            ui.set_high_tiles(0);
            ui.set_middle_tiles(0);
            ui.set_hlod_saved(0);
            ui.set_resident_kib(0);
            ui.set_deferred_cells(0);
            ui.set_cooked_proxies(0);
            ui.set_material_proxies(0);
        }
        self.sync_isolation(ui);
        self.draw_layers(ui);
        self.draw_groups(ui, simulation_only);
        self.draw_paint(ui);
        let graph_before = (self.panels.graph.node, self.panels.graph.wire);
        self.draw_panel(ui);
        let motion_selection_changed = self.panels.mode == 6
            && graph_before != (self.panels.graph.node, self.panels.graph.wire);
        self.show_functions(ui);
        if hit {
            ui.invoke_show_xr_hit();
        }
        self.plugin_panel(ui);
        self.show_packages(ui);
        let film_time = self.film_time();
        let camera = self
            .session
            .as_ref()
            .filter(|_| self.preview)
            .and_then(|s| s.follow_view([720., 480.]))
            .unwrap_or_else(|| self.camera_drag.unwrap_or(self.camera));
        let [ex, ey, ez] = camera.eye();
        let [cx, cy, cz] = camera.center();
        ui.set_eye_x(ex);
        ui.set_eye_y(ey);
        ui.set_eye_z(ez);
        ui.set_aim_x(cx);
        ui.set_aim_y(cy);
        ui.set_aim_z(cz);
        ui.set_view_height(camera.height());
        let (w, _, scale) = dimensions(self.doc.current());
        let cell = self
            .doc
            .current()
            .scene
            .terrain
            .as_ref()
            .map_or(0.4, |t| w / scale / t.size()[0] as f64);
        ui.set_plant_pixels(camera.pixels_per_unit() / scale);
        ui.set_brush_pixels((cell * camera.pixels_per_unit()).clamp(1., 36.));
        ui.set_perspective(camera.perspective());
        ui.set_camera_fov(camera.field_of_view());
        let (w, h) = self.publish_document(ui, simulation_only);
        let map = displayed_map(
            self.session.as_ref(),
            self.drag.as_ref(),
            self.doc.current(),
        );
        self.draw_transform(ui, map);
        ui.set_indirect_mode(match map.scene.indirect_light {
            xrack_game::authoring::IndirectLighting::Off => 0,
            xrack_game::authoring::IndirectLighting::Balanced => 1,
            xrack_game::authoring::IndirectLighting::High => 2,
        });
        if self.session.is_none() {
            self.foot_locks.clear();
            self.mix_grids = Default::default();
        }
        let (speaker, beat, prompt, yes, no) = self
            .session
            .as_ref()
            .and_then(|s| s.current_dialogue())
            .unwrap_or_default();
        ui.set_dialogue_id(speaker.into());
        ui.set_dialogue_beat(beat.into());
        ui.set_dialogue_text(prompt.into());
        ui.set_dialogue_yes(yes.into());
        ui.set_dialogue_no(no.into());
        ui.set_playing(self.session.is_some());
        self.present_replay(ui, simulation_only);
        ui.set_can_keep_spawn(
            self.peer.is_none()
                && self.session.as_ref().is_some_and(|s| {
                    s.preview_dir.is_none()
                        && self.selected.and_then(|id| s.prototype(id)).is_some()
                }),
        );
        ui.set_paused(
            self.session
                .as_ref()
                .is_some_and(|s| s.runtime.app.paused()),
        );
        if let Some(session) = &self.session {
            ui.set_play_tick(session.runtime.app.time().tick as i64);
            ui.set_rigid_count(session.runtime.app.host.body_count() as i64);
        } else {
            ui.set_map_w(w as i64);
            ui.set_map_h(h as i64);
            ui.set_object_total(map.objects.len() as i64);
            ui.set_model_total(self.assets.len() as i64);
            ui.set_linked_prefab(
                self.selected
                    .is_some_and(|id| map.scene.parent(id).is_some()),
            );
        }
        if self.properties {
            if !simulation_only
                || motion_selection_changed
                || self.session.as_ref().is_some_and(|s| s.live)
            {
                let targets = self.selected.map(|id| self.targets(id)).unwrap_or_default();
                self.inspector
                    .show(ui, map, self.selected, &targets, self.session.as_ref());
            }
        } else {
            let selected = self
                .selected
                .and_then(|id| map.objects.iter().find(|p| p.id == id));
            ui.set_inspector_parent(if self.session.is_none() {
                selected.map_or(-1, |p| i64::from(map.scene.parent_id(p.id).unwrap_or(0)))
            } else {
                -1
            });
            ui.set_inspector(
                selected
                    .map(|p| {
                        if let Some([x, y, z]) =
                            self.session.as_ref().and_then(|s| s.position(p.id))
                        {
                            return format!(
                                "#{}   {}\nX {x:.2}     Z {z:.2}\nY {y:.2}",
                                p.id, p.kind
                            );
                        }
                        format!("#{}   {}\nX {}    Z {}", p.id, p.kind, p.at[0], p.at[1])
                    })
                    .unwrap_or_default(),
            );
        }
        if !simulation_only || self.session.is_none() {
            ui.set_placing(self.placing);
            let mut path = String::new();
            let mut knots = Vec::new();
            if self.properties
                && self.inspector.name() == "Patrol"
                && self.session.is_none()
                && let Some(obj) = self
                    .selected
                    .and_then(|id| map.objects.iter().find(|p| p.id == id))
                && let Some(patrol) = play::patrol(map, obj.id)
            {
                use std::fmt::Write;
                let [x, y, z] = play::position(map, obj);
                let project = |x, z| route_screen(self.preview, camera, [x, y, z]);
                let [sx, sy] = project(x, z);
                let _ = write!(path, "M{sx:.2} {sy:.2}");
                for (i, p) in patrol.points.iter().enumerate() {
                    let [px, py] = project(x + f64::from(p.x), z + f64::from(p.z));
                    let _ = write!(path, " L{px:.2} {py:.2}");
                    knots.push(crate::studio_ui::Knot {
                        x: px,
                        y: py,
                        label: (i + 1).to_string(),
                        active: self.inspector.page() == i + 1,
                    });
                }
                if patrol.closed() {
                    path.push_str(" Z");
                }
            }
            ui.set_route_path(path);
            ui.set_knots(knots);
        }
        if !simulation_only {
            ui.set_dirty(self.doc.dirty() || self.levels.imported);
        }
        if !simulation_only {
            ui.set_unsaved(if self.can_leave() {
                0
            } else {
                self.pending_changes() as i64
            });
        }
        ui.set_recoverable(self.work.recoverable);
        self.sync_label(ui);
        ui.set_linking(self.linking);
        ui.set_preview(self.preview);
        let region = self.region();
        let selected_position = self
            .selected
            .and_then(|id| map.objects.iter().find(|p| p.id == id))
            .filter(|p| region.contains(p.at))
            .map(|p| play::position(map, p));
        self.deck.publish(
            ui,
            &self.projection_model,
            selected_position.filter(|_| {
                !self
                    .selected
                    .is_some_and(|id| self.layer_tools.hidden.contains(&id))
            }),
        );
        #[cfg(feature = "studio_live")]
        if ui.get_projections() != self.projection_model.snapshot() {
            ui.set_projections(self.projection_model.snapshot());
        }
        let joint = selected_position.and_then(|_| self.joint_handle(map));
        let rotating = self.tool == 1
            && self
                .selected
                .is_some_and(|id| map.transform3d(id).ok().flatten().is_some());
        let pivot = if rotating {
            self.selected
                .and_then(|id| spatial::pivot(map, id, &self.targets(id), self.gizmo()).ok())
        } else {
            joint.map(|v| v.0).or(selected_position)
        };
        ui.set_rotation_rings(rotating);
        ui.set_joint_path(if let (Some(start),Some((anchor,end)))=(selected_position,joint)
            && [start,anchor,end].iter().all(|p|(0.01..=1000.).contains(&camera.depth(*p))) {
            let mut start=start;
            start[1]+=self.selected.and_then(|id|play::collider(map,id)).map_or(0.,|c|c.extent());
            let [[x,y],[a,b],[u,v]]=[start,anchor,end].map(|p|camera.project(p));
            format!("M{x:.2} {y:.2} L{a:.2} {b:.2} L{u:.2} {v:.2} M{a:.2} {:.2} l6 6 l-6 6 l-6 -6 Z",b-6.)
        } else {String::new()});
        let origin = pivot
            .filter(|p| (0.01..=1000.).contains(&camera.depth(*p)))
            .map(|p| camera.project(p));
        ui.set_axes(
            (0..3)
                .map(|i| {
                    let at = pivot.unwrap_or(camera.center());
                    let [x, y] = if let Some(id) = self.selected
                        && joint.is_none()
                    {
                        camera.direction_handle(at, self.gizmo().direction(map, id, i))
                    } else {
                        camera.handle_at(at, i)
                    };
                    crate::studio_ui::AxisArrow {
                        dx: x,
                        dy: y,
                        letter: ["X", "Y", "Z"][i].into(),
                        tint: Color([0xff8975ff, 0x7cf5acff, 0x80bcffff][i]),
                        line: if rotating {
                            super::picking::Ring::new(
                                map,
                                self.selected.unwrap_or_default(),
                                self.gizmo(),
                                camera,
                                at,
                                i,
                            )
                            .path()
                        } else {
                            format!("M40 40 L{:.2} {:.2}", 40. + x, 40. + y)
                        },
                    }
                })
                .collect(),
        );
        ui.set_axis_visible(
            origin.is_some()
                && !self
                    .selected
                    .is_some_and(|id| self.layer_tools.hidden.contains(&id))
                && self.preview
                && self.session.is_none()
                && (self.tool == 0 || rotating),
        );
        let [ax, ay] = origin.unwrap_or_default();
        ui.set_axis_x(ax);
        ui.set_axis_y(ay);
        ui.set_snapping(self.work.snap);
        region.draw(ui, map, self.preview, camera);
        self.forest.show(
            ui,
            map,
            world::Frame {
                region,
                source,
                playing: self.session.is_some(),
                proxies: self.world_view.proxies,
                path: temporary.as_deref().unwrap_or(self.file.path()),
                assets: &self.assets,
            },
        );
        ui.set_filtering_world(matches!(
            region,
            district::Region::Only(_)
                | district::Region::Except(_)
                | district::Region::Camera(..)
                | district::Region::Group { .. }
        ));
        if ui.get_landscape() && ui.get_ground_mode() == 1 {
            let name = xrack_game::foliage::Species::ALL
                .get(ui.get_species() as usize)
                .and_then(|s| map.scene.foliage_meshes.get(s));
            ui.set_foliage_model(name.cloned().unwrap_or_else(|| "Built-in model".into()));
        }
        if ui.get_landscape() && ui.get_ground_mode() == 2 {
            self.world_view.overview(ui, map, source, region);
            self.show_bookmarks(ui, map);
        }
        ui.set_material_copied(self.copied_material.is_some());
        let parent = self
            .selected
            .and_then(|id| materials::instance(map, id))
            .and_then(|instance| instance.source.id());
        ui.set_parent_material(parent.map_or(0, i64::from));
        ui.set_can_instance(self.copied_parent.is_some_and(|(scene, id)| {
            scene == self.levels.index
                && self.selected != Some(id)
                && map
                    .scene
                    .components(id)
                    .is_some_and(|v| v.contains_key("MaterialGraph"))
        }));
        self.surfaces.refresh(ui, map, self.selected, &self.images);
        if self.panels.mode != 9 || !ui.get_graph_attached() || parent.is_some() {
            ui.set_node_solo(false);
        } else if ui.get_node_solo()
            && let Some(id) = self.selected
            && let Err(e) = materials::preview(ui, map, id, &self.images)
        {
            ui.set_node_finish(Default::default());
            ui.set_node_code(String::new());
            ui.set_node_stats(e.to_string());
        }
        ui.set_texture_count(self.images.len() as i64);
        self.publish_scene(ui, camera, region, film_time, simulation_only);
    }

    fn publish_scene(
        &mut self,
        ui: &mut Studio,
        camera: super::OrbitRig,
        region: district::Region,
        film_time: Option<f64>,
        simulation_only: bool,
    ) {
        let SceneRows {
            mut markers,
            effects,
            mut lamps,
        } = self.project_scene(ui, camera, region, film_time);
        let map = displayed_map(
            self.session.as_ref(),
            self.drag.as_ref(),
            self.doc.current(),
        );
        let time = self.session.as_ref().map_or(
            xrack_game::FixedTime {
                tick: 0,
                delta: std::time::Duration::from_millis(20),
            },
            |session| session.runtime.app.time(),
        );
        if lamps.len() > 127 {
            let eye = camera.center();
            let near = |l: &crate::studio_ui::SceneLamp| {
                (l.x - eye[0]).powi(2) + (l.y - eye[1]).powi(2) + (l.z - eye[2]).powi(2)
            };
            lamps.sort_by(|a, b| near(a).total_cmp(&near(b)));
            lamps.truncate(127);
        }
        self.resident_view
            .sync(ui, map, &mut markers, time, &lamps, camera.center());
        if ui.get_scene_lamps() != lamps {
            ui.set_scene_lamps(lamps);
        }
        if self.drag.is_none() {
            self.pick_meshes = if self.preview && self.session.is_none() {
                markers
                    .iter()
                    .filter_map(super::picking::Mesh::from_row)
                    .collect()
            } else {
                Default::default()
            };
        }
        let mut shapes = Vec::new();
        if self.preview {
            if self.colliders {
                match super::tuning::collision::volumes::overlay(map, self.session.as_ref()) {
                    Ok(overlay) => shapes = overlay,
                    Err(e) => {
                        ui.set_failed(true);
                        ui.set_notice(e.to_string());
                    }
                }
            }
            self.detail_guides(ui, &markers, &mut shapes);
        }
        if ui.get_sensor_shapes() != shapes {
            ui.set_sensor_shapes(shapes);
        }
        if !self.preview && self.colliders {
            match super::tuning::collision::preview::overlay(
                map,
                self.inspector.registry(),
                self.session.as_ref(),
            ) {
                Ok(lines) => ui.set_collision_lines(lines),
                Err(err) => {
                    ui.set_collision_lines(Default::default());
                    ui.set_failed(true);
                    ui.set_notice(err.to_string());
                }
            }
        } else if !simulation_only {
            ui.set_collision_lines(Default::default());
        }
        if !self.preview && ui.get_has_art() {
            let [x, z, zoom] = self.session.as_ref().map_or([0.; 3], crate::board::focus);
            ui.set_board_focus_x(x);
            ui.set_board_focus_z(z);
            ui.set_board_zoom(zoom);
            self.board.update(time.tick);
            let poses = markers.iter().map(|m| crate::board::Pose {
                id: m.actor_key as u32,
                position: [m.x, m.z],
                tint: m.tint,
                selected: m.chosen && self.session.is_none(),
            });
            let actors = self
                .board
                .actors(map, &self.images, self.session.as_ref(), poses);
            #[cfg(not(feature = "studio_live"))]
            {
                let ids = actors
                    .iter()
                    .map(|s| (self.levels.index, s.actor.id))
                    .collect();
                if let Err(e) = self
                    .stamps
                    .update(ids, actors.into_iter().map(project_stamp).collect())
                {
                    ui.set_failed(true);
                    ui.set_notice(e);
                }
            }
            #[cfg(feature = "studio_live")]
            ui.set_stamps(actors.into_iter().map(project_stamp).collect());
        }
        ui.set_points(markers);
        if !effects.is_empty() || !ui.get_effects().is_empty() {
            ui.set_effects(effects);
        }
    }
    fn project_scene(
        &mut self,
        ui: &mut Studio,
        camera: super::OrbitRig,
        region: district::Region,
        film_time: Option<f64>,
    ) -> SceneRows {
        let map = displayed_map(
            self.session.as_ref(),
            self.drag.as_ref(),
            self.doc.current(),
        );
        let mut effects = Vec::new();
        let mut lamps = vec![];
        let effect_time = self
            .session
            .as_ref()
            .map_or(0.85, play::Session::display_time);
        let cameras = self.session.as_ref().map_or_else(Vec::new, |s| {
            s.player_views([720, 480])
                .into_iter()
                .map(project_view)
                .collect()
        });
        if ui.get_player_views() != cameras {
            ui.set_player_views(cameras);
        }
        ui.set_effect_time(film_time.map_or(effect_time, |f| f / 30.));
        if let Some(s) = &self.session {
            self.foot_locks.retain_live(s);
        }
        let markers: Vec<Marker> = {
            // Streamed rows have their own lightweight map. Budgets belong
            // to the enclosing level, even while a cell is mounted.
            let gpu_models = &map.scene.gpu_models;
            // Keep the outliner complete. Only stage visible spatial markers
            // for large single-camera views. Lights, effects and cinematic
            // tracks can contribute to pixels outside their origin bounds.
            let cull =
                self.preview && !ui.get_quad() && film_time.is_none() && map.objects.len() > 4096;
            let frame = if cull && self.session.is_none() {
                map.scene_frame().ok()
            } else {
                None
            };
            map.objects
                .iter()
                .filter(|p| self.session.is_some() || !self.layer_tools.hidden.contains(&p.id))
                .filter(|p| {
                    if !cull
                        || self.selected == Some(p.id)
                        || self.selected_set.contains(&p.id)
                        || self
                            .session
                            .as_ref()
                            .is_some_and(|s| s.cinematic_track(p.id).is_some())
                    {
                        return true;
                    }
                    let Some(data) = map.scene.components(p.id) else {
                        return true;
                    };
                    if !data.contains_key(xrack_game::scene::TRANSFORM)
                        || ["SceneLight", "ParticleEffect", "XRack"]
                            .iter()
                            .any(|key| data.contains_key(*key))
                    {
                        return true;
                    }
                    let Some(matrix) = self
                        .session
                        .as_ref()
                        .and_then(|s| s.display_pose(p.id))
                        .or_else(|| frame.as_ref()?.objects.get(&p.id).map(|v| v.world))
                    else {
                        return true;
                    };
                    let pos = matrix.origin();
                    let radius = [matrix.basis_x(), matrix.basis_y(), matrix.basis_z()]
                        .into_iter()
                        .map(|v| v.x.hypot(v.y).hypot(v.z))
                        .fold(1., f64::max)
                        * 4.;
                    camera.sphere_visible([pos.x, pos.y, pos.z], radius)
                })
                .filter(|p| {
                    region.contains(p.at) || self.drag.as_ref().is_some_and(|(id, _)| *id == p.id)
                })
                .filter(|p| {
                    match &self.session {
                        Some(session) => session
                            .cinematic_track(p.id)
                            .and_then(|(track, at)| track.placement(at)),
                        None => film_time.and_then(|at| {
                            map.scene
                                .cinematic
                                .as_ref()?
                                .actors
                                .get(&p.id)?
                                .placement(at)
                        }),
                    }
                    .is_none_or(|v| v.visible)
                })
                .map(|p| (map, p, None))
                .chain(
                    self.session
                        .iter()
                        .filter(|s| s.scene.scene.scenery.is_some())
                        .flat_map(|_| self.streamed.1.items())
                        .map(|(rows, p, e)| (rows, p, Some(e))),
                )
                .map(|(map, p, static_entity)| {
                    let [x, alt, z] = self
                        .session
                        .as_ref()
                        .and_then(|s| {
                            if let Some(e) = static_entity {
                                let at = s
                                    .runtime
                                    .app
                                    .world
                                    .get::<xrack_game::transform::GlobalTransform>(e)?
                                    .sample(s.runtime.app.time().tick, s.display_alpha())
                                    .origin();
                                Some([at.x, at.y, at.z])
                            } else {
                                s.display_position(p.id).map(|position| {
                                    if let Some((id, [x, z])) = self.predicted
                                        && id == p.id
                                    {
                                        [x, position[1], z]
                                    } else {
                                        position
                                    }
                                })
                            }
                        })
                        .unwrap_or_else(|| play::position(map, p));
                    let track = if let Some(session) = &self.session
                        && static_entity.is_none()
                    {
                        session.cinematic_track(p.id)
                    } else {
                        film_time.and_then(|at| {
                            Some((map.scene.cinematic.as_ref()?.actors.get(&p.id)?, at))
                        })
                    };
                    let channels = xrack_game::view::cinematic::Channels::sample(track);
                    let stage = track.and_then(|(track, at)| track.placement(at));
                    let [x, alt, z] = stage.map_or([x, alt, z], |s| s.position);
                    if let Some(effect) =
                        actor_effect(map, p.id, self.session.as_ref(), static_entity)
                    {
                        workbench::effects::append(&mut effects, &effect, [x, alt, z]);
                    }
                    let chosen = self.drag.as_ref().map(|(key, _)| *key).or(self.selected)
                        == Some(p.id)
                        || self.selected_set.contains(&p.id);
                    let actor = self
                        .session
                        .as_ref()
                        .and_then(|s| Some((&s.runtime.app.world, s.entity(p.id)?)));
                    if let Some(lamp) = actor
                        .and_then(|(world, e)| world.get::<play::SceneLight>(e).copied())
                        .or_else(|| play::read::<play::SceneLight>(map, p.id, "SceneLight"))
                        .map(|lamp| match track {
                            Some((t, at)) if actor.is_none() => {
                                t.preview("SceneLight", &lamp, at).unwrap_or(lamp)
                            }
                            _ => lamp,
                        })
                        .filter(|l| l.enabled && channels.power.unwrap_or(l.energy as f64) > 0.)
                    {
                        let [r, g, b] = lamp.rgb;
                        lamps.push(crate::studio_ui::SceneLamp {
                            x,
                            y: alt + f64::from(lamp.height_cm) * 0.01,
                            z,
                            rgb: Color(u32::from_be_bytes([r, g, b, 255])),
                            power: channels.power.unwrap_or(f64::from(lamp.energy) * 0.01),
                            radius: channels.radius.unwrap_or(f64::from(lamp.radius_cm) * 0.01),
                        });
                    }
                    let appearance = actor
                        .and_then(|(world, e)| world.get::<play::Appearance>(e).copied())
                        .unwrap_or_else(|| {
                            let initial = play::appearance(map, p.id);
                            track
                                .and_then(|(t, at)| t.preview("Appearance", &initial, at).ok())
                                .unwrap_or(initial)
                        });
                    let output = self.session.as_ref().and_then(|s| s.actors.get(p.id));
                    let appearance = output.map_or(appearance, |out| out.apply(appearance));
                    let mut spatial =
                        spatial::visual_pose(map, p.id, self.session.as_ref(), static_entity);
                    // Explicit script commands override only the requested visual channels.
                    if let (Some(out), Some(pose)) = (output, spatial.as_mut()) {
                        if let Some((yaw, scale)) = out.pose {
                            pose.yaw = yaw.into();
                            [pose.scale_x, pose.scale_y, pose.scale_z] =
                                [f64::from(scale) * 0.01; 3];
                        }
                        if let Some((pitch, roll)) = out.tilt {
                            pose.pitch = pitch.into();
                            pose.roll = roll.into();
                        }
                    }
                    let axis_scale = spatial.map_or_else(
                        || xrack_runtime::scene3d::Vector3D::new(1., 1., 1.),
                        |pose| {
                            xrack_runtime::scene3d::Vector3D::new(
                                pose.scale_x,
                                pose.scale_y,
                                pose.scale_z,
                            )
                        },
                    );
                    let size_factor = stage.map_or_else(
                        || {
                            if spatial.is_some() {
                                1.
                            } else {
                                f64::from(appearance.scale) * 0.01
                            }
                        },
                        |s| s.scale,
                    );
                    let pitch = spatial.map_or(f64::from(appearance.pitch), |v| v.pitch);
                    let roll = spatial.map_or(f64::from(appearance.roll), |v| v.roll);
                    let seconds = actor
                        .and_then(|(w, e)| w.get::<xrack_game::play::LocalStep>(e))
                        .and_then(|local| {
                            self.session.as_ref().map(|s| {
                                local.tick as f64 * s.runtime.app.time().delta.as_secs_f64()
                            })
                        })
                        .unwrap_or_else(|| {
                            self.session
                                .as_ref()
                                .map_or(0., play::Session::display_time)
                        });
                    let yaw = (spatial.map_or(f64::from(appearance.yaw), |v| v.yaw)
                        + seconds * f64::from(appearance.spin))
                        % 360.;

                    let yaw = stage.map_or(yaw, |s| s.yaw);
                    let collider = play::collider(map, p.id);
                    let radius = collider.map_or(0., |c| c.extent());
                    let visual = actor
                        .and_then(|(world, e)| world.get::<play::Visual>(e).cloned())
                        .or_else(|| play::visual(map, p.id));
                    let surface = self.surfaces.get(p.id);
                    let tint = if let Some(mat) = surface {
                        u32::from_be_bytes([mat.swatch[0], mat.swatch[1], mat.swatch[2], 255])
                    } else if let Some(v) = &visual {
                        u32::from_be_bytes([v.tint[0], v.tint[1], v.tint[2], 255])
                    } else if chosen {
                        0xffce74ff
                    } else {
                        match p.kind.as_str() {
                            "oak" | "wood" => 0x58cf9bff,
                            "spawn" => 0x63beffff,
                            "goal" => 0xfe876eff,
                            _ => 0xb59defff,
                        }
                    };
                    let model_key = visual
                        .as_ref()
                        .and_then(|v| v.model.key())
                        .unwrap_or(&p.kind);
                    let model = self
                        .assets
                        .get(model_key)
                        .map(|base| {
                            self.edited_models
                                .model(map, p.id, model_key, base, &self.assets)
                        })
                        .unwrap_or_default();
                    let actor = self
                        .session
                        .as_ref()
                        .and_then(|s| Some((&s.runtime.app.world, s.entity(p.id)?)));
                    let performance = crate::motion::compose::project(
                        &mut self.mix_grids,
                        self.session.as_ref(),
                        p.id,
                        &model,
                        track,
                    );
                    let (yaw, [dx, dz]) = performance.facing(yaw);
                    let yaw = channels.yaw.unwrap_or(yaw);
                    let size_factor = channels.scale.unwrap_or(size_factor);
                    let tint = channels.tint(tint);
                    let (x, z) = (x - dx, z - dz);
                    let vitals = actor.and_then(|(w, e)| w.get::<xrack_game::combat::Vitals>(e));
                    let attrs = actor.and_then(|(w, e)| w.get::<xrack_game::combat::Attributes>(e));
                    let health = vitals.zip(attrs).map_or(-1., |(v, a)| {
                        f64::from(v.health) / f64::from(a.health.max(1))
                    });
                    let motion = performance.motion;
                    let tint = if vitals.is_some_and(|v| v.hurt > 4) {
                        0xff483dff
                    } else {
                        tint
                    };
                    let bounds = model.bounds();
                    let size = bounds.size();
                    let factor = size_factor
                        * if bounds.valid() {
                            1.5 / size.x.max(size.y).max(size.z).max(0.001)
                        } else {
                            0.8
                        };
                    let [px, py] = camera.project([x, alt, z]);
                    let [hx, hy] = camera.project([x, alt + size_factor * axis_scale.y * 2.08, z]);
                    let [bx, by] = camera.project([x, alt + radius, z]);
                    let extent = |i: usize| {
                        if collider.is_some_and(|c| c.shape == play::Geometry::Sphere) {
                            camera.scale_at([x, alt + radius, z]) * radius
                        } else {
                            (0..3)
                                .map(|axis| {
                                    camera.axis_at([x, alt + radius, z], axis)[i].abs() * radius
                                })
                                .sum()
                        }
                    };
                    let rotation = xrack_runtime::Quaternion3D::from_euler(
                        xrack_runtime::scene3d::Vector3D::new(pitch, yaw, roll),
                    );
                    let offset = rotation.rotate(xrack_runtime::scene3d::Vector3D::new(
                        -bounds.center().x * factor * axis_scale.x,
                        0.,
                        -bounds.center().z * factor * axis_scale.z,
                    ));
                    let (overrides, body_lift) = motion
                        .as_ref()
                        .and_then(|playback| {
                            let session = self.session.as_ref()?;
                            let space = workbench::motion::controls::Space {
                                map,
                                origin: [
                                    x + offset.x,
                                    alt + offset.y - bounds.min().y * factor,
                                    z + offset.z,
                                ],
                                rotation,
                                scale: factor,
                            };
                            self.foot_locks
                                .solve(session, p.id, &model, playback, space)
                                .ok()
                        })
                        .unwrap_or_default();
                    let (sample, mix, pose_layers) = motion
                        .map(|p| (Some(p.sample), p.mix, p.layers))
                        .unwrap_or_default();
                    Marker {
                        actor_key: p.id.into(),
                        gpu_asset: if surface.is_none()
                            && model.is_loaded()
                            && gpu_models.contains_key(model_key)
                            && self.assets.get(model_key) == Some(&model)
                        {
                            model_key.to_owned()
                        } else {
                            String::new()
                        },
                        gpu_active: false,
                        // VecModel equality tracks identity. Keep unrigged
                        // instances stable across non-destructive previews.
                        overrides: if overrides.is_empty() {
                            self.empty_joints.clone()
                        } else {
                            overrides
                                .into_iter()
                                .map(|o| crate::studio_ui::JointEdit {
                                    node: o.node,
                                    rotation: o.rotation,
                                    weight: o.weight,
                                })
                                .collect::<Vec<_>>()
                                .into()
                        },
                        screen_x: px,
                        screen_y: py,
                        hx,
                        hy,
                        bx,
                        by,
                        bw: extent(0),
                        bh: extent(1),
                        pitch,
                        roll,
                        axis_scale,
                        health,
                        guard: vitals.map_or(0, |v| i64::from(v.shield.amount)),
                        clip: mix.as_ref().map_or_else(
                            || sample.as_ref().map_or("", |p| p.source).to_owned(),
                            |m| m.center.clone(),
                        ),
                        clip_time: if let Some(m) = &mix {
                            m.base_time
                        } else {
                            sample.as_ref().map_or(0., |p| p.source_time)
                        },
                        looping: mix.is_some() || sample.as_ref().is_some_and(|p| p.source_loop),
                        target_clip: mix.as_ref().map_or_else(
                            || sample.as_ref().map_or("", |p| p.target).to_owned(),
                            |m| m.side.clone(),
                        ),
                        target_time: mix.as_ref().map_or_else(
                            || sample.as_ref().map_or(0., |p| p.target_time),
                            |m| m.side_time,
                        ),
                        target_loop: mix.is_some()
                            || sample.as_ref().is_some_and(|p| p.target_loop),
                        blend: mix.as_ref().map_or_else(
                            || sample.as_ref().map_or(0., |p| p.blend),
                            |m| m.side_weight,
                        ),
                        mix: {
                            let mut value = mix
                                .map(workbench::blend::project)
                                .unwrap_or_else(|| self.empty_mix.clone());
                            value.layers = if pose_layers.is_empty() {
                                self.empty_mix.layers.clone()
                            } else {
                                pose_layers
                                    .into_iter()
                                    .map(workbench::blend::layer)
                                    .collect::<Vec<_>>()
                                    .into()
                            };
                            value
                        },
                        class_id: match p.kind.as_str() {
                            _ if model.is_loaded() => 0,
                            "oak" | "wood" => 1,
                            "spawn" => 2,
                            "goal" => 3,
                            "camp" => 4,
                            _ => 0,
                        },
                        label: if chosen || map.objects.len() < 35 {
                            p.kind.clone()
                        } else {
                            String::new()
                        },
                        x,
                        z,
                        chosen,
                        tint: Color(tint),
                        file: model.is_loaded(),
                        surface: surface.map(|s| s.material.clone()).unwrap_or_default(),
                        custom_tint: visual.is_some(),
                        scale: factor,
                        yaw,
                        base_y: alt,
                        size_factor,
                        collider_size: 2. * radius,
                        collider_y: alt + radius,
                        round_body: collider.is_some_and(|c| c.shape == play::Geometry::Sphere),
                        ox: offset.x,
                        oz: offset.z,
                        oy: alt
                            + body_lift
                            + offset.y
                            + if bounds.valid() {
                                -bounds.min().y * factor * axis_scale.y
                            } else {
                                factor * axis_scale.y / 2.
                            },
                        model,
                    }
                })
                .collect()
        };

        if let Some(session) = &self.session {
            let particles = effects
                .iter()
                .map(|layer| layer.max_particles as usize)
                .sum();
            session.visit_projectiles(effects.len(), particles, |effect, at| {
                workbench::effects::append(&mut effects, effect, at)
            });
        }
        SceneRows {
            markers,
            effects,
            lamps,
        }
    }

    /// Simulation frames can reuse the existing outliner, palette and board layers.
    fn publish_document(&mut self, ui: &mut Studio, simulation_only: bool) -> (f64, f64) {
        let map = displayed_map(
            self.session.as_ref(),
            self.drag.as_ref(),
            self.doc.current(),
        );
        if !simulation_only {
            self.publish_preferences(ui);
            let tabs: Vec<Entry> = self
                .levels
                .catalog
                .names()
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let dirty = if self.levels.index == i {
                        self.doc.dirty()
                    } else {
                        self.levels.parked.get(&i).is_some_and(|p| p.doc.dirty())
                    };
                    Entry {
                        slot: i as i64,
                        key: i as i64,
                        chosen: self.levels.index == i,
                        label: format!(
                            "{}{}{}",
                            if self.levels.catalog.entry() == i {
                                "★ "
                            } else {
                                ""
                            },
                            name.chars().take(12).collect::<String>(),
                            if dirty { " •" } else { "" }
                        ),
                    }
                })
                .collect();
            if ui.get_tabs() != tabs {
                ui.set_tabs(tabs);
            }
            ui.set_file_name(
                self.file
                    .path()
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .chars()
                    .take(18)
                    .collect(),
            );
            ui.set_catalog(self.catalog);
            self.script_controls(ui);
            ui.set_native_project(!self.levels.catalog.modules().is_empty());
            let links = map.scene.prefab_sources().count();
            ui.set_watching(self.watch.is_some() || links > 0);
            ui.set_linked_sources(links as i64);
            ui.set_prefab_conflict(self.prefab_sync.conflict_text(self.file.path()));
            ui.set_live(self.session.as_ref().is_some_and(|s| s.live));
            if self.catalog {
                self.inspector
                    .catalog(ui, map, self.selected, &mut self.result_page);
            }
        }
        let (w, h, scale) = dimensions(map);
        if !simulation_only {
            let rows = map.hierarchy();
            let lookup: BTreeMap<_, _> = map.objects.iter().map(|o| (o.id, o)).collect();
            self.selected_set.retain(|id| lookup.contains_key(id));
            if self.session.is_none() {
                self.work.hidden.retain(|id| lookup.contains_key(id));
            }
            ui.set_hidden_count(if self.session.is_none() {
                self.layer_tools.hidden.len() as i64
            } else {
                0
            });
            ui.set_multi(self.multiple);
            ui.set_selected_count(self.selected_set.len() as i64);
            ui.set_focus_id(self.selected.map(i64::from).unwrap_or(-1));
            let branches: Vec<_> = rows
                .iter()
                .filter(|(id, _)| self.in_scope(*id))
                .map(|&(id, _)| crate::studio_ui::Branch {
                    flavor: map.scene.components(id).map_or(0, |c| {
                        if c.contains_key("ParticleEffect") {
                            1
                        } else if c.contains_key("XRack") {
                            2
                        } else if c.contains_key("Animator") {
                            3
                        } else if c.contains_key("MaterialGraph")
                            || c.contains_key("MaterialInstance")
                        {
                            4
                        } else if c.contains_key("Collider") {
                            5
                        } else {
                            0
                        }
                    }),
                    key: i64::from(id),
                    parent: map
                        .scene
                        .parent_id(id)
                        .filter(|p| self.in_scope(*p))
                        .map(i64::from)
                        .unwrap_or(-1),
                    label: format!("#{}  {}", id, map.label(id).unwrap_or(&lookup[&id].kind)),
                    hidden: self.session.is_none() && self.layer_tools.hidden.contains(&id),
                    chosen: self.selected == Some(id) || self.selected_set.contains(&id),
                })
                .collect();
            // Selection changes invalidate just the affected rows. Preserve
            // expansion and scroll state across unrelated component edits.
            while self.tree_model.len() > branches.len() {
                self.tree_model.remove(self.tree_model.len() - 1);
            }
            for (i, row) in branches.into_iter().enumerate() {
                match self.tree_model.row(i) {
                    Some(old) if old == row => {}
                    Some(old) if old.key == row.key => {
                        self.tree_model.set_row(i, row);
                    }
                    Some(_) => {
                        self.tree_model.remove(i);
                        self.tree_model.insert(i, row);
                    }
                    None => self.tree_model.push(row),
                }
            }
            #[cfg(feature = "studio_live")]
            if ui.get_tree() != self.tree_model.snapshot() {
                ui.set_tree(self.tree_model.snapshot());
            }

            self.draw_content(ui, map);
            let asset_query = ui.get_asset_query().to_lowercase();
            ui.set_library(
                self.palette
                    .iter()
                    .chain(map.scene.prefabs().iter().map(|p| &p.name))
                    .enumerate()
                    .filter(|(_, k)| k.to_lowercase().contains(&asset_query))
                    .enumerate()
                    .map(|(slot, (index, k))| Entry {
                        key: index as i64,
                        slot: slot as i64,
                        label: format!(
                            "{}   {k}",
                            if index >= self.palette.len() {
                                "◆"
                            } else if self.assets.contains_key(k) {
                                "◈"
                            } else {
                                "◇"
                            }
                        ),
                        chosen: self.brush == Some(index),
                    })
                    .collect(),
            );
            if self.preview
                || self.session.is_some()
                || self.peer.is_some()
                || ui.get_mirror_layout()
            {
                ui.set_tile_edit(false);
            }
            self.sync_art_selection(ui);
            if !self.preview {
                super::landscape::draw_tiles(ui, map, &mut self.board);
                let result = self
                    .board
                    .stage(map, &self.images)
                    .and_then(|sheet| Ok((sheet, self.board.layers(map, &self.images)?)));
                match result {
                    Ok((sheet, layers)) => {
                        if let Some(layers) = layers {
                            let (lower, upper) = project_layers(layers);
                            ui.set_under_art(lower);
                            ui.set_over_art(upper);
                        }
                        ui.bind_model_floor_cells(self.board.tiles());
                        ui.set_has_sheet(sheet.is_some());
                        ui.set_has_art(
                            sheet.is_some()
                                || !map.scene.tile_layers.is_empty()
                                || crate::board::has_platforms(map)
                                || crate::board::platform_fallback(map)
                                || crate::board::has_sprites(map),
                        );
                        ui.set_floor_sheet(project_sheet(sheet.unwrap_or_default()));
                    }
                    Err(e) => {
                        ui.set_has_art(false);
                        ui.set_failed(true);
                        ui.set_notice(e.to_string());
                    }
                }
            } else {
                ui.set_has_art(false);
            }
            if !ui.get_has_art() {
                ui.set_has_sheet(false);
                #[cfg(not(feature = "studio_live"))]
                if let Err(e) = self.stamps.update(vec![], vec![]) {
                    ui.set_failed(true);
                    ui.set_notice(e);
                }
                #[cfg(feature = "studio_live")]
                if !ui.get_stamps().is_empty() {
                    ui.set_stamps(vec![]);
                }
                ui.set_floor_sheet(Default::default());
                if !ui.model_floor_cells().is_empty() {
                    ui.set_floor_cells(vec![]);
                }
            }
            ui.set_span_x(w / scale);
            ui.set_span_z(h / scale);
            ui.set_properties(self.properties);
            ui.set_tool(self.tool.into());
            ui.set_colliders(self.colliders);
            ui.set_districts(self.districts);
            ui.set_connecting(self.road_start.is_some());
            let (cells, roads) = if self.districts && !self.preview && self.session.is_none() {
                district::overlay(map)
            } else {
                Default::default()
            };
            ui.set_cell_lines(cells);
            ui.set_lane_lines(roads);
        }
        (w, h)
    }
}
