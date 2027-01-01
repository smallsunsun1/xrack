use animation_cues_ui::AnimationCueDemo;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Players {
    aot: AnimationCueDemo,
    interpreted: Instance,
}

impl Players {
    fn new() -> TestResult<Self> {
        const FILE: &str = "examples/puzzle3d/animation_cues.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("animation_cues.xr"),
            FILE,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
        let interpreted = program.create("AnimationCueDemo")?;
        let mut aot = AnimationCueDemo::new();
        aot.set_auto_clock(false);
        interpreted.set("auto-clock", false.into())?;
        Ok(Self { aot, interpreted })
    }

    fn synced() -> TestResult<Self> {
        let mut players = Self::new()?;
        players.aot.set_synced(true);
        players.interpreted.set("synced", true.into())?;
        players.aot.set_looping(true);
        players.interpreted.set("looping", true.into())?;
        Ok(players)
    }

    fn play(&mut self, clip: &str) -> TestResult {
        assert!(self.aot.invoke_play(clip.into()));
        assert_eq!(
            self.interpreted
                .invoke("play", &[Value::String(clip.into())])?,
            Some(true.into())
        );
        Ok(())
    }

    fn fade(&mut self, clip: &str, duration: f64) -> TestResult {
        assert!(self.aot.invoke_transition(clip.into(), duration));
        assert_eq!(
            self.interpreted
                .invoke("transition", &[Value::String(clip.into()), duration.into()])?,
            Some(true.into())
        );
        Ok(())
    }

    fn seek(&mut self, seconds: f64) -> TestResult {
        self.aot.invoke_seek(seconds);
        self.interpreted.invoke("seek", &[seconds.into()])?;
        Ok(())
    }

    fn tick(&mut self, seconds: f64) -> TestResult {
        self.aot.invoke_advance(seconds);
        self.interpreted.invoke("advance", &[seconds.into()])?;
        for (property, expected) in [
            ("clip", Value::String(self.aot.get_clip().into())),
            ("time", self.aot.get_time().into()),
            ("running", self.aot.get_running().into()),
            ("target", Value::String(self.aot.get_target().into())),
            ("target-time", self.aot.get_target_time().into()),
            ("blend", self.aot.get_blend().into()),
            ("markers-truncated", self.aot.get_markers_truncated().into()),
            ("gate-open", self.aot.get_gate_open().into()),
            ("delivered", self.aot.get_delivered().into()),
        ] {
            assert_eq!(self.interpreted.get(property)?, expected, "{property}");
        }
        assert_eq!(self.interpreted.take_error(), None);
        Ok(())
    }

    fn log(&self) -> TestResult<Vec<String>> {
        let native = self.aot.get_events();
        let actual = match self.interpreted.get("events")? {
            Value::StringList(events) => events,
            Value::StringModel(events) => events.into_snapshot(),
            value => return Err(format!("expected an event list, got {value:?}").into()),
        };
        assert_eq!(native, actual);
        Ok(actual)
    }

    fn clear(&mut self) -> TestResult {
        self.aot.invoke_clear_log();
        self.interpreted.invoke("clear-log", &[])?;
        Ok(())
    }

    fn rate(&mut self, rate: f64) -> TestResult {
        self.aot.set_rate(rate);
        self.interpreted.set("rate", rate.into())?;
        Ok(())
    }
}

#[test]
fn markers_follow_sampled_boundaries_and_seek_never_replays_them() -> TestResult {
    let mut players = Players::new()?;
    players.play("Slide")?;
    players.tick(0.25)?;
    assert_eq!(players.log()?, ["Slide/latch", "Slide/flash"]);
    assert!(players.aot.get_gate_open());
    players.aot.invoke_pause();
    players.interpreted.invoke("pause", &[])?;
    players.tick(2.0)?;
    players.seek(0.7)?;
    assert_eq!(players.log()?.len(), 2);
    players.aot.invoke_resume();
    players.interpreted.invoke("resume", &[])?;
    players.tick(0.05)?;
    assert_eq!(players.aot.get_time(), 0.75);
    assert!(players.aot.get_delivered());
    players.tick(0.25)?;
    players.tick(1.0)?;
    assert_eq!(
        players.log()?,
        [
            "Slide/latch",
            "Slide/flash",
            "Slide/accept",
            "Slide/seam-end",
            "finished/Slide"
        ]
    );

    players.clear()?;
    players.rate(-1.0)?;
    players.play("Slide")?;
    players.tick(0.25)?;
    players.tick(0.75)?;
    assert_eq!(
        players.log()?,
        [
            "Slide/accept",
            "Slide/latch",
            "Slide/flash",
            "Slide/seam-start",
            "finished/Slide"
        ]
    );
    Ok(())
}

