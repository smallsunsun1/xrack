use super::{animation, audit, game, graphics, navigation, replay};
use crate::{Length, Point2D, Point3D, Vector3D, world::*};

fn command() -> GameCommand {
    GameCommand {
        name: "mark".into(),
        value: GameCommandValue::Text("晶体\n%\r\0%0A".into()),
    }
}

#[test]
fn random_and_schedule_restore_without_consuming_a_failed_operation() {
    let mut rng = game::GameRandom::new(-1, 7);
    let saved = rng.snapshot();
    assert_eq!(rng.index(0), None);
    assert!(!rng.restore(-1));
    assert_eq!(rng.snapshot(), saved);
    let next = rng.next_word();
    assert!(rng.restore(saved));
    assert_eq!(rng.next_word(), next);
    let a = game::schedule(Default::default(), 2, command(), 1, 1);
    let b = game::schedule(a.state, 2, command(), 1, 0);
    assert!(game::check_schedule(b.state.clone(), 2));
    let rejected = game::schedule(b.state.clone(), 2, command(), 1, 0);
    assert!(!rejected.ok);
    assert_eq!(rejected.state, b.state);
    let due = game::advance_schedule(b.state, 1);
    assert_eq!(
        due.fired.iter().map(|a| a.ticket).collect::<Vec<_>>(),
        [a.ticket, b.ticket]
    );
    assert_eq!(due.state.actions.len(), 1);
    assert_eq!(due.state.actions[0].due, 2);
    assert!(game::cancel(due.state, a.ticket).state.actions.is_empty());
}

#[test]
fn replay_owns_runs_and_rejects_bad_replacements_atomically() {
    use ReplayOp::*;
    let mut a = replay::GameReplay::default();
    let b = replay::GameReplay::default();
    let request = |op| InputControl {
        op,
        rate: 60,
        capacity: 5,
        ..Default::default()
    };
    a.apply(request(Record));
    for _ in 0..3 {
        let r = a.apply(request(Next));
        assert!(r.ok && r.tape.is_empty());
    }
    assert_eq!(a.snapshot()[0].ticks, 3);
    assert!(b.snapshot().is_empty());
    assert!(a.apply(request(Play)).ok);
    assert!(a.apply(request(Next)).sample.available);
    let previous = a.status().clone();
    assert!(!a.apply(request(Load)).ok);
    assert_eq!(&previous, a.status());
    assert!(a.apply(request(Pause)).ok);
    assert!(!a.apply(request(Next)).ok);
    assert!(a.apply(request(Step)).ok);
    assert_eq!(a.status().cursor, 2);
}

#[test]
fn terminal_command_has_a_boundary_and_branch_discards_only_the_future() {
    use CommandOp::*;
    let mut replay = replay::GameCommandReplay::default();
    let request = |op| CommandInput {
        op,
        context: "record".into(),
        command: command(),
        rate: 60,
        capacity: 10,
        ticks: 20,
        ..Default::default()
    };
    for op in [Record, Submit, Tick, Submit, Stop, Play] {
        assert!(replay.apply(request(op)).ok);
    }
    let tape = replay.snapshot();
    assert_eq!(replay.status().boundary, 2);
    assert!(replay.apply(request(Next)).frame.simulate);
    let terminal = replay.apply(request(Next));
    assert!(terminal.ok && !terminal.frame.simulate);
    assert_eq!(terminal.frame.commands, [command()]);
    for op in [Play, Next, Pause, Branch] {
        assert!(replay.apply(request(op)).ok);
    }
    assert_eq!(replay.status().commands, 1);
    assert_eq!(replay.snapshot().batches, &tape.batches[..1]);
    let encoded = replay::encode_tape(tape.clone(), 2048);
    assert_eq!(
        replay::decode_tape(encoded.clone(), 10, 20, 2048).tape,
        tape
    );
    assert!(!replay::decode_tape(encoded.trim_end_matches("END").into(), 10, 20, 2048).valid);
}

fn sample(tick: i64) -> ReplayAuditSample {
    let fields = vec![
        CheckpointValue::Flag(true),
        CheckpointValue::Count(i64::MIN),
        CheckpointValue::Text("line\n1".into()),
        CheckpointValue::Number(0.125),
        CheckpointValue::Position2D(Point2D::new(Length(3.), Length(-2.))),
        CheckpointValue::Position3D(Point3D::new(1., 3., -5.)),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, value)| CheckpointField {
        key: i.to_string(),
        value,
    })
    .collect();
    ReplayAuditSample { tick, fields }
}

