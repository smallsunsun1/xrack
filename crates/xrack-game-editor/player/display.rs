//! The device and browser players use one viewport, pose extraction and input routing.
use super::*;

fn append_effect(out: &mut Vec<FxLayer>, effect: &ParticleEffect, origin: [f64; 3]) {
    for layer in effect.layers.iter().filter(|l| l.enabled) {
        let l = layer.resolved();
        let [x, y, z] = std::array::from_fn(|i| origin[i] + f64::from(l.offset[i]) * 0.01);
        let spread = f64::from(l.spread) * 0.01;
        let lifetime = f64::from(l.lifetime) * 0.001;
        let bursts = if l.burst > 0 {
            vec![FxBurst {
                time: 0.,
                count: l.burst.into(),
            }]
        } else {
            vec![]
        };
        out.push(FxLayer {
            position: Point3D::new(x, y, z),
            color: Color(u32::from_be_bytes(l.rgba)),
            velocity: Vector3D::new(0., l.lift as f64 * 0.01, 0.),
            velocity_spread: Vector3D::new(spread, spread * 0.65, spread),
            gravity: Vector3D::new(0., l.gravity as f64 * 0.01, 0.),
            rate: l.rate.into(),
            bursts: bursts.into(),
            start_time: l.delay as f64 * 0.001,
            seed: l.seed.into(),
            size: l.size as f64 * 0.01,
            end_size: l.end_size as f64 * 0.01,
            lifetime,
            fade_out: lifetime * 0.45,
            intensity: l.intensity as f64 * 0.01,
            trail_segments: l.trail.into(),
            trail_duration: lifetime * 0.45,
            trail_end_scale: 0.,
            max_particles: l.capacity() as i64,
            layers: 1,
            enabled: true,
        });
    }
}

