use stride_motion_probe_ui::StrideMotionProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Value, Vector3D};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
struct Pair {
    aot: StrideMotionProbe,
    live: Instance,
}

impl Pair {
    fn new(turning: bool, invalid: bool) -> TestResult<Self> {
        let path = "examples/relay-outpost/stride-motion-probe.xr";
        let prepared = xrack_compiler::prepare_preview(
            include_str!("stride-motion-probe.xr"),
            path,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&prepared.module, path, None)?;
        let mut aot = StrideMotionProbe::new();
        let live = program.create("StrideMotionProbe")?;
        assert!(aot.invoke_setup(turning, invalid));
        assert_eq!(
            live.invoke("setup", &[turning.into(), invalid.into()])?,
            Some(true.into())
        );
        let pair = Self { aot, live };
        pair.check(false)?;
        Ok(pair)
    }
    fn check(&self, valid: bool) -> TestResult {
        assert_eq!(self.aot.get_valid(), valid);
        assert_eq!(self.aot.get_layer_count(), if valid { 3 } else { 0 });
        for (name, value) in [
            ("phase", self.aot.get_phase().into()),
            ("valid", valid.into()),
            ("shift", Value::Vector3D(self.aot.get_shift())),
            ("movement", Value::Vector3D(self.aot.get_movement())),
            ("planar", Value::Vector2D(self.aot.get_planar())),
            ("turn", Value::Quaternion3D(self.aot.get_turn())),
            ("up-y", self.aot.get_up_y().into()),
            ("layer-count", self.aot.get_layer_count().into()),
            ("pose-count", self.aot.get_pose_count().into()),
            ("residual", Value::Vector3D(self.aot.get_residual())),
        ] {
            assert_eq!(self.live.get(name)?, value, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }
    fn sample(&mut self, x: f64, y: f64, time: f64, ok: bool) -> TestResult {
        assert_eq!(self.aot.invoke_sample(x, y, time), ok);
        assert_eq!(
            self.live
                .invoke("sample", &[x.into(), y.into(), time.into()])?,
            Some(ok.into())
        );
        self.check(ok)
    }
}
fn near(value: f64, target: f64) {
    assert!((value - target).abs() < 1e-5, "{value} != {target}");
}

#[test]
fn each_clip_contributes_its_own_interval_across_wraps_and_reversals() -> TestResult {
    let mut pair = Pair::new(false, false)?;
    for (x, y, seconds) in [
        (0.25, 0.5, 0.875),
        (0.25, 0.5, 0.25),
        (1.0, 0.0, 0.0),
        (0.0, 1.0, -2.75),
        (0.25, 0.75, 3.0),
        (0.0, 0.0, 1.0),
    ] {
        pair.sample(x, y, seconds, true)?;
        let motion = pair.aot.get_shift();
        near(motion.x, 2.5 * x * seconds);
        near(motion.y, 0.);
        near(motion.z, 2.0 * y * seconds);
        assert_eq!(pair.aot.get_residual(), Vector3D::new(0., 0., 0.));
        assert_eq!(pair.aot.get_pose_count(), 0);
    }
    pair.aot.set_heading(90.);
    pair.live.set("heading", 90.0.into())?;
    pair.sample(0.25, 0.5, 1., true)?;
    let delta = pair.aot.get_movement();
    near(delta.x, 0.4);
    near(delta.z, -0.25);
    let planar = pair.aot.get_planar();
    near(planar.x.0, delta.x * 40.);
    near(planar.y.0, delta.z * 40.);
    Ok(())
}

#[test]
fn a_missing_unused_clip_is_harmless_but_a_missing_contributor_or_child_root_rejects_motion()
-> TestResult {
    let mut pair = Pair::new(false, true)?;
    pair.sample(1., 0., 0.25, true)?;
    pair.sample(0.5, 0.5, 0.25, false)?;
    pair.sample(0.5, 0., 0.25, true)?;
    pair.aot.set_node("Body".into());
    pair.live.set("node", "Body".to_owned().into())?;
    pair.sample(1., 0., 0.25, false)?;
    assert_eq!(pair.aot.get_movement(), Vector3D::new(0., 0., 0.));
    Ok(())
}

#[test]
fn turning_mix_keeps_the_visual_pitch_and_delivers_local_yaw_once() -> TestResult {
    let mut pair = Pair::new(true, false)?;
    pair.sample(0.25, 0.5, 1., true)?;
    let delta = pair.aot.get_shift();
    near(delta.x, 1.8);
    near(delta.z, -0.3);
    let facing = pair.aot.get_turn().rotate(Vector3D::new(1., 0., 0.));
    near(facing.x, std::f64::consts::FRAC_1_SQRT_2);
    near(facing.z, -std::f64::consts::FRAC_1_SQRT_2);
    assert_eq!(pair.aot.get_pose_count(), 1);
    pair.sample(0., 1., 0.5, true)?;
    near(pair.aot.get_up_y(), 0.18_f64.cos());
    near(pair.aot.get_residual().y, 0.10);
    Ok(())
}

#[test]
fn extracted_xz_displacement_drives_a_tile_box_and_drops_rejected_motion() -> TestResult {
    let mut pair = Pair::new(false, false)?;
    for (seconds, x) in [(0.25, 35.0), (1.0, 35.0), (-0.25, 25.0)] {
        assert!(pair.aot.invoke_tile_step(seconds));
        assert_eq!(
            pair.live.invoke("tile-step", &[seconds.into()])?,
            Some(true.into())
        );
        pair.check(true)?;
        let position = pair.aot.get_tile_position();
        assert_eq!(pair.live.get("tile-position")?, Value::Point2D(position));
        near(position.x.0, x);
        near(position.y.0, 30.0);
    }
    Ok(())
}