#[test]
fn archive_rejects_malformed_lengths_values_and_wrong_boundary() {
    let checkpoint = CheckpointSnapshot {
        id: "start".into(),
        spawn: CheckpointSpawn::At3D(Point3D::default()),
        fields: sample(0).fields,
    };
    let initial = replay::encode_checkpoint(checkpoint.clone());
    assert_eq!(replay::decode_checkpoint(initial.clone()), checkpoint);
    let mut archive = GameReplayArchive {
        initial,
        tape: GameCommandTape {
            context: "run".into(),
            rate: 60,
            ticks: 1,
            batches: vec![GameCommandBatch {
                tick: 1,
                commands: vec![command()],
            }],
        },
        samples: vec![sample(0), sample(2)],
    };
    let tokens = audit::encode_archive(archive.clone(), ArchiveLimits::STANDARD);
    let doc = audit::decode_archive(tokens.clone(), ArchiveLimits::STANDARD);
    assert!(doc.valid);
    assert_eq!(doc.archive, archive);
    let tiny = ArchiveLimits {
        tokens: 1,
        ..ArchiveLimits::STANDARD
    };
    assert!(!audit::decode_archive(tokens.clone(), tiny).valid);
    let mut invalid = tokens.clone();
    invalid[1] = i64::MAX.to_string();
    assert!(!audit::decode_archive(invalid, ArchiveLimits::STANDARD).valid);
    assert!(!audit::decode_archive(tokens[1..].to_vec(), ArchiveLimits::STANDARD).valid);
    archive.samples[1].tick = 1;
    assert!(audit::encode_archive(archive.clone(), ArchiveLimits::STANDARD).is_empty());
    archive.samples[1].tick = 2;
    archive.samples[0].fields[0].value = CheckpointValue::Number(f64::NAN);
    assert!(audit::encode_archive(archive, ArchiveLimits::STANDARD).is_empty());
}

#[test]
fn audit_reports_the_first_difference_once_in_recorded_order() {
    use AuditOp::*;
    let mut audit = audit::GameReplayAudit::default();
    let request = |op, tick| AuditInput {
        op,
        tick,
        values: sample(tick).fields,
        capacity: 2,
        limit: 10,
        ..Default::default()
    };
    for (op, tick) in [
        (Record, 0),
        (Capture, 0),
        (Capture, 2),
        (Check, 0),
        (Verify, 0),
        (Verify, 1),
    ] {
        assert!(audit.apply(request(op, tick)).ok);
    }
    assert!(!audit.apply(request(Load, 0)).ok);
    assert_eq!(audit.status().matched, 1);
    let mut changed = request(Verify, 2);
    changed.values[0].value = CheckpointValue::Flag(false);
    changed.values[1].value = CheckpointValue::Count(10);
    changed.values.reverse();
    let result = audit.apply(changed.clone());
    assert!(result.diverged);
    assert_eq!(result.status.difference.key, "0");
    assert_eq!(
        result.status.difference.kind,
        ReplayDifferenceKind::ChangedField
    );
    assert!(!audit.apply(changed).diverged);
}

#[test]
fn forbidden_slots_equal_cost_ties_and_unreachable_targets() {
    let assign = |cells: [f64; 4]| {
        navigation::assign(Assignment {
            count: 2,
            costs: cells.map(|value| FormationScalar { value }).into(),
        })
    };
    assert_eq!(assign([1.; 4]), [0, 1]);
    assert_eq!(assign([0., 1., 0., -1.]), [1, 0]);
    assert!(assign([-1., 1., -1., 2.]).is_empty());
    let pose = animation::two_bone(
        Point3D::default(),
        Point3D::new(5., 0., 0.),
        1.,
        1.,
        Vector3D::default(),
    );
    assert!(pose.valid && !pose.reached);
    assert_eq!(pose.end, Point3D::new(2., 0., 0.));
    let markers = ["a", "b"]
        .map(|name| TimelineMarker {
            clip: "idle".into(),
            name: name.into(),
            position: 0.,
        })
        .into();
    let result = animation::collect_markers(MarkerInput {
        clip: "idle".into(),
        duration: 1.,
        travel: 1e9,
        looping: true,
        markers,
        remaining: 3,
        ..Default::default()
    });
    assert!(result.overflow);
    assert_eq!(
        result
            .markers
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "a"]
    );
}

#[test]
fn signed_paths_chart_thresholds_and_snapping_are_stable() {
    assert_eq!(
        graphics::rect_path(Length(1.), Length(2.), Length(-4.), Length(6.)),
        " M 1 2 h -4 v 6 h 4 Z"
    );
    assert_eq!(graphics::coordinate(Length(1e20)), "100000000000000000000");
    assert_eq!(graphics::time_step(60., 2, ChartTimeUnit::Seconds), 300.);
    assert_eq!(graphics::snap(-1.5, 1.), -2.);
    assert_eq!(graphics::snap(-1.5, 0.), -1.5);
}

#[test]
fn clip_union_includes_both_extents_and_intersection_never_inverts() {
    let rect = |x, y, w, h| CanvasClip {
        enabled: true,
        x: Length(x),
        y: Length(y),
        width: Length(w),
        height: Length(h),
    };
    let a = rect(-2., 1., 4., 5.);
    let b = rect(1., 3., 8., 4.);
    assert_eq!(
        graphics::clip(a.clone(), b.clone(), true),
        rect(-2., 1., 11., 6.)
    );
    assert_eq!(graphics::clip(a.clone(), b, false), rect(1., 3., 1., 3.));
    assert_eq!(
        graphics::clip(a, rect(8., 2., 2., 1.), false),
        rect(8., 2., 0., 1.)
    );
}

