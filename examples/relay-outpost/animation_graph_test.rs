use animation_graph_probe_ui::{
    AnimationGraphProbe, BlendMarkerProbe, RootMotionProbe, RootTurnProbe,
};
use animation_relay_ui::{AnimationRelay, RootMotionRelay};
use xrack_interpreter::{Instance, Program, ValueType};
use xrack_runtime::{RecordList, Value, Vector3D};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str, file: &str, source: &str) -> TestResult<Instance> {
    let path = format!("examples/relay-outpost/{file}");
    let preview = xrack_compiler::prepare_preview(source, &path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, &path, None)?;
    Ok(program.create(name)?)
}

fn compare(live: &Instance, properties: &[(&str, Value)]) -> TestResult {
    for (name, value) in properties {
        assert_eq!(live.get(name)?, *value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn graph_selects_valid_yet_specific_transitions_and_ignores_stale_completion() -> TestResult {
    let live = interpret(
        "AnimationGraphProbe",
        "animation-graph-probe.xr",
        include_str!("animation-graph-probe.xr"),
    )?;
    let mut aot = AnimationGraphProbe::new();
    let check = |aot: &AnimationGraphProbe| {
        compare(
            &live,
            &[
                ("state", aot.get_state().into()),
                ("ticket", aot.get_ticket().into()),
                ("state-index", aot.get_state_index().into()),
                ("transition-index", aot.get_transition_index().into()),
                ("blend", aot.get_blend().into()),
                ("completed", aot.get_completed().into()),
            ],
        )
    };
    for (id, expected) in [("invalid", false), ("idle", true)] {
        assert_eq!(aot.invoke_start(id.into()), expected);
        assert_eq!(
            live.invoke("start", &[id.to_owned().into()])?,
            Some(expected.into())
        );
    }
    assert!(!aot.invoke_complete(1));
    assert_eq!((aot.get_state_index(), aot.get_transition_index()), (0, -1));
    assert_eq!(
        live.invoke("complete", &[1_i64.into()])?,
        Some(false.into())
    );

    assert!(aot.invoke_signal("go".into()));
    assert_eq!(
        live.invoke("signal", &["go".to_owned().into()])?,
        Some(true.into())
    );
    assert_eq!(aot.get_state(), "action");
    assert_eq!(aot.get_ticket(), 2);
    assert_eq!((aot.get_state_index(), aot.get_transition_index()), (1, 1));
    assert_eq!(aot.get_blend(), 0.25);
    check(&aot)?;

    assert!(aot.invoke_signal("hit".into()));
    assert_eq!(
        live.invoke("signal", &["hit".to_owned().into()])?,
        Some(true.into())
    );
    assert_eq!(aot.get_state(), "hurt");
    for (ticket, accepted) in [(2_i64, false), (3, true), (3, false)] {
        assert_eq!(aot.invoke_complete(ticket), accepted);
        assert_eq!(
            live.invoke("complete", &[ticket.into()])?,
            Some(accepted.into())
        );
    }
    assert!(aot.get_completed());
    assert_eq!((aot.get_state_index(), aot.get_transition_index()), (2, 4));
    check(&aot)?;

    aot.invoke_stop();
    live.invoke("stop", &[])?;
    assert_eq!(
        (aot.get_state_index(), aot.get_transition_index()),
        (-1, -1)
    );
    check(&aot)?;
    assert!(aot.invoke_start("idle".into()));
    assert_eq!(
        live.invoke("start", &["idle".to_owned().into()])?,
        Some(true.into())
    );
    assert_eq!(aot.get_ticket(), 4);
    aot.set_blocked(true);
    live.set("blocked", true.into())?;
    assert!(aot.invoke_signal("go".into()));
    live.invoke("signal", &["go".to_owned().into()])?;
    assert_eq!(aot.get_state(), "fallback");
    assert_eq!((aot.get_state_index(), aot.get_transition_index()), (3, 0));
    check(&aot)?;

    aot.set_blocked(false);
    live.set("blocked", false.into())?;
    assert!(aot.invoke_start("idle".into()));
    live.invoke("start", &["idle".to_owned().into()])?;
    assert!(aot.invoke_signal("go".into()));
    live.invoke("signal", &["go".to_owned().into()])?;
    aot.set_return_enabled(true);
    live.set("return-enabled", true.into())?;
    assert!(aot.invoke_complete(7));
    assert_eq!(live.invoke("complete", &[7_i64.into()])?, Some(true.into()));
    assert_eq!(aot.get_state(), "idle");
    assert_eq!(aot.get_ticket(), 8);
    assert_eq!((aot.get_state_index(), aot.get_transition_index()), (0, 5));
    assert!(!aot.get_completed());
    check(&aot)
}

fn check_players(aot: &AnimationRelay, live: &Instance) -> TestResult {
    compare(
        live,
        &[
            ("state", aot.get_state().into()),
            ("ticket", aot.get_ticket().into()),
            ("state-index", aot.get_state_index().into()),
            ("transition-index", aot.get_transition_index().into()),
            ("moving", aot.get_moving().into()),
            ("flat-clip", aot.get_flat_clip().into()),
            ("flat-frame", aot.get_flat_frame().into()),
            ("depth-clip", aot.get_depth_clip().into()),
            ("depth-target", aot.get_depth_target().into()),
            ("depth-blend", aot.get_depth_blend().into()),
            ("completed-actions", aot.get_completed_actions().into()),
            ("flat-cues", aot.get_flat_cues().into()),
            ("depth-cues", aot.get_depth_cues().into()),
        ],
    )
}

#[test]
fn both_players_blend_locomotion_and_finish_an_interrupted_action_consistently() -> TestResult {
    let live = interpret(
        "AnimationRelay",
        "animation-relay.xr",
        include_str!("animation-relay.xr"),
    )?;
    let mut aot = AnimationRelay::new();
    aot.invoke_start();
    live.invoke("start", &[])?;
    assert_eq!(aot.get_state(), "idle");
    assert_eq!(aot.get_flat_clip(), "Idle");
    assert_eq!(aot.get_depth_clip(), "Idle");
    check_players(&aot, &live)?;

    aot.invoke_toggle_movement();
    live.invoke("toggle-movement", &[])?;
    aot.invoke_advance(0.25);
    live.invoke("advance", &[0.25_f64.into()])?;
    assert_eq!(aot.get_state(), "moving");
    assert_eq!(aot.get_depth_target(), "Run");
    assert_eq!(aot.get_depth_blend(), 0.5);
    check_players(&aot, &live)?;

    aot.invoke_strike();
    live.invoke("strike", &[])?;
    aot.invoke_advance(0.25);
    live.invoke("advance", &[0.25_f64.into()])?;
    assert_eq!(aot.get_state(), "strike");
    assert!(aot.get_depth_target().is_empty());
    assert_eq!(aot.get_depth_clip(), "Pulse");
    assert_eq!(aot.get_flat_cues(), 0);

    aot.invoke_hit();
    live.invoke("hit", &[])?;
    for _ in 0..4 {
        aot.invoke_advance(0.25);
        live.invoke("advance", &[0.25_f64.into()])?;
        check_players(&aot, &live)?;
    }
    assert_eq!(aot.get_state(), "moving");
    assert_eq!(aot.get_completed_actions(), 1);
    assert_eq!((aot.get_flat_cues(), aot.get_depth_cues()), (0, 0));

    aot.invoke_strike();
    live.invoke("strike", &[])?;
    aot.invoke_advance(0.5);
    live.invoke("advance", &[0.5_f64.into()])?;
    assert_eq!((aot.get_flat_cues(), aot.get_depth_cues()), (1, 1));
    aot.invoke_toggle_movement();
    live.invoke("toggle-movement", &[])?;
    assert_eq!(aot.get_state(), "strike");
    aot.invoke_advance(0.5);
    live.invoke("advance", &[0.5_f64.into()])?;
    assert_eq!(aot.get_state(), "idle");
    assert_eq!(aot.get_ticket(), 7);
    assert_eq!(aot.get_completed_actions(), 2);
    check_players(&aot, &live)
}

#[test]
fn speed_blends_neighboring_clips_and_keeps_the_2d_and_3d_phase() -> TestResult {
    let live = interpret(
        "BlendSpaceRelay",
        "animation-relay.xr",
        include_str!("animation-relay.xr"),
    )?;
    let mut aot = animation_relay_ui::BlendSpaceRelay::new();
    assert!(aot.invoke_start());
    assert_eq!(live.invoke("start", &[])?, Some(true.into()));

    let check = |aot: &animation_relay_ui::BlendSpaceRelay| {
        compare(
            &live,
            &[
                ("phase-sampled", aot.get_phase_sampled().into()),
                ("from-clip", aot.get_from_clip().into()),
                ("to-clip", aot.get_to_clip().into()),
                ("to-weight", aot.get_to_weight().into()),
                ("cycle-seconds", aot.get_cycle_seconds().into()),
                ("sprite-frame", aot.get_sprite_frame().into()),
                ("from-time", aot.get_from_time().into()),
                ("to-time", aot.get_to_time().into()),
            ],
        )
    };
    let step = |aot: &mut animation_relay_ui::BlendSpaceRelay, speed: f64, seconds: f64| {
        aot.set_speed(speed);
        live.set("speed", speed.into())?;
        let accepted = aot.invoke_step(seconds);
        assert_eq!(
            live.invoke("step", &[seconds.into()])?,
            Some(accepted.into())
        );
        check(aot)?;
        Ok::<_, Box<dyn std::error::Error>>(accepted)
    };

    assert!(step(&mut aot, 0.25, 0.75)?);
    assert_eq!(aot.get_from_clip(), "Step");
    assert_eq!(aot.get_to_clip(), "Slide");
    assert_eq!(aot.get_to_weight(), 0.5);
    assert_eq!(aot.get_cycle_seconds(), 1.5);
    assert_eq!(aot.get_phase_sampled(), 0.5);
    assert_eq!(aot.get_sprite_frame(), 2);
    assert!(aot.get_from_time() > 0.0);
    assert!(aot.get_to_time() > 0.0);

    assert!(step(&mut aot, 0.5, 0.0)?);
    assert_eq!(aot.get_from_clip(), "Slide");
    assert!(aot.get_to_clip().is_empty());
    assert_eq!(aot.get_phase_sampled(), 0.5);

    assert!(step(&mut aot, 0.75, 0.0)?);
    assert_eq!(aot.get_from_clip(), "Slide");
    assert_eq!(aot.get_to_clip(), "Turn");
    assert_eq!(aot.get_to_weight(), 0.5);
    assert_eq!(aot.get_phase_sampled(), 0.5);
    assert_eq!(aot.get_sprite_frame(), 5);

    assert!(step(&mut aot, 1.5, 0.375)?);
    assert_eq!(aot.get_from_clip(), "Turn");
    assert!(aot.get_to_clip().is_empty());
    assert_eq!(aot.get_phase_sampled(), 0.25);
    assert_eq!(aot.get_sprite_frame(), 4);

    assert!(step(&mut aot, -1.0, -1.0)?);
    assert_eq!(aot.get_from_clip(), "Step");
    assert!(aot.get_to_clip().is_empty());
    assert_eq!(aot.get_phase_sampled(), 0.75);

    assert!(!step(&mut aot, 0.8, f64::INFINITY)?);
    assert_eq!(aot.get_from_clip(), "Step");
    assert_eq!(aot.get_phase_sampled(), 0.75);
    assert!(!aot.invoke_configure(Vec::new()));
    let point_type = live
        .callbacks()
        .find_map(|(name, parameters, _)| match (name, parameters) {
            ("configure", [ValueType::RecordList(point_type)]) => Some(point_type),
            _ => None,
        })
        .ok_or("missing blend point type")?;
    assert_eq!(
        live.invoke(
            "configure",
            &[Value::RecordList(RecordList::new(
                point_type.clone(),
                vec![]
            ))]
        )?,
        Some(false.into())
    );
    assert!(step(&mut aot, 0.5, 0.0)?);
    assert_eq!(aot.get_from_clip(), "Slide");
    assert_eq!(aot.get_phase_sampled(), 0.75);
    Ok(())
}

#[test]
fn blend_marker_delivery_is_ordered_shared_and_safe_to_seek_during() -> TestResult {
    let live = interpret(
        "BlendMarkerProbe",
        "animation-graph-probe.xr",
        include_str!("animation-graph-probe.xr"),
    )?;
    let mut aot = BlendMarkerProbe::new();
    assert!(aot.invoke_start());
    assert_eq!(live.invoke("start", &[])?, Some(true.into()));

    let advance = |aot: &mut BlendMarkerProbe, axis: f64, seconds: f64| {
        assert!(aot.invoke_advance(axis, seconds));
        assert_eq!(
            live.invoke("advance", &[axis.into(), seconds.into()])?,
            Some(true.into())
        );
        compare(
            &live,
            &[
                ("phase", aot.get_phase().into()),
                ("delivered", aot.get_delivered().into()),
                ("count", aot.get_count().into()),
                ("observed-phase", aot.get_observed_phase().into()),
                ("truncated", aot.get_truncated().into()),
            ],
        )
    };
    for (axis, seconds, phase, markers) in [
        (0.0, 0.25, 0.25, "+First +Second "),
        (1.0, 0.0, 0.25, ""),
        (0.0, 1.125, 0.375, "+Late +Cycle +First +Second "),
        (0.0, -0.625, 0.75, "-First -Second -Cycle -Late "),
    ] {
        advance(&mut aot, axis, seconds)?;
        assert_eq!(aot.get_phase(), phase);
        assert_eq!(aot.get_delivered(), markers);
        if !markers.is_empty() {
            assert_eq!(aot.get_observed_phase(), phase);
        }
        assert!(!aot.get_truncated());
    }

    aot.set_phase(0.0);
    live.set("phase", 0.0_f64.into())?;
    advance(&mut aot, 0.0, 100.0)?;
    assert_eq!(aot.get_count(), 128);
    assert!(aot.get_truncated());
    assert_eq!(aot.get_phase(), 0.0);

    aot.set_seek_during_marker(true);
    live.set("seek-during-marker", true.into())?;
    advance(&mut aot, 0.0, 0.875)?;
    assert_eq!(aot.get_delivered(), "+First ");
    assert_eq!(aot.get_observed_phase(), 0.875);
    assert_eq!(aot.get_phase(), 0.125);
    assert!(!aot.get_truncated());
    Ok(())
}

#[test]
fn root_motion_along_the_same_clip_reaches_both_collision_controllers() -> TestResult {
    let live = interpret(
        "RootMotionRelay",
        "animation-relay.xr",
        include_str!("animation-relay.xr"),
    )?;
    let mut aot = RootMotionRelay::new();
    for (from, to, expected, expected_time) in [
        (0.0, 0.25, 0.5, 0.25),
        (0.75, 1.25, 1.0, 0.25),
        (0.25, 2.75, 5.0, 0.75),
        (1.25, -0.25, -3.0, 0.75),
    ] {
        let result = aot.invoke_sample(from, to);
        assert!(result.valid);
        assert_eq!(result.displacement.x, expected);
        assert_eq!(result.time, expected_time);
        let Some(Value::Record(dynamic)) = live.invoke("sample", &[from.into(), to.into()])? else {
            return Err("missing root motion sample".into());
        };
        assert_eq!(dynamic.field("valid"), Some(&Value::Bool(true)));
        assert_eq!(dynamic.field("time"), Some(&Value::Float(expected_time)));
        assert_eq!(
            dynamic.field("displacement"),
            Some(&Value::Vector3D(result.displacement))
        );
        assert_eq!(
            dynamic.field("pose-translation"),
            Some(&Value::Vector3D(result.pose_translation))
        );
        assert_eq!(result.pose_translation.x, 0.0);
    }

    assert!(aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    let step = |aot: &mut RootMotionRelay, frames, backwards: bool| {
        for _ in 0..frames {
            assert!(aot.invoke_step(backwards));
            assert_eq!(live.invoke("step", &[backwards.into()])?, Some(true.into()));
        }
        compare(
            &live,
            &[
                ("desired-x", aot.get_desired_x().into()),
                ("planar-x", aot.get_planar_x().into()),
                ("depth-x", aot.get_depth_x().into()),
                ("planar-blocked", aot.get_planar_blocked().into()),
                ("depth-blocked", aot.get_depth_blocked().into()),
                ("pose-time", aot.get_pose_time().into()),
            ],
        )
    };
    step(&mut aot, 60, false)?;
    assert!((aot.get_desired_x() - 0.68).abs() < 0.001);
    assert!((aot.get_planar_x() - 2.03).abs() < 0.001);
    assert!((aot.get_depth_x() - aot.get_planar_x()).abs() < 0.02);
    assert!(!aot.get_planar_blocked());
    assert!(!aot.get_depth_blocked());

    step(&mut aot, 120, false)?;
    assert!((aot.get_desired_x() - 2.04).abs() < 0.001);
    assert!((aot.get_planar_x() - 2.76).abs() < 0.005);
    assert!((aot.get_depth_x() - aot.get_planar_x()).abs() < 0.02);
    assert!(aot.get_planar_blocked());
    assert!(aot.get_depth_blocked());

    step(&mut aot, 30, true)?;
    assert!((aot.get_planar_x() - 2.42).abs() < 0.005);
    assert!((aot.get_depth_x() - aot.get_planar_x()).abs() < 0.02);
    assert!(!aot.get_planar_blocked());
    assert!(!aot.get_depth_blocked());
    Ok(())
}

#[test]
fn root_motion_clamps_and_preserves_vertical_pose_by_default() -> TestResult {
    let live = interpret(
        "RootMotionProbe",
        "animation-graph-probe.xr",
        include_str!("animation-graph-probe.xr"),
    )?;
    let mut aot = RootMotionProbe::new();
    assert!(aot.get_available());
    for horizontal_only in [true, false] {
        aot.set_horizontal_only(horizontal_only);
        live.set("horizontal-only", horizontal_only.into())?;
        let landed = aot.invoke_land(-0.25, 1.25);
        assert!(landed.valid);
        assert_eq!(
            landed.displacement,
            Vector3D::new(3., if horizontal_only { 0. } else { 2. }, 1.)
        );
        let Some(Value::Record(result)) =
            live.invoke("land", &[(-0.25_f64).into(), 1.25_f64.into()])?
        else {
            return Err("missing landing motion".into());
        };
        assert_eq!(
            result.field("displacement"),
            Some(&Value::Vector3D(landed.displacement))
        );
        let sample = aot.invoke_sample(-0.25, 1.25);
        assert_eq!(landed.pose_translation, sample.pose_translation);
        assert!(sample.valid);
        assert_eq!(sample.time, 1.0);
        assert!((sample.displacement.x - 0.45).abs() < 0.00001);
        let (expected_y, expected_pose_y) = if horizontal_only {
            (0.0, 0.02)
        } else {
            (0.02, 0.0)
        };
        assert!((sample.displacement.y - expected_y).abs() < 0.00001);
        assert!((sample.pose_translation.y - expected_pose_y).abs() < 0.00001);
        let Some(Value::Record(dynamic)) =
            live.invoke("sample", &[(-0.25_f64).into(), 1.25_f64.into()])?
        else {
            return Err("missing vertical root motion sample".into());
        };
        assert_eq!(dynamic.field("time"), Some(&Value::Float(sample.time)));
        assert_eq!(
            dynamic.field("displacement"),
            Some(&Value::Vector3D(sample.displacement))
        );
        assert_eq!(
            dynamic.field("pose-translation"),
            Some(&Value::Vector3D(sample.pose_translation))
        );
    }
    assert!(!aot.invoke_sample(0.0, f64::NAN).valid);
    aot.set_node("#404".into());
    live.set("node", "#404".to_owned().into())?;
    assert!(!aot.get_available());
    assert_eq!(live.get("available")?, false.into());
    assert!(!aot.invoke_sample(0.0, 1.0).valid);
    Ok(())
}

#[test]
fn blend_motion_weights_steps_without_jumps_between_clip_offsets() -> TestResult {
    let live = interpret(
        "RootMotionRelay",
        "animation-relay.xr",
        include_str!("animation-relay.xr"),
    )?;
    let mut aot = RootMotionRelay::new();
    assert!(aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));

    let advance = |aot: &mut RootMotionRelay, weight: f64, frames: usize, backwards: bool| {
        aot.set_speed_blend(weight);
        live.set("speed-blend", weight.into())?;
        let before = aot.get_desired_x();
        let phase = aot.get_phase();
        let depth = aot.get_depth_x();
        assert!(aot.invoke_sample_speed());
        assert_eq!(live.invoke("sample-speed", &[])?, Some(true.into()));
        let expected_weight = if weight == 1.0 { 0.0 } else { weight };
        assert_eq!(aot.get_blend_weight(), expected_weight);
        assert_eq!(aot.get_desired_x(), before);
        assert_eq!(aot.get_depth_x(), depth);
        assert_eq!(aot.get_phase(), phase);

        for _ in 0..frames {
            assert!(aot.invoke_step(backwards));
            assert_eq!(live.invoke("step", &[backwards.into()])?, Some(true.into()));
        }
        let duration = 1.0 - weight * 0.25;
        let distance = 2.0 + weight * 2.0;
        let expected = (if backwards { -1.0 } else { 1.0 }) * frames as f64 * distance * 0.34
            / (60.0 * duration);
        assert!((aot.get_desired_x() - before - expected).abs() < 0.00001);
        assert!(
            (aot.get_depth_x() - aot.get_planar_x()).abs() < 0.02,
            "mix {weight}, frames {frames}, backwards {backwards}: planar {}, depth {}, requested {}",
            aot.get_planar_x(),
            aot.get_depth_x(),
            aot.get_desired_x(),
        );
        compare(
            &live,
            &[
                ("phase", aot.get_phase().into()),
                ("blend-weight", aot.get_blend_weight().into()),
                ("pose-time", aot.get_pose_time().into()),
                ("desired-x", aot.get_desired_x().into()),
                ("planar-x", aot.get_planar_x().into()),
                ("depth-x", aot.get_depth_x().into()),
            ],
        )
    };

    advance(&mut aot, 0.0, 1, false)?;
    advance(&mut aot, 0.5, 1, false)?;
    advance(&mut aot, 1.0, 1, false)?;
    advance(&mut aot, 0.5, 60, false)?;
    advance(&mut aot, 0.5, 60, true)?;
    assert!(aot.get_planar_x() < 1.5);
    assert!(!aot.get_planar_blocked());
    assert!(!aot.get_depth_blocked());
    Ok(())
}

#[test]
fn root_turn_composes_loop_transforms_and_keeps_visual_pitch() -> TestResult {
    let live = interpret(
        "RootTurnProbe",
        "animation-graph-probe.xr",
        include_str!("animation-graph-probe.xr"),
    )?;
    let mut aot = RootTurnProbe::new();
    for (from, to, dx, dz, facing_x, facing_z) in [
        (0.0, 0.75, 0.6, -0.6, 0.0, -1.0),
        (0.0, 1.5, 0.0, -1.2, -1.0, 0.0),
        (0.0, 3.0, 0.0, 0.0, 1.0, 0.0),
        (0.0, -0.75, -0.6, -0.6, 0.0, 1.0),
    ] {
        let sample = aot.invoke_turn_sample(from, to);
        assert!(sample.valid);
        assert!((sample.displacement.x - dx).abs() < 0.00001);
        assert!((sample.displacement.z - dz).abs() < 0.00001);
        let facing = sample.rotation.rotate(Vector3D::new(1.0, 0.0, 0.0));
        assert!((facing.x - facing_x).abs() < 0.00001);
        assert!((facing.z - facing_z).abs() < 0.00001);
        let Some(Value::Record(dynamic)) = live.invoke("turn-sample", &[from.into(), to.into()])?
        else {
            return Err("missing periodic root turn sample".into());
        };
        assert_eq!(
            dynamic.field("displacement"),
            Some(&Value::Vector3D(sample.displacement)),
        );
        assert_eq!(
            dynamic.field("rotation"),
            Some(&Value::Quaternion3D(sample.rotation)),
        );
    }
    let first = aot.invoke_turn_sample(0.0, 0.375);
    let second = aot.invoke_turn_sample(0.375, 0.75);
    let second_in_initial_frame = first.rotation.rotate(second.displacement);
    assert!((first.displacement.x + second_in_initial_frame.x - 0.6).abs() < 0.00001);
    assert!((first.displacement.z + second_in_initial_frame.z + 0.6).abs() < 0.00001);
    assert_eq!(first.displacement.y, 0.0);
    assert!((first.pose_translation.y - 0.10).abs() < 0.00001);
    let visual_up = first.pose_rotation.rotate(Vector3D::new(0.0, 1.0, 0.0));
    assert!((visual_up.y - 0.18_f64.cos()).abs() < 0.00001);
    let Some(Value::Record(dynamic)) =
        live.invoke("turn-sample", &[0.0_f64.into(), 0.375_f64.into()])?
    else {
        return Err("missing root turn pose".into());
    };
    assert_eq!(
        dynamic.field("pose-rotation"),
        Some(&Value::Quaternion3D(first.pose_rotation))
    );
    assert_eq!(
        dynamic.field("pose-scale"),
        Some(&Value::Vector3D(first.pose_scale))
    );

    let blend = aot.invoke_one_blended_cycle();
    assert!(blend.valid);
    assert!((blend.displacement.x - 1.3).abs() < 0.00001);
    assert!((blend.displacement.z + 0.3).abs() < 0.00001);
    let facing = blend.rotation.rotate(Vector3D::new(1.0, 0.0, 0.0));
    assert!((facing.x - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.00001);
    assert!((facing.z + std::f64::consts::FRAC_1_SQRT_2).abs() < 0.00001);
    let Some(Value::Record(dynamic)) = live.invoke("one-blended-cycle", &[])? else {
        return Err("missing blended root turn sample".into());
    };
    assert_eq!(
        dynamic.field("rotation"),
        Some(&Value::Quaternion3D(blend.rotation))
    );
    assert_eq!(
        dynamic.field("displacement"),
        Some(&Value::Vector3D(blend.displacement))
    );
    Ok(())
}

#[test]
fn an_authored_turn_redirects_both_actors_and_keeps_rail_collision() -> TestResult {
    let live = interpret(
        "RootMotionRelay",
        "animation-relay.xr",
        include_str!("animation-relay.xr"),
    )?;
    let mut aot = RootMotionRelay::new();
    assert!(aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    assert!(aot.invoke_request_turn());
    assert_eq!(live.invoke("request-turn", &[])?, Some(true.into()));
    assert!(!aot.invoke_request_turn());
    assert_eq!(live.invoke("request-turn", &[])?, Some(false.into()));
    assert!((aot.get_planar_x() - 1.35).abs() < 0.00001);
    assert_eq!(aot.get_heading(), 0.0);

    let step = |aot: &mut RootMotionRelay, frames: usize| -> TestResult {
        for _ in 0..frames {
            assert!(aot.invoke_step(false));
            assert_eq!(live.invoke("step", &[false.into()])?, Some(true.into()));
        }
        compare(
            &live,
            &[
                ("heading", aot.get_heading().into()),
                ("turning", aot.get_turning().into()),
                ("planar-x", aot.get_planar_x().into()),
                ("planar-z", aot.get_planar_z().into()),
                ("depth-x", aot.get_depth_x().into()),
                ("depth-z", aot.get_depth_z().into()),
                ("planar-blocked", aot.get_planar_blocked().into()),
                ("depth-blocked", aot.get_depth_blocked().into()),
            ],
        )
    };

    step(&mut aot, 15)?;
    assert!(aot.get_turning());
    assert_eq!(aot.get_heading().round(), 30.0);
    step(&mut aot, 30)?;
    assert!(!aot.get_turning());
    assert!((aot.get_heading() - 90.0).abs() < 0.001);
    assert!((aot.get_planar_x() - 1.554).abs() < 0.001);
    assert!((aot.get_planar_z() - 2.296).abs() < 0.001);
    assert!((aot.get_depth_z() - aot.get_planar_z()).abs() < 0.02);
    assert_eq!(aot.get_phase(), 0.0);

    step(&mut aot, 30)?;
    assert!((aot.get_planar_x() - 1.554).abs() < 0.001);
    assert!((aot.get_planar_z() - 1.956).abs() < 0.001);
    step(&mut aot, 90)?;
    assert!(aot.get_planar_blocked());
    assert!(aot.get_depth_blocked());
    assert!((aot.get_planar_z() - 1.24).abs() < 0.005);
    assert!((aot.get_depth_z() - aot.get_planar_z()).abs() < 0.02);
    Ok(())
}

#[test]
fn root_warp_reaches_a_local_target_across_a_loop_and_preserves_the_pose() -> TestResult {
    let live = interpret(
        "RootTurnProbe",
        "animation-graph-probe.xr",
        include_str!("animation-graph-probe.xr"),
    )?;
    let mut aot = RootTurnProbe::new();
    let start = 0.375;
    let end = 1.125;
    let target = Vector3D::new(-1.4, 8., 0.75);
    let yaw = -30.;
    let axis = Vector3D::new(1., 0., 0.);
    let mut sample = |a: f64, b: f64, left: f64, right: f64| -> TestResult<_> {
        let result = aot.invoke_align_turn(a, b, left, right, target, yaw);
        let Some(Value::Record(row)) = live.invoke(
            "align-turn",
            &[
                a.into(),
                b.into(),
                left.into(),
                right.into(),
                Value::Vector3D(target),
                yaw.into(),
            ],
        )?
        else {
            return Err("missing warped step".into());
        };
        assert_eq!(row.field("valid"), Some(&Value::Bool(result.valid)));
        assert_eq!(
            row.field("displacement"),
            Some(&Value::Vector3D(result.displacement))
        );
        assert_eq!(
            row.field("rotation"),
            Some(&Value::Quaternion3D(result.rotation))
        );
        if result.valid {
            let original = aot.invoke_turn_sample(a, b);
            assert_eq!(result.time, original.time);
            assert_eq!(result.pose_translation, original.pose_translation);
            assert_eq!(result.pose_scale, original.pose_scale);
            assert_eq!(result.pose_rotation, original.pose_rotation);
            if (a <= left && b <= left) || (a >= right && b >= right) {
                assert_eq!(result.displacement, original.displacement);
                assert_eq!(result.rotation, original.rotation);
            }
        }
        Ok(result)
    };
    let near = |a: Vector3D, b: Vector3D| {
        assert!(
            (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6 && (a.z - b.z).abs() < 1e-6,
            "{a:?} != {b:?}"
        );
    };
    let warped = sample(start, end, start, end)?;
    assert!(warped.valid);
    near(warped.displacement, Vector3D::new(target.x, 0., target.z));
    near(
        warped.rotation.rotate(axis),
        Vector3D::new(yaw.to_radians().cos(), 0., 0.5),
    );
    let path = [0., start, 0.46, 0.65, 0.78, 0.9375, end, 1.25, 1.8];
    let mut reversed = path;
    reversed.reverse();
    for points in [path, reversed] {
        let entire = sample(points[0], points[points.len() - 1], start, end)?;
        let mut pos = Vector3D::new(0., 0., 0.);
        let mut rotation = xrack_runtime::Quaternion3D::IDENTITY;
        for step in points.windows(2) {
            let seg = sample(step[0], step[1], start, end)?;
            assert!(seg.valid);
            let d = rotation.rotate(seg.displacement);
            pos = Vector3D::new(pos.x + d.x, pos.y + d.y, pos.z + d.z);
            rotation = seg.rotation.then(rotation);
        }
        near(pos, entire.displacement);
        near(rotation.rotate(axis), entire.rotation.rotate(axis));
    }
    assert!(!sample(0., 0.25, start, start)?.valid);
    assert!(!sample(0., 0.25, end, start)?.valid);
    assert_eq!(live.take_error(), None);
    assert!(
        !aot.invoke_align_turn(start, end, start, end, target, f64::INFINITY)
            .valid
    );
    Ok(())
}