impl Play {
    // Prepare static geometry before replacing the active level. Mesh and
    // instance handles are retained for the lifetime of this presentation.
    pub(super) fn stage(ui: &mut StudioPlayer, game: &PlayerSession) -> io::Result<Board> {
        use xrack_game::activity::{MovementAxis, PadButton};
        let map = &game.simulation.session.scene;
        let mut board = Board::default();
        let flat = board::flat(map);
        let floor = if flat {
            board.stage(map, &game.assets().images)?
        } else {
            None
        };
        let terrain = if flat {
            Default::default()
        } else {
            scenery::terrain_mesh(map)?
        };
        let [tx, tz] = scenery::ground_scale(map);
        let forest = if flat {
            Vec::new()
        } else {
            scenery::foliage(map, game.assets())?
        }
        .into_iter()
        .map(|(model, table)| TerrainBatch { model, table })
        .collect();
        let layers = if flat {
            board
                .layers(map, &game.assets().images)?
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let (lower, upper) = project_layers(layers);
        let (width, depth, unit) = dimensions(map);
        let session = &game.simulation.session;
        let controls = session.local_controls();
        let input = controls.map(|v| v.0);
        let jump = controls.and_then(|v| v.1);
        ui.set_has_stick(input.is_some_and(|i| {
            i.bindings()
                .iter()
                .any(|b| b.direction != MovementAxis::None)
        }));
        ui.set_stick_zone(input.map_or(0.18, |i| f64::from(i.dead_zone()) * 0.01));
        let touch = input.and_then(|i| {
            i.bindings()
                .iter()
                .find(|b| b.name == jump.unwrap_or("interact"))
                .or_else(|| {
                    i.bindings()
                        .iter()
                        .find(|b| b.button == PadButton::South && b.direction == MovementAxis::None)
                })
        });
        ui.set_touch_action(touch.map(|b| b.name.clone()).unwrap_or_default());
        ui.set_jump_control(jump.is_some());
        ui.set_ground_width(width / unit);
        ui.set_ground_depth(depth / unit);
        ui.set_has_terrain(terrain.is_loaded());
        ui.set_terrain(terrain);
        ui.set_terrain_x(tx);
        ui.set_terrain_z(tz);
        ui.set_forest(forest);
        ui.set_flat_map(flat);
        ui.set_map_overview(false);
        if let Some(t) = map.scene.terrain.as_ref().filter(|_| flat) {
            let [cols, rows] = t.size();
            ui.set_tile_columns(cols as i64);
            ui.set_tile_rows(rows as i64);
        }
        ui.set_under_art(lower);
        ui.set_over_art(upper);
        ui.set_floor_sheet(project_sheet(floor.unwrap_or_default()));
        ui.bind_model_floor_cells(board.tiles());
        if flat
            && board::platform_fallback(map)
            && let Some(t) = &map.scene.terrain
        {
            let (sheet, cells) = board.platforms(t);
            ui.set_platform_sheet(sheet);
            ui.bind_model_platform_cells(cells);
        } else {
            ui.set_platform_sheet(Default::default());
            ui.set_platform_cells(vec![]);
        }
        ui.set_tile_colors(if flat && map.scene.tileset.is_none() {
            map.scene
                .terrain
                .as_ref()
                .map(|t| board.colors(t).0)
                .unwrap_or_default()
        } else {
            Default::default()
        });
        Ok(board)
    }
    pub(super) fn draw(&mut self, ui: &mut StudioPlayer) -> io::Result<()> {
        self.show_hud(ui)?;
        self.update_pages(ui)?;
        let sim = &self.game.simulation;
        let session = &sim.session;
        self.rigs.retain_live(session);
        let film = session
            .cinematic_frame()
            .zip(session.scene.scene.cinematic.as_ref());
        let camera = session.follow_view([1., 1.]);
        ui.set_follow_actor(camera.is_some());
        if let Some(rig) = camera {
            let [x, y, z] = rig.eye();
            ui.set_follow_eye(xrack_runtime::Point3D::new(x, y, z));
            let [x, y, z] = rig.center();
            ui.set_follow_aim(xrack_runtime::Point3D::new(x, y, z));
            ui.set_follow_fov(rig.field_of_view());
            ui.set_follow_span(if rig.perspective() { 0. } else { rig.height() });
        }
        let world = &session.runtime.app.world;
        let time = session.runtime.app.time();
        let seconds = session.display_time();
        ui.set_level(self.project.catalog().names()[self.index].clone());
        let (speaker, beat, prompt, yes, no) = session.current_dialogue().unwrap_or_default();
        ui.set_dialogue_id(speaker.into());
        ui.set_dialogue_beat(beat.into());
        ui.set_dialogue_text(prompt.into());
        ui.set_dialogue_yes(yes.into());
        ui.set_dialogue_no(no.into());
        ui.set_multiple(self.project.catalog().names().len() > 1);
        ui.set_has_skill(self.game.has_skill());
        ui.set_skill_labels(session.skill_labels());
        let hero = session.hero();
        let stats = hero.and_then(|e| world.get::<Attributes>(e));
        let life = hero.and_then(|e| world.get::<Vitals>(e));
        ui.set_hp(life.map_or(0, |v| v.health.into()));
        ui.set_max_hp(stats.map_or(0, |v| v.health.into()));
        ui.set_mana(life.map_or(0, |v| v.mana.into()));
        ui.set_max_mana(stats.map_or(0, |v| v.mana.into()));
        if ui.get_flat_map() {
            let [x, z, zoom] = board::focus(session);
            ui.set_board_focus_x(x);
            ui.set_board_focus_z(z);
            ui.set_board_zoom(zoom);
            self.board.update(time.tick);
            let poses = session.scene.objects.iter().filter_map(|p| {
                let pos = session.display_pose(p.id)?.origin();
                let entity = session.entity(p.id)?;
                let tint = if Some(entity) == hero {
                    0xffd16dff
                } else if p.kind == "camp" {
                    0x9f5237ff
                } else {
                    0x80c3d3ff
                };
                Some(Pose {
                    id: p.id,
                    position: [pos.x, pos.z],
                    tint: Color(tint),
                    selected: false,
                })
            });
            let actors = self.board.actors(
                &session.scene,
                &self.game.assets().images,
                Some(session),
                poses,
            );
            let ids = actors.iter().map(|a| a.actor.id).collect();
            self.stamps
                .update(ids, actors.into_iter().map(project_stamp).collect())
                .map_err(io::Error::other)?;
            return Ok(());
        }
        let mut effects = Vec::new();
        let mut lamps = Vec::new();
        let mut ids = Vec::with_capacity(session.scene.objects.len());
        let mut pieces = Vec::with_capacity(ids.capacity());
        for p in &session.scene.objects {
            let Some(entity) = session.entity(p.id) else {
                continue;
            };
            let Some(matrix) = session.display_pose(p.id) else {
                continue;
            };
            let origin = matrix.origin();
            let track = film.and_then(|(at, film)| Some((film.actors.get(&p.id)?, at)));
            let channels = xrack_game::view::cinematic::Channels::sample(track);
            let stage = track.and_then(|(track, at)| track.placement(at));
            if stage.is_some_and(|s| !s.visible) {
                continue;
            }
            let [x, y, z] = stage.map_or([origin.x, origin.y, origin.z], |s| s.position);
            if let Some(l) = world
                .get::<SceneLight>(entity)
                .filter(|v| v.enabled && channels.power.unwrap_or(v.energy as f64) > 0.)
            {
                let [r, g, b] = l.rgb;
                lamps.push(PointLamp {
                    x,
                    y: y + f64::from(l.height_cm) * 0.01,
                    z,
                    rgb: Color(u32::from_be_bytes([r, g, b, 255])),
                    power: channels.power.unwrap_or(f64::from(l.energy) * 0.01),
                    radius: channels.radius.unwrap_or(f64::from(l.radius_cm) * 0.01),
                });
            }
            if let Some(effect) = world.get::<ParticleEffect>(entity) {
                append_effect(&mut effects, effect, [x, y, z]);
            }
            let data = sim.poses().get(&p.id);
            let hero = p.kind == "spawn";
            let mut asset = data.map(|v| v.model.clone()).unwrap_or_default();
            let tree = !asset.is_loaded() && matches!(p.kind.as_str(), "oak" | "wood");
            if tree {
                asset = self.oak.clone();
            }
            let imported = asset.is_loaded();
            let out = session.actors.get(p.id).unwrap_or_default();
            let look = out.apply(world.get::<Appearance>(entity).copied().unwrap_or_default());
            let mut scale = [f64::from(look.scale) * 0.01; 3];
            let mut angles = [
                f64::from(look.pitch),
                f64::from(look.yaw),
                f64::from(look.roll),
            ];
            if session
                .scene
                .scene
                .components(p.id)
                .is_some_and(|c| c.contains_key(TRANSFORM))
            {
                let pose = SceneTransform::from_matrix(matrix)?;
                if out.pose.is_none() {
                    scale = [pose.scale_x, pose.scale_y, pose.scale_z];
                    angles[1] = pose.yaw;
                }
                if out.tilt.is_none() {
                    angles[0] = pose.pitch;
                    angles[2] = pose.roll;
                }
            }
            let [pitch, yaw, roll] = angles;
            let yaw = (yaw + seconds * f64::from(look.spin)) % 360.;
            let performance = xrack_game_editor::motion::compose::project(
                &mut self.grids,
                Some(session),
                p.id,
                &asset,
                track,
            );
            if let Some(s) = performance.placement {
                scale = [s.scale; 3];
            }
            let (yaw, offset) = performance.facing(yaw);
            let yaw = channels.yaw.unwrap_or(yaw);
            if let Some(v) = channels.scale {
                scale = [v; 3];
            }
            let (x, z) = if imported {
                (x - offset[0], z - offset[1])
            } else {
                (x, z)
            };
            let camp = !imported && p.kind == "camp";
            let size = if tree {
                [1.65; 3]
            } else if camp {
                [2.4, 1.4, 1.9]
            } else {
                [1.; 3]
            };
            let [sx, sy, sz] = std::array::from_fn(|i| size[i] * scale[i]);
            let tint = data.and_then(|v| v.tint).unwrap_or(Color(if imported {
                0xffffffff
            } else if hero {
                0xffd16dff
            } else if camp {
                0x9f5237ff
            } else {
                0x80c3d3ff
            }));
            let tint = Color(channels.tint(tint.0));
            let motion = performance.motion;
            let clip = motion.as_ref().map(|m| m.clip()).unwrap_or_default();
            let (overrides, lift) = if let Some(performance) = &motion {
                self.rigs.solve(
                    session,
                    p.id,
                    &asset,
                    performance,
                    xrack_game_editor::motion::constraints::Space {
                        map: &session.scene,
                        origin: [x, y, z],
                        rotation: xrack_runtime::Quaternion3D::from_euler(
                            xrack_runtime::Vector3D::new(pitch, yaw, roll),
                        ),
                        scale: sy,
                    },
                )?
            } else {
                Default::default()
            };
            ids.push(p.id);
            pieces.push(Piece {
                overrides: overrides
                    .into_iter()
                    .map(|b| player_ui::BoneRotation {
                        node: b.node,
                        rotation: b.rotation,
                        weight: b.weight,
                    })
                    .collect::<Vec<_>>()
                    .into(),
                x,
                y: if imported { y + lift } else { y + 0.5 * sy },
                z,
                sx,
                sy,
                sz,
                pitch,
                yaw,
                roll,
                hero,
                tint,
                imported,
                asset,
                surface: data.map(|v| v.material.clone()).unwrap_or_default(),
                layers: motion
                    .into_iter()
                    .flat_map(|pose| pose.layers)
                    .map(|layer| player_ui::PlayerLayer {
                        clip: layer.clip,
                        time: layer.time,
                        looping: layer.looping,
                        weight: layer.weight,
                        mode: layer.mode.name().into(),
                        root_node: layer.root,
                    })
                    .collect::<Vec<_>>()
                    .into(),
                clip: clip.source,
                seconds: clip.time,
                looping: clip.looping,
                target: clip.target,
                target_time: clip.target_time,
                target_loop: clip.target_loop,
                blend: clip.blend,
            });
        }
        let particles = effects
            .iter()
            .map(|layer| layer.max_particles as usize)
            .sum();
        session.visit_projectiles(effects.len(), particles, |effect, at| {
            append_effect(&mut effects, effect, at)
        });
        self.pieces.update(ids, pieces).map_err(io::Error::other)?;
        if !effects.is_empty() {
            ui.set_effect_time(seconds);
        }
        if effects != ui.get_effects() {
            ui.set_effects(effects);
        }
        if lamps != ui.get_lamps() {
            ui.set_lamps(lamps);
        }
        Ok(())
    }
}

pub(super) fn controls(play: &Rc<RefCell<Play>>, ui: &mut StudioPlayer) -> SceneScope {
    let state = Rc::clone(play);
    let mut scope = SceneScope::new();
    let resized = Rc::clone(play);
    scope.keep(
        ui.presentation_changed()
            .connect_component(ui.as_weak(), move |ui, _| {
                if let Ok(mut owner) = resized.try_borrow_mut()
                    && let Err(error) = owner.show_hud(ui)
                {
                    ui.set_notice(error.to_string());
                }
            }),
    );
    let owner = play.clone();
    scope.keep(ui.seat_aim().connect_component(
        ui.as_weak(),
        move |ui, (actor, u, v, projected)| {
            let mut host = owner.borrow_mut();
            if host.active
                && !host.paused
                && !host.surface.transitioning()
                && let Err(e) = host.game.simulation.session.direct_view(
                    *actor as u32,
                    view_size(ui),
                    [*u, *v],
                    *projected,
                )
            {
                ui.set_notice(e.to_string());
            }
        },
    ));
    let touch = play.clone();
    scope.keep(ui.input_action().connect(move |(name, down)| {
        if touch.borrow().surface.transitioning() {
            return;
        }
        touch
            .borrow_mut()
            .game
            .simulation
            .session
            .input_action(name, *down);
    }));
    let stick = play.clone();
    scope.keep(ui.input_stick().connect(move |(x, z)| {
        if stick.borrow().surface.transitioning() {
            return;
        }
        stick
            .borrow_mut()
            .game
            .simulation
            .session
            .input_stick([*x, *z]);
    }));
    let keyboard = play.clone();
    ui.on_input_key(move |key, down| {
        let mut host = keyboard.borrow_mut();
        !host.surface.transitioning() && host.game.simulation.session.input_key(&key, down)
    });
    let controller = play.clone();
    scope.keep(
        ui.input_pad()
            .connect(move |(device, connected, left, right, buttons)| {
                if *connected && controller.borrow().surface.transitioning() {
                    return;
                }
                controller
                    .borrow_mut()
                    .game
                    .simulation
                    .session
                    .input_gamepad(xrack_runtime::GamepadEvent {
                        device: *device,
                        connected: *connected,
                        left_stick: *left,
                        right_stick: *right,
                        buttons: *buttons,
                        ..Default::default()
                    });
            }),
    );
    let focus = play.clone();
    scope.keep(ui.release_inputs().connect(move |_| {
        focus.borrow_mut().game.simulation.session.release_inputs();
    }));
    scope.keep(
        ui.command()
            .connect_component(ui.as_weak(), move |ui, (verb, x, z)| {
                if let Err(e) = state.borrow_mut().command(ui, verb, *x, *z) {
                    ui.set_notice(e.to_string());
                }
            }),
    );
    scope
}
pub(super) fn view_size(ui: &StudioPlayer) -> [u32; 2] {
    [ui.get_hud_w().0, ui.get_canvas_height().0].map(|v| v.round().max(1.) as u32)
}