#[test]
fn chunk_archives_are_atomic_and_preserve_section_order_and_spawn_types() {
    let checkpoint = |id: &str| CheckpointSnapshot {
        id: id.into(),
        spawn: CheckpointSpawn::Unset,
        fields: sample(0).fields,
    };
    for spawn in [
        CheckpointSpawn::At2D(Point2D::new(Length(-0.5), Length(72.25))),
        CheckpointSpawn::At3D(Point3D::new(4., 0.5, -12.)),
    ] {
        let save = ChunkWorldSave {
            valid: true,
            spawn,
            checkpoints: vec![checkpoint("7:1"), checkpoint("-3:2")],
        };
        let tokens = save.clone().encode("world/1");
        assert_eq!(
            ChunkWorldSave::decode("world/1", &tokens),
            Some(save.clone())
        );
        assert!(ChunkWorldSave::decode("other", &tokens).is_none());
        for end in 0..tokens.len() {
            assert!(ChunkWorldSave::decode("world/1", &tokens[..end]).is_none());
        }
        let mut copy = save.clone();
        copy.checkpoints.push(checkpoint("7:1"));
        assert!(copy.encode("world/1").is_empty());
        let mut bad = tokens;
        let index = bad.iter().position(|s| s == "chunk:-3:2").unwrap();
        bad[index] = "chunk:wrong".into();
        assert_eq!(
            super::archive::decode_chunks("world/1".into(), bad),
            ChunkWorldSave::default()
        );
        let mut large = save;
        large.checkpoints[0].fields = (0..65)
            .map(|key| CheckpointField {
                key: key.to_string(),
                value: CheckpointValue::Count(key),
            })
            .collect();
        assert!(large.clone().encode("world/1").is_empty());
        large.checkpoints[0].fields.pop();
        assert!(!large.encode("world/1").is_empty());
    }
    assert_eq!(
        super::archive::decode_spawn("world".into(), vec![]).selected_slot,
        -1
    );
}

#[test]
fn legacy_ghost_tokens_survive_teleports_and_invalid_loads_leave_pending_frames_alone() {
    use super::racing::RaceGhost;
    let raw = [
        "xrack-race-ghost-1",
        "ridge",
        "3",
        "1",
        "0 0 0 0 0 0 0 1 0",
        "1 12 0 0 0 0 0 1 1",
        "2 16 0 0 0 0 0 1 0",
        "Finish · 山脊",
        "1 2 2 1 1",
    ]
    .map(str::to_owned)
    .to_vec();
    let tape = RaceGhostRecording::decode("ridge", &raw).unwrap();
    assert_eq!(tape.encode("ridge"), raw);
    let mut runner = RaceGhost::default();
    assert!(runner.restore(tape.clone(), 3, true));
    for (time, x) in [(1.5, 14.), (0.9, 0.), (1., 12.), (4., 16.)] {
        assert!(runner.seek(time));
        assert_eq!(runner.status().pose.position.x, x);
    }
    assert!(runner.begin(Default::default(), 2));
    let mut spatial = tape.clone();
    spatial.frames[1].pose.position.y = 3.;
    assert!(!runner.restore(spatial, 3, true));
    assert!(!runner.restore(tape.clone(), 2, false));
    assert_eq!(runner.best(), &tape);
    assert!(runner.status().recording);
    assert!(runner.capture(RaceGhostFrame {
        time: 1.,
        ..Default::default()
    }));
    assert!(!runner.capture(RaceGhostFrame {
        time: 2.,
        ..Default::default()
    }));
    assert!(!runner.status().recording);
    assert_eq!(runner.best(), &tape);
    for (index, replacement) in [
        (1, "other"),
        (2, "9223372036854775807"),
        (3, "0"),
        (4, "0 0 0 0 0 0 0 0 0"),
        (5, "1 NaN 0 0 0 0 0 1 1"),
        (6, "1 16 0 0 0 0 0 1 0"),
        (7, ""),
        (8, "1 2 2 1 0"),
        (8, "1 1.5 1.5 1 1"),
    ] {
        let mut bad = raw.clone();
        bad[index] = replacement.into();
        assert!(
            RaceGhostRecording::decode("ridge", &bad).is_none(),
            "{bad:?}"
        );
    }
}

#[test]
fn race_ghost_trims_finish_and_keeps_best_if_gate_order_changes() {
    use super::racing::RaceGhost;
    let mut ghost = RaceGhost::default();
    for (gate, finish) in [("A", 1.5), ("B", 1.), ("A", 1.7)] {
        assert!(ghost.begin(Default::default(), 3));
        for time in [1., 2.] {
            let pose = RaceGhostPose3D {
                position: Point3D::new(time * 10., 0., 0.),
                ..Default::default()
            };
            assert!(ghost.capture(RaceGhostFrame {
                time,
                pose,
                cut: false
            }));
        }
        assert!(ghost.mark(RaceSplit {
            gate: gate.into(),
            lap: 1,
            elapsed: finish,
            lap_time: finish,
            lap_ended: true,
            finished: true
        }));
        assert_eq!(ghost.status().best_time, 1.5);
        assert!(ghost.seek(9.));
        assert_eq!(ghost.status().pose.position.x, 15.);
    }
    assert!(ghost.status().gap.available);
    assert!((ghost.status().gap.seconds - 0.2).abs() < 1e-10);
}

