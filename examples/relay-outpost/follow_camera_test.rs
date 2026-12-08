use follow_camera_probe_ui::FollowCameraProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Rig {
    native: FollowCameraProbe,
    live: Instance,
}

impl Rig {
    fn open() -> TestResult<Self> {
        let compiled = xrack_compiler::prepare_preview(
            include_str!("follow-camera-probe.xr"),
            "examples/relay-outpost/follow-camera-probe.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&compiled.module)?.create("FollowCameraProbe")?;
        Ok(Self {
            native: FollowCameraProbe::new(),
            live,
        })
    }

    fn check(&self) -> TestResult {
        let aot = &self.native;
        for (property, value) in [
            ("pivot", aot.get_pivot().into()),
            ("eye", aot.get_eye().into()),
            ("orientation", Value::Quaternion3D(aot.get_orientation())),
            ("forward", aot.get_forward().into()),
            ("arm-length", aot.get_arm_length().into()),
            ("view-yaw", aot.get_view_yaw().into()),
            ("view-pitch", aot.get_view_pitch().into()),
            ("view-shoulder", aot.get_view_shoulder().into()),
            ("blocked", aot.get_blocked().into()),
            ("pivot-blocked", aot.get_pivot_blocked().into()),
            ("recovering", aot.get_recovering().into()),
        ] {
            assert_eq!(self.live.get(property)?, value, "{property}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn snap(&mut self) -> TestResult {
        self.native.invoke_snap();
        self.live.invoke("snap", &[])?;
        self.check()
    }

    fn wall(&mut self, partition: bool) -> TestResult {
        self.native.invoke_add_wall(partition);
        self.live.invoke("add-wall", &[partition.into()])?;
        self.check()
    }

    fn clear_wall(&mut self) -> TestResult {
        self.native.invoke_clear_wall();
        self.live.invoke("clear-wall", &[])?;
        self.check()
    }

    fn advance(&mut self, seconds: f64) -> TestResult {
        self.native.invoke_advance(seconds);
        self.live.invoke("advance", &[seconds.into()])?;
        self.check()
    }

    fn target(&mut self, point: Point3D) -> TestResult {
        self.native.set_target(point);
        self.live.set("target", point.into())?;
        self.check()
    }

    fn orbit(&mut self, yaw: f64, pitch: f64, shoulder: f64) -> TestResult {
        self.native.set_yaw(yaw);
        self.native.set_pitch(pitch);
        self.native.set_shoulder(shoulder);
        self.live.set("yaw", yaw.into())?;
        self.live.set("pitch", pitch.into())?;
        self.live.set("shoulder", shoulder.into())?;
        self.check()
    }
}

#[test]
fn the_eye_retracts_immediately_and_recovers_at_the_configured_half_life() -> TestResult {
    let mut rig = Rig::open()?;
    rig.snap()?;
    assert!((rig.native.get_arm_length() - 5.0).abs() < 1e-6);
    rig.wall(false)?;
    let tucked = rig.native.get_arm_length();
    assert!(rig.native.get_blocked() && (2.13..2.15).contains(&tucked));
    assert!((rig.native.get_eye().z - tucked).abs() < 1e-6);
    rig.advance(1.0 / 60.0)?;
    rig.clear_wall()?;
    assert!(!rig.native.get_blocked());
    assert!(rig.native.get_recovering());
    assert!((rig.native.get_arm_length() - tucked).abs() < 1e-6);
    rig.advance(0.2)?;
    let returned = rig.native.get_arm_length();
    assert!((returned - (tucked + 5.0) / 2.0).abs() < 1e-6);
    rig.wall(false)?;
    assert!((rig.native.get_arm_length() - tucked).abs() < 1e-6);
    Ok(())
}

#[test]
fn the_follow_anchor_and_orbit_stay_on_the_clear_side_of_the_wall() -> TestResult {
    let mut rig = Rig::open()?;
    rig.wall(true)?;
    rig.target(Point3D::new(-1.0, 1.0, 0.0))?;
    rig.snap()?;
    assert_eq!(rig.native.get_pivot().x, -1.0);
    rig.target(Point3D::new(1.0, 1.0, 0.0))?;
    assert!(rig.native.get_pivot_blocked());
    let clipped = rig.native.get_pivot().x;
    assert!((0.35..0.37).contains(&clipped), "{clipped}");
    assert!(rig.native.get_eye().x >= clipped - 1e-6);
    rig.advance(0.2)?;
    assert!(!rig.native.get_pivot_blocked());
    assert!((rig.native.get_pivot().x - (clipped + 1.0) / 2.0).abs() < 1e-6);

    rig.clear_wall()?;
    rig.orbit(350.0, 0.0, 0.6)?;
    rig.snap()?;
    rig.orbit(10.0, 10.0, -0.6)?;
    rig.advance(0.2)?;
    assert!(rig.native.get_view_yaw().abs() < 1e-6);
    assert!((rig.native.get_view_pitch() - 5.0).abs() < 1e-6);
    assert!(rig.native.get_view_shoulder().abs() < 1e-6);
    rig.advance(0.2)?;
    assert!((rig.native.get_view_yaw() - 5.0).abs() < 1e-6);
    assert!((rig.native.get_view_shoulder() + 0.3).abs() < 1e-6);
    Ok(())
}

#[test]
fn a_corner_between_the_character_and_the_lagged_eye_retracts_the_arm() -> TestResult {
    let mut rig = Rig::open()?;
    rig.native.invoke_add_corner();
    rig.live.invoke("add-corner", &[])?;
    rig.target(Point3D::new(-1.0, 1.0, 0.0))?;
    rig.snap()?;
    assert!(!rig.native.get_blocked());
    rig.target(Point3D::new(1.0, 1.0, 0.0))?;
    assert_eq!(rig.native.get_pivot().x, -1.0);
    assert!(!rig.native.get_pivot_blocked());
    assert!(rig.native.get_blocked());
    assert!(rig.native.get_eye().z < 2.4);
    Ok(())
}