#[test]
fn forward_and_reverse_loops_keep_seam_and_tied_marker_order() -> TestResult {
    let mut players = Players::new()?;
    players.aot.set_looping(true);
    players.interpreted.set("looping", true.into())?;
    for (rate, cycle, tail) in [
        (
            1.0,
            [
                "Slide/latch",
                "Slide/flash",
                "Slide/accept",
                "Slide/seam-end",
                "Slide/seam-start",
            ],
            &["Slide/latch", "Slide/flash"][..],
        ),
        (
            -1.0,
            [
                "Slide/accept",
                "Slide/latch",
                "Slide/flash",
                "Slide/seam-end",
                "Slide/seam-start",
            ],
            &["Slide/accept"][..],
        ),
    ] {
        players.clear()?;
        players.rate(rate)?;
        players.play("Slide")?;
        players.tick(2.25)?;
        let expected: Vec<_> = cycle
            .into_iter()
            .chain(cycle)
            .chain(tail.iter().copied())
            .collect();
        assert_eq!(players.aot.get_time(), if rate > 0.0 { 0.25 } else { 0.75 });
        assert_eq!(players.log()?, expected);
    }
    players.clear()?;
    players.rate(1.0)?;
    players.play("Step")?;
    players.seek(0.5)?;
    players.tick(1.0)?;
    assert_eq!(players.log()?, ["Step/critical", "Step/confirm"]);
    players.clear()?;
    players.rate(1.0)?;
    players.play("Slide")?;
    players.tick(10_000_000.5)?;
    assert_eq!(players.aot.get_time(), 0.5);
    assert_eq!(players.log()?.len(), 128);
    assert!(players.aot.get_markers_truncated());
    players.tick(0.25)?;
    assert_eq!(
        players.log()?.last().map(String::as_str),
        Some("Slide/accept")
    );
    assert!(!players.aot.get_markers_truncated());
    Ok(())
}

#[test]
fn fade_cues_follow_the_primary_clip_and_replacement_cancels_pending_events() -> TestResult {
    let mut players = Players::new()?;
    players.play("Slide")?;
    players.seek(0.125)?;
    players.fade("Turn", 0.5)?;
    players.fade("Slide", 0.25)?;
    players.tick(1.0)?;
    assert_eq!(players.aot.get_clip(), "Slide");
    assert_eq!(players.aot.get_time(), 0.5);
    assert_eq!(
        players.log()?,
        ["Slide/latch", "Slide/flash", "Turn/turn-ready"]
    );

    players.clear()?;
    players.aot.set_replace_on_latch(true);
    players.interpreted.set("replace-on-latch", true.into())?;
    players.play("Slide")?;
    players.tick(1.25)?;
    assert_eq!(players.aot.get_clip(), "Turn");
    assert_eq!(players.aot.get_time(), 0.0);
    assert!(players.aot.get_running());
    assert_eq!(players.log()?, ["Slide/latch"]);
    players.tick(0.125)?;
    assert_eq!(players.log()?, ["Slide/latch", "Turn/turn-started"]);
    Ok(())
}

#[test]
fn contact_warp_tracks_both_lengths_without_double_firing_at_handoff() -> TestResult {
    let mut players = Players::synced()?;
    players.play("Slide")?;
    players.seek(0.125)?;
    players.fade("Curve", 0.625)?;
    players.tick(0.)?;
    assert_eq!(players.aot.get_target(), "Curve");
    // Both contacts are at 0.25 s. The second occurs at 0.75 and 1.75.
    assert_eq!(players.aot.get_target_time(), 0.125);
    players.tick(0.125)?;
    assert_eq!(players.aot.get_target_time(), 0.25);
    assert_eq!(players.log()?, ["Slide/latch"]);
    players.tick(0.25)?;
    assert_eq!(players.aot.get_time(), 0.5);
    assert_eq!(players.aot.get_target_time(), 1.);
    players.tick(0.25)?;
    assert_eq!(players.aot.get_clip(), "Curve");
    assert_eq!(players.aot.get_time(), 1.75);
    players.tick(0.5)?;
    assert_eq!(players.aot.get_time(), 0.25);
    assert_eq!(
        players.log()?,
        ["Slide/latch", "Slide/accept", "Curve/latch"]
    );
    players.fade("Slide", 0.)?;
    players.tick(0.)?;
    assert_eq!(players.aot.get_time(), 0.25);
    assert_eq!(players.log()?.len(), 3);
    Ok(())
}