#[test]
fn transition_stops_at_signal_boundaries_and_preserves_partial_cover_on_cancel() {
    use super::transition::{advance, settle, start};
    use SceneTransitionPhase as Phase;
    use SceneTransitionResult as Outcome;
    let mut t = start(Default::default(), "dock".into(), 1., 0.5, 2.);
    assert_eq!(t.ticket, 1);
    assert_eq!(advance(t.clone(), f64::NAN), t);
    assert_eq!(start(t.clone(), "other".into(), 0., 0., 0.), t);
    t = advance(t, 0.5);
    t = settle(t, Outcome::Cancelled);
    assert_eq!(advance(t.clone(), 0.25).opacity, 0.25);
    t = advance(t, 0.5);
    assert_eq!(t.phase, Phase::Idle);
    t = start(t, "ridge".into(), 0., 0., 2.);
    assert_eq!(t.ticket, 2);
    t = advance(t, 10.);
    assert_eq!(t.phase, Phase::Loading);
    assert_eq!(t.opacity, 1.);
    t = advance(t, 2.);
    assert_eq!(t.phase, Phase::Revealing);
    assert_eq!(t.outcome, Outcome::TimedOut);
    t = advance(t, 0.);
    assert_eq!(t.phase, Phase::Idle);
    assert!(t.target.is_empty());
    assert_eq!(t.opacity, 0.);
    t.ticket = i64::MAX;
    assert_eq!(start(t.clone(), "other".into(), 1., 0., 2.), t);
}

#[test]
fn mesh_rejects_bad_replacements_keeps_the_old_graph_and_invalidates_stale_ground() {
    use super::mesh::NavigationMesh;
    let points = [(0., 0.), (1., 0.), (0., 1.), (1., 1.)].map(|(x, z)| NavigationPoint3D {
        position: Point3D::new(x, 0., z),
    });
    let input = MeshBake::new(
        points.to_vec(),
        vec![
            NavigationTriangle3D {
                a: 0,
                b: 1,
                c: 2,
                enabled: true,
            },
            NavigationTriangle3D {
                a: 2,
                b: 1,
                c: 3,
                enabled: true,
            },
        ],
    );
    let mut mesh = NavigationMesh::default();
    let mut other = NavigationMesh::default();
    assert!(mesh.bake(input.clone()).ok);
    assert!(other.bake(input.clone()).ok);
    let p = Point3D::new(0.25, 0., 0.25);
    let motion = Vector3D::new(0.5, 0., 0.5);
    let origin = mesh.ground_location(p, 0.);
    assert!(origin.valid);
    assert_eq!(mesh.ground_location(Point3D::new(0.5, 0., 0.5), 0.).face, 0);
    let mut broken = input.clone();
    broken.triangles[0].a = i64::MAX;
    let failed = mesh.bake(broken);
    assert!(!failed.ok);
    assert_eq!(failed.issue, NavigationMeshIssue::InvalidTriangle);
    assert_eq!(failed.revision, origin.revision);
    assert!(mesh.allows_ground_step(&origin, motion));
    let mut mask = input.obstacles.clone();
    mask.obstacles.push(NavigationMeshObstacle3D {
        center: p,
        size: Vector3D::new(0.1, 0.1, 0.1),
        enabled: true,
    });
    let changed = mesh.refresh_obstacles(mask.clone());
    assert_eq!(changed.blocked_face_count, 1);
    assert_ne!(changed.revision, origin.revision);
    mask.obstacles[0].center.x += 0.02;
    assert_eq!(
        mesh.refresh_obstacles(mask.clone()).revision,
        changed.revision
    );
    mask.padding = f64::NAN;
    assert!(!mesh.refresh_obstacles(mask).ok);
    assert!(!mesh.ground_location(p, 0.).valid);
    assert!(other.ground_location(p, 0.).valid);
    assert!(mesh.refresh_obstacles(input.obstacles).ok);
    assert!(!mesh.allows_ground_step(&origin, motion));
    assert!(mesh.allows_ground_step(&mesh.ground_location(p, 0.), motion));
}

#[test]
fn platform_tickets_reject_stale_trials_and_keep_the_fastest_leg_slot() {
    use super::platform::{PlatformGraph, begin, path, record};
    let mut graph = PlatformGraph::default();
    let mut input = PlatformInput {
        start: 0,
        goal: 1,
        ticket: 1,
        points: vec![NavigationPoint3D::default(); 2],
        ..Default::default()
    };
    assert!(begin(&mut graph, input.clone()));
    assert_eq!(record(&mut graph, 1, 0, 1, 5, 1., false), 0);
    assert_eq!(record(&mut graph, 1, 0, 1, 4, 1., false), 0);
    assert_eq!(record(&mut graph, 1, 0, 1, 7, 1., false), -1);
    assert_eq!(path(&mut graph, 1).slots, [0]);
    input.ticket = 2;
    assert!(begin(&mut graph, input));
    assert_eq!(record(&mut graph, 1, 0, 1, 3, 1., false), -1);
    assert!(!path(&mut graph, 2).found);
}

#[test]
fn shared_actions_release_only_when_the_last_device_disconnects() {
    let mut mixer = super::input::Mixer::default();
    for name in ["keyboard", "pad"] {
        let mut source = GameInputSource {
            id: name.into(),
            ..Default::default()
        };
        source.input.held = 2;
        source.input.pressed = 2;
        source.input.movement = Vector3D::new(1., 0., 0.);
        assert!(mixer.submit(source));
        assert_eq!(
            mixer.consume().pressed,
            if name == "keyboard" { 2 } else { 0 }
        );
    }
    assert!(mixer.disconnect("keyboard", false));
    let frame = mixer.consume();
    assert_eq!((frame.held, frame.released), (2, 0));
    assert!(mixer.disconnect("pad", false));
    assert_eq!(mixer.consume().released, 2);
    assert_eq!(mixer.consume().released, 0);
}

#[test]
fn effect_events_follow_insertion_order_even_when_two_rows_expire_together() {
    use super::effects::{Effects, update};
    use EffectEventKind::{Expired, Pulse};
    let mut effects = Effects::default();
    for id in ["b", "a"] {
        let spec = EffectSpec {
            id: id.into(),
            duration: 1,
            interval: 1,
            max_stacks: 1,
            ..Default::default()
        };
        let result = update(
            &mut effects,
            EffectCommand {
                op: EffectOp::Apply,
                id: id.into(),
                matches: 1,
                spec,
            },
        );
        assert_eq!(result.outcome, EffectApply::Applied);
    }
    let tick = update(
        &mut effects,
        EffectCommand {
            op: EffectOp::Tick,
            ..Default::default()
        },
    );
    let events = tick
        .events
        .iter()
        .map(|e| (e.id.as_str(), e.kind))
        .collect::<Vec<_>>();
    assert_eq!(
        events,
        [("b", Pulse), ("b", Expired), ("a", Pulse), ("a", Expired)]
    );
    assert_eq!(tick.removed, [1, 0]);
    assert!(effects.active().is_empty());
}

#[test]
fn stage_documents_preserve_source_lines_and_do_not_publish_half_a_map() {
    use super::stage::{decode_stage, encode_stage};
    let settings = StageSettings {
        cells: 32,
        markers: 4,
        require_route: true,
    };
    let text = "S . G\r\n[markers]\r\n// note\r\nspawn hero 1 0";
    let doc = decode_stage(text.into(), settings.clone());
    assert_eq!(doc.issue, TileStageIssue::Valid);
    assert_eq!(
        encode_stage(doc.stage, settings.clone()),
        "S . G\n[markers]\nspawn hero 1 0"
    );
    let invalid = decode_stage(format!("{text}\r\nwaypoint hero 2 0"), settings);
    assert_eq!(
        (invalid.issue, invalid.line),
        (TileStageIssue::DuplicateId, 5)
    );
    assert!(invalid.stage.level.cells.is_empty());
    assert!(invalid.stage.markers.is_empty());
}

#[test]
fn canvas_contexts_are_independent_and_draw_clips_keep_their_order() {
    use super::canvas::{CanvasStack, compose, reset, restore, save};
    let mut stack = CanvasStack::default();
    let state = CanvasState {
        opacity: 0.6,
        clip_paths: vec!["path".into()],
        ..Default::default()
    };
    assert_eq!(save(&mut stack, state.clone()), 1);
    assert_eq!(save(&mut stack, CanvasState::default()), 2);
    assert_eq!(restore(&mut CanvasStack::default()), CanvasState::default());
    assert_eq!(restore(&mut stack), CanvasState::default());
    assert_eq!(restore(&mut stack), state);
    save(&mut stack, state.clone());
    reset(&mut stack, CanvasState::default());
    assert_eq!(restore(&mut stack), CanvasState::default());
    let out = compose(
        DrawState {
            paths: vec!["local".into()],
            opacity: 0.5,
            blend: CanvasBlend::Inherit,
            ..Default::default()
        },
        DrawState {
            paths: state.clip_paths,
            opacity: state.opacity,
            blend: CanvasBlend::Screen,
            ..Default::default()
        },
    );
    assert_eq!(out.paths, ["path", "local"]);
    assert_eq!(out.opacity, 0.3);
    assert_eq!(out.blend, CanvasBlend::Screen);
}