#[test]
fn reverse_contacts_queued_fades_and_normalized_fallback_are_continuous() -> TestResult {
    let mut players = Players::synced()?;
    players.rate(-1.)?;
    players.play("Slide")?;
    players.fade("Curve", 0.75)?;
    players.tick(0.)?;
    assert_eq!(players.aot.get_target_time(), 2.);
    players.tick(0.25)?;
    assert_eq!(players.aot.get_target_time(), 1.75);
    players.tick(0.5)?;
    assert_eq!(players.aot.get_clip(), "Curve");
    assert_eq!(players.aot.get_time(), 0.25);
    players.tick(0.5)?;
    assert_eq!(
        players.log()?,
        ["Slide/accept", "Slide/latch", "Curve/accept"]
    );

    players.clear()?;
    players.rate(1.)?;
    players.play("Slide")?;
    players.seek(0.25)?;
    players.fade("Curve", 0.25)?;
    players.fade("Turn", 0.25)?;
    // 0.5 s on Slide aligns with 1 s on Curve. Turn has no common tag
    // and receives the normalized phase of Curve at the next handoff.
    players.tick(0.625)?;
    assert_eq!(players.aot.get_clip(), "Turn");
    assert_eq!(players.aot.get_time(), 0.75);
    assert!(players.log()?.is_empty());

    players.play("Slide")?;
    players.seek(0.25)?;
    players.aot.set_looping(false);
    players.interpreted.set("looping", false.into())?;
    players.fade("Curve", 0.5)?;
    players.tick(0.125)?;
    assert_eq!(players.aot.get_target_time(), 0.125);
    Ok(())
}