#[test]
fn skeleton_solves_parents_first_and_rejects_a_forged_schedule() {
    use super::skeleton::{bind, sample, solve};
    let rig = bind(
        BonesInput {
            bones: vec![
                Bone2D {
                    name: "child".into(),
                    parent: 1,
                    anchor: Point2D::new(Length(2.), Length(0.)),
                    angle: 0.,
                },
                Bone2D {
                    name: "root".into(),
                    parent: -1,
                    ..Default::default()
                },
            ],
        },
        "child".into(),
    );
    assert_eq!(rig.order, [1, 0]);
    let motion = sample(
        KeyTable {
            keys: vec![
                BoneKey2D {
                    bone: 1,
                    phase: 0.,
                    angle: 350.,
                    ..Default::default()
                },
                BoneKey2D {
                    bone: 1,
                    phase: 1.,
                    angle: 10.,
                    ..Default::default()
                },
            ],
        },
        rig.order.clone(),
        0.5,
    );
    assert_eq!(motion.keys[1].angle, 360.);
    let mut input = PoseInput {
        bind: rig,
        motion,
        rotations: vec![
            JointRotation2D {
                bone: "root".into(),
                angle: 90.,
                weight: 1.,
            },
            JointRotation2D {
                bone: "root".into(),
                angle: 0.,
                weight: 0.5,
            },
        ],
        ..Default::default()
    };
    let out = solve(input.clone());
    assert_eq!(out.joints.len(), 2);
    let child = out.joints[0].position;
    assert!((child.x.0 - 2_f64.sqrt()).abs() < 1e-9 && (child.y.0 - 2_f64.sqrt()).abs() < 1e-9);
    input.bind.order.reverse();
    assert!(solve(input).joints.is_empty());
}

#[test]
fn overflowing_loot_does_not_publish_rewards_or_advance_the_stream() {
    let request = LootRequest {
        entries: vec![LootEntry {
            weight: 1,
            outcome: LootOutcome::Item("ore".into(), i64::MAX, i64::MAX),
        }],
        mode: LootDrawMode::WithReplacement,
        draws: 2,
        state: 47,
    };
    let rejected = super::economy::roll(request);
    assert_eq!(rejected.state, 47);
    assert_eq!(rejected.roll.result, LootResult::Overflow);
    assert!(rejected.roll.rewards.is_empty());
}

#[test]
fn turn_archive_checks_lengths_duplicates_and_the_active_seat_before_publishing() {
    use super::policy::{decode_turns, encode_turns};
    let saved = "game-turns-1 3 hero 6 4 1 hero -1 4 4 2 haste 3 1 slow -1 2"
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let recovered = decode_turns(saved.clone());
    assert!(recovered.valid);
    assert_eq!(encode_turns(recovered), saved);
    for n in 0..saved.len() {
        assert!(!decode_turns(saved[..n].to_vec()).valid);
    }
    for (i, token) in [
        (4, "7"),
        (5, "9223372036854775807"),
        (9, "3"),
        (10, "9223372036854775807"),
        (14, "haste"),
    ] {
        let mut broken = saved.clone();
        broken[i] = token.into();
        let rejected = decode_turns(broken);
        assert!(!rejected.valid && rejected.participants.is_empty());
    }
    let mut trailing = saved;
    trailing.push("!".into());
    assert!(!decode_turns(trailing).valid);
}

#[test]
fn motor_prediction_returns_the_actual_first_arrival() {
    use super::character::{controls, trial};
    let c = MotorConfig {
        map_columns: 8,
        body_height: Length(16.),
        body_width: Length(12.),
        speed: Length(120.),
        ..MotorConfig::standard()
    };
    let mut cells = vec![0; 16];
    cells.extend([1; 8]);
    let m = c.motor(crate::TileCells::Slice(&cells));
    let start = Point2D::new(Length(64.), Length(56.));
    let goal = Point2D::new(Length(112.), Length(56.));
    let input = TrialInput {
        start,
        goal,
        second: -1,
        seconds: 1. / 60.,
        ticks: 80,
        ..Default::default()
    };
    let result = trial(c.clone(), cells.clone().into(), input.clone());
    assert_eq!(result.arrival, 24);
    let mut s = MotorState::at(start);
    for tick in 0..result.arrival {
        assert_ne!(s.position, goal);
        let cmd = controls(input.clone(), s.position, c.speed, c.climb_speed, tick);
        s = m
            .advance(
                s,
                MotorInput {
                    seconds: input.seconds,
                    horizontal: cmd.horizontal,
                    ..Default::default()
                },
            )
            .state;
    }
    assert_eq!(s.position, goal);
    assert!(m.grounded(&s));
}
#[test]
fn blend_keeps_the_previous_thresholds_after_a_failed_reconfiguration() {
    use super::blend::{Line, interval, line};
    let mut table = Line::default();
    let key = |threshold| AnimationBlendPoint1D {
        threshold,
        clip: "clip".into(),
        cycle_seconds: 1.,
    };
    assert!(line(
        &mut table,
        BlendLine {
            points: vec![key(-1.), key(1.)]
        }
    ));
    assert!(!line(
        &mut table,
        BlendLine {
            points: vec![key(2.), key(2.)]
        }
    ));
    assert_eq!(interval(&mut table, 0.).weight, 0.5);
    assert_eq!(interval(&mut table, 1.).weight, 0.);
}