#[test]
fn a_spatial_emitter_uses_the_baked_gltf_source_or_a_handwritten_override() -> TestResult {
    use xrack_runtime::{Component, Node};
    animation_cues_ui::xrack_assets()?.verify()?;
    const FILE: &str = "examples/puzzle3d/animation_cues.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("animation_cues.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("MotionSourceProbe")?;
    let mut aot = animation_cues_ui::MotionSourceProbe::new();
    fn samples(root: &Node) -> TestResult<Vec<[f32; 8]>> {
        let child = root.find("nozzle").ok_or("no nozzle")?;
        let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(group)) =
            child.properties.get("particle-emitters")
        else {
            return Ok(Vec::new());
        };
        let emitter = group.first().ok_or("missing emitter")?;
        assert_eq!(emitter.inherit_velocity, 0.6);
        assert_eq!(emitter.position, [0.5, 0., -0.25]);
        let keys = emitter.emission_track.keys();
        let births = emitter
            .samples(1.25, 4096)
            .map(|span| span.count)
            .sum::<u32>();
        // The rate contributes 12 live births. A stationary override adds none.
        if keys.len() > 1 {
            assert!(births > 12, "{births}");
        } else {
            assert_eq!(births, 12);
        }
        Ok(keys.to_vec())
    }
    let mut baked = None;
    for (clip, manual) in [
        ("Slide", false),
        ("missing", false),
        ("missing", true),
        ("Slide", true),
        ("Slide", false),
    ] {
        aot.set_clip(clip.into());
        aot.set_manual(manual);
        live.set("clip", Value::String(clip.into()))?;
        live.set("manual", manual.into())?;
        let keys = samples(&aot.render())?;
        assert_eq!(keys, samples(&live.render())?, "{clip} manual={manual}");
        if manual {
            assert_eq!(keys, [[2., 0., 0., 0., 0., 0., 0., 1.]]);
        } else if clip == "missing" {
            assert!(keys.is_empty());
        } else {
            assert!(keys.len() >= 3);
            assert!(keys.windows(2).all(|pair| pair[0][3] < pair[1][3]));
            assert!(keys.windows(2).any(|pair| pair[0][0] != pair[1][0]));
            assert_eq!(baked.get_or_insert_with(|| keys.clone()), &keys);
        }
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn split_warps_and_interrupted_skeletal_cuts_use_the_displayed_pose() -> TestResult {
    use xrack_runtime::Vector3D;
    const FILE: &str = "examples/puzzle3d/animation_cues.xr";
    animation_cues_ui::xrack_assets()?.verify()?;
    let preview = xrack_compiler::prepare_preview(
        include_str!("animation_cues.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("MotionHandoff")?;
    let mut app = animation_cues_ui::MotionHandoff::new();
    let close = |a: Vector3D, b: Vector3D| {
        assert!(
            (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs() < 1e-6,
            "{a:?} != {b:?}"
        );
    };
    let mut tick = |x: f64,
                    yaw: f64,
                    dt: f64,
                    d: f64,
                    duplicate: bool|
     -> TestResult<(bool, f64, Vector3D, bool)> {
        app.set_bone_x(x);
        app.set_yaw(yaw);
        app.set_duplicate(duplicate);
        live.set("bone-x", Value::Float(x))?;
        live.set("yaw", Value::Float(yaw))?;
        live.set("duplicate", Value::Bool(duplicate))?;
        let ok = app.invoke_step_pose(dt, d);
        assert_eq!(
            live.invoke("step-pose", &[dt.into(), d.into()])?,
            Some(Value::Bool(ok))
        );
        for (key, expected) in [
            ("position-x", Value::Float(app.get_position_x())),
            ("scale-x", Value::Float(app.get_scale_x())),
            ("forward", Value::Vector3D(app.get_forward())),
            ("carrying", Value::Bool(app.get_carrying())),
        ] {
            assert_eq!(live.get(key)?, expected, "{key}");
        }
        Ok((
            ok,
            app.get_position_x(),
            app.get_forward(),
            app.get_carrying(),
        ))
    };
    tick(0., 169., 0.1, 0., false)?;
    let old = tick(1., 179., 0.1, 0., false)?;
    let edge = tick(7., -179., 0., 0.5, false)?;
    assert_eq!(edge, (true, old.1, old.2, true));
    let after = tick(7.001, -178.99, 0.0001, 0., false)?;
    assert!((after.1 - 1.001).abs() < 1e-6 && after.2.x < -0.99);
    let invalid = tick(-9., 0., 0.1, 0., true)?;
    assert_eq!(invalid, (false, after.1, after.2, true));
    let interrupted = tick(-2., 90., 0., 0.2, false)?;
    assert_eq!(interrupted, (true, after.1, after.2, true));
    let settled = tick(-1., 90., 0.2, 0., false)?;
    assert!(settled.0 && !settled.3);
    assert_eq!(settled.1, -1.);
    app.invoke_reset_pose();
    live.invoke("reset-pose", &[])?;
    assert!(!app.get_carrying());
    app.invoke_restart();
    live.invoke("restart", &[])?;
    for (at, lane, turn, ok) in [
        (0.21, 1., -32., true),
        (0.52, 1., -32., true),
        (0.52, -2., 73., true),
        (0.51, -2., 73., false),
        (0.79, -2., 73., true),
        (1., -2., 73., true),
    ] {
        let before = app.get_placed();
        app.set_lane(lane);
        app.set_turn(turn);
        live.set("lane", Value::Float(lane))?;
        live.set("turn", Value::Float(turn))?;
        assert_eq!(app.invoke_follow(at), ok);
        assert_eq!(
            live.invoke("follow", &[Value::Float(at)])?,
            Some(Value::Bool(ok))
        );
        for (key, expected) in [
            ("placed", Value::Vector3D(app.get_placed())),
            ("direction", Value::Vector3D(app.get_direction())),
            ("cursor", Value::Float(app.get_cursor())),
        ] {
            assert_eq!(live.get(key)?, expected, "{key}");
        }
        if lane == 1. {
            close(app.get_placed(), app.get_fixed_goal());
        }
        if lane < 0. && at <= 0.52 {
            close(app.get_placed(), before);
        }
    }
    close(app.get_placed(), Vector3D::new(4., 0., -2.));
    close(
        app.get_direction(),
        Vector3D::new(73_f64.to_radians().cos(), 0., -73_f64.to_radians().sin()),
    );
    assert_eq!(live.take_error(), None);
    Ok(())
}