#[test]
fn repeated_or_skipped_portal_ticks_never_replay_a_transfer() {
    use super::portal::{Tracker, arm, sample};
    let mut tracker = Tracker::default();
    let before = Point3D::new(1., 0., 0.);
    let after = Point3D::new(-1., 0., 0.);
    let mouth = |x| PortalMouth3D {
        center: Point3D::new(x, 0., 0.),
        width: 2.,
        height: 2.,
        orientation: crate::Quaternion3D::IDENTITY,
    };
    let g = PortalSettings {
        enabled: true,
        entrance: mouth(0.),
        exit: mouth(10.),
        ..Default::default()
    };
    assert!(arm(&mut tracker, g.clone(), 3, before));
    assert_eq!(
        sample(&mut tracker, g.clone(), 3, after).transit,
        PortalTransit::NoCrossing
    );
    let pass = sample(&mut tracker, g.clone(), 4, after);
    assert_eq!(pass.transit, PortalTransit::Forward);
    assert!((pass.destination.x - 11.).abs() < 1e-9);
    assert_eq!(
        sample(&mut tracker, g.clone(), 4, before).transit,
        PortalTransit::NoCrossing
    );
    assert!(arm(&mut tracker, g.clone(), 6, before));
    assert_eq!(
        sample(&mut tracker, g, 8, after).transit,
        PortalTransit::NoCrossing
    );
}
#[test]
fn room_candidates_are_detached_and_bound_to_the_saved_world() {
    use super::rooms::{decode, encode, prepare};
    let section = GameSaveSection {
        id: "hall".into(),
        tokens: vec!["before".into()],
    };
    let archive = GameRoomArchive {
        valid: true,
        room: "hall".into(),
        entrance: "entry".into(),
        rooms: vec![section.clone()],
    };
    let rooms = RoomList {
        rooms: vec![GameRoom {
            id: "hall".into(),
            ..Default::default()
        }],
    };
    let saved = encode("story".into(), archive.clone());
    assert_eq!(
        decode("story".into(), saved.clone(), rooms.clone()),
        archive
    );
    assert!(!decode("another".into(), saved, rooms).valid);
    let mut next = prepare(RoomSwitch {
        target: "hall".into(),
        incoming: archive,
        ..Default::default()
    });
    next.entry.tokens.clear();
    assert_eq!(next.rooms, [section]);
}
#[test]
fn player_reassignment_mutes_held_keys_and_releases_before_connecting() {
    use super::input::{PlayerRouter, route};
    let mut r = PlayerRouter::default();
    let sample = |buttons| PadRoute {
        op: PadRouteOp::Submit,
        limit: 2,
        join: 256,
        snapshot: GamepadSnapshot {
            connected: true,
            device: 7,
            buttons,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(route(&mut r, sample(0)).accepted);
    assert_eq!(route(&mut r, sample(256)).deliver, 1);
    let swap = route(
        &mut r,
        PadRoute {
            op: PadRouteOp::Assign,
            device: 7,
            player: 2,
            limit: 2,
            ..Default::default()
        },
    );
    assert_eq!((swap.disconnect, swap.deliver), (1, 2));
    assert_eq!(route(&mut r, sample(257)).output.buttons, 1);
    assert_eq!(route(&mut r, sample(0)).output.buttons, 0);
    assert_eq!(route(&mut r, sample(256)).output.buttons, 256);
}

#[test]
fn nested_and_indexed_behavior_share_short_circuit_and_failed_compile_recovery() {
    use super::behavior::{Behavior, Tree, compile, visit};
    use BehaviorNodeKind as Kind;
    use BehaviorStatus::*;
    let nested = Behavior::Selector(vec![
        Behavior::Sequence(vec![Behavior::Leaf("guard"), Behavior::Leaf("act")]),
        Behavior::Invert(Box::new(Behavior::Leaf("rest"))),
    ]);
    let nodes = vec![
        (0, Kind::Selector),
        (1, Kind::Sequence),
        (2, Kind::Condition("guard".into())),
        (2, Kind::Action("act".into())),
        (1, Kind::Inverter),
        (2, Kind::Action("rest".into())),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (depth, kind))| BehaviorNode {
        id: i.to_string(),
        depth,
        kind,
    })
    .collect::<Vec<_>>();
    let mut tree = Tree::default();
    assert_eq!(
        compile(
            &mut tree,
            BehaviorDefinition {
                nodes: nodes.clone()
            }
        ),
        BehaviorIssue::Valid
    );
    assert_eq!(
        compile(&mut tree, BehaviorDefinition::default()),
        BehaviorIssue::Empty
    );
    for guard in [Success, Failure, Running] {
        let evaluate = |key: &str| match key {
            "guard" => guard,
            "act" => Running,
            _ => Failure,
        };
        let mut order = vec![];
        let expected = nested.tick(|&key| {
            order.push(key.to_owned());
            evaluate(key)
        });
        let mut visited = vec![];
        let mut query = visit(&mut tree, true, Failure);
        while !query.done {
            let key = match &nodes[query.index as usize].kind {
                Kind::Condition(k) | Kind::Action(k) => k,
                _ => panic!("expected leaf"),
            };
            visited.push(key.clone());
            query = visit(&mut tree, false, evaluate(key));
        }
        assert_eq!((visited, query.status), (order, expected));
    }
}

#[test]
fn inactive_circuit_still_ticks_holds_and_invalid_input_does_not_advance() {
    use super::circuit::Circuit;
    let mut circuit = Circuit::build(vec![
        CircuitNode {
            id: "out".into(),
            rule: CircuitRule::Hold(3),
            inputs: vec!["in".into()],
        },
        CircuitNode {
            id: "in".into(),
            rule: CircuitRule::Input,
            inputs: vec![],
        },
    ])
    .unwrap();
    let high = CircuitSignal {
        id: "in".into(),
        active: true,
    };
    assert_eq!(circuit.advance(std::slice::from_ref(&high)).indices, [1]);
    let failed = circuit.advance(&[high.clone(), high.clone()]);
    assert!(!failed.step.accepted);
    assert_eq!(failed.tick, 1);
    assert!(
        circuit
            .advance(std::slice::from_ref(&high))
            .indices
            .is_empty()
    );
    assert_eq!(circuit.advance(&[high]).indices, [0]);
    assert!(circuit.active("out"));
    assert_eq!(circuit.advance(&[]).indices, [1, 0]);
}

#[test]
fn building_and_exploration_transactions_keep_live_rows_on_rejection() {
    use super::grid::*;
    let mut g = BuildGrid::default();
    let route = RouteList {
        routes: vec![GridRoute { start: 0, goal: 2 }],
    };
    assert!(reset_build(&mut g, vec![0, 0, 0].into(), 3, route));
    let view = cells(&mut g);
    let wall = GridBuilding {
        id: "wall".into(),
        cell: 1,
        width: 1,
        height: 1,
    };
    assert_eq!(
        place(&mut g, wall.clone(), RouteList::default()),
        GridBuildResult::Unreachable
    );
    assert_eq!(g.tiles(), &[0, 0, 0]);
    assert_eq!(view.snapshot(), [0, 0, 0]);
    assert!(g.buildings().is_empty());
    let mut fog = Exploration::default();
    let map = VisionMap {
        key: "map".into(),
        size: 3,
        columns: 3,
    };
    let source = TileSightSource2D {
        position: Point2D::new(Length(5.), Length(5.)),
        radius: Length(4.),
    };
    let mut input = VisionInput {
        map: map.clone(),
        width: Length(10.),
        height: Length(10.),
        blocking: vec![1],
        sources: vec![source.clone(), source],
    };
    assert_eq!(observe(&mut fog, view.clone(), input.clone()), 1);
    let memory = states(&mut fog);
    input.sources.clear();
    assert_eq!(observe(&mut fog, view, input), 1);
    assert_eq!(memory.snapshot(), [1, 0, 0]);
    let mut bad = save(&mut fog, map.clone());
    bad.push("0".into());
    assert_eq!(load(&mut fog, map, bad, true), -1);
    assert_eq!(states(&mut fog), memory);
}
#[test]
fn zone_reuse_exits_before_enter_and_repeated_pulses_keep_the_original_period() {
    use super::contacts::ZoneTracker;
    use TriggerZoneEventKind::*;
    let mut tracker = ZoneTracker::default();
    let mut scan = ZoneScan {
        sensor: 2,
        step: 1,
        delay: 0,
        repeat: 2,
        same: true,
        enabled: true,
        targets: vec![TriggerZoneTarget {
            id: "a".into(),
            body: 1,
        }],
    };
    let mut apply = |s: &ZoneScan| {
        tracker
            .sample(s.clone(), |_, _| true)
            .events
            .into_iter()
            .map(|e| e.kind)
            .collect::<Vec<_>>()
    };
    assert_eq!(apply(&scan), [Entered, Pulse]);
    scan.step += 1;
    scan.repeat = 8;
    assert!(apply(&scan).is_empty());
    scan.step += 1;
    assert_eq!(apply(&scan), [Pulse]);
    scan.step += 1;
    scan.targets[0].body = 3;
    assert_eq!(apply(&scan), [Exited, Entered, Pulse]);
}

#[test]
fn clip_schedule_preserves_reverse_cue_identity_and_overlap_boundaries() {
    let clip = AnimationClip {
        name: "a".into(),
        duration: 2.,
        channels: vec![],
        cues: vec![AnimationCue {
            time: 0.,
            name: "end".into(),
        }],
    };
    let first = ClipSegment {
        clip: "a".into(),
        from: 0.,
        to: 2.,
        speed: 1.,
        overlap: 0.,
    };
    let second = ClipSegment {
        from: 2.,
        to: 0.,
        overlap: 1.,
        ..first.clone()
    };
    let plan = super::clips::schedule(ClipLibrary {
        clips: vec![clip],
        segments: vec![first, second],
    });
    assert_eq!(plan.duration, 3.);
    assert_eq!(plan.cues[1].time, 3.);
    assert!(plan.events[1].reversed);
    let (_, sample) = plan.sample(1.5).unwrap();
    assert_eq!(
        (sample.current, sample.previous, sample.weight),
        (1.5, 1.5, 0.5)
    );
    assert!(!plan.sample(2.).unwrap().1.blend);
}
