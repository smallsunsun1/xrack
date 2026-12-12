use blend_plane_probe_ui::BlendPlaneProbe;
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Pair {
    aot: BlendPlaneProbe,
    live: Instance,
}

impl Pair {
    fn new() -> TestResult<Self> {
        let path = "examples/relay-outpost/blend-plane-probe.xr";
        let module = xrack_compiler::prepare_preview(
            include_str!("blend-plane-probe.xr"),
            path,
            Default::default(),
        )?;
        let live = Program::from_module(&module.module)?.create("BlendPlaneProbe")?;
        let mut pair = Self {
            aot: BlendPlaneProbe::new(),
            live,
        };
        pair.advance(0.0, 0.0, 0.0, false)?;
        pair.configure(0)?;
        Ok(pair)
    }

    fn check(&self, method: &str, args: &[HostValue], success: bool) -> TestResult {
        assert_eq!(
            self.live.invoke(method, args)?,
            Some(success.into()),
            "{method}"
        );
        for (name, value) in [
            ("valid", self.aot.get_valid().into()),
            ("face", self.aot.get_face().into()),
            ("dominant", self.aot.get_dominant().into()),
            ("delivered", self.aot.get_delivered().into()),
            ("truncated", self.aot.get_truncated().into()),
        ] {
            assert_eq!(self.live.get(name)?, value, "{name}");
        }
        for (name, expected) in [
            ("projected-x", self.aot.get_projected_x()),
            ("projected-y", self.aot.get_projected_y()),
            ("a", self.aot.get_a()),
            ("b", self.aot.get_b()),
            ("c", self.aot.get_c()),
            ("phase", self.aot.get_phase()),
            ("cycle", self.aot.get_cycle()),
            ("travel", self.aot.get_travel()),
        ] {
            let HostValue::Float(actual) = self.live.get(name)? else {
                panic!("{name}")
            };
            assert!(
                (expected - actual).abs() < 1e-10,
                "{name}: {actual} vs {expected}"
            );
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn configure(&mut self, fault: i64) -> TestResult {
        assert_eq!(self.aot.invoke_setup(fault), fault == 0);
        self.check("setup", &[fault.into()], fault == 0)
    }

    fn advance(&mut self, x: f64, y: f64, seconds: f64, success: bool) -> TestResult {
        assert_eq!(self.aot.invoke_advance(x, y, seconds), success);
        self.check("advance", &[x.into(), y.into(), seconds.into()], success)
    }
}

#[test]
fn normalized_weights_and_projection_match_on_the_seam_and_outside() -> TestResult {
    let mut pair = Pair::new()?;
    for ((x, y), face, weights, dominant) in [
        ((0.0, 0.0), 0, [1.0, 0.0, 0.0], "Idle"),
        ((0.25, 0.5), 0, [0.25, 0.25, 0.5], "North"),
        ((-0.0, 0.25), 0, [0.75, 0.0, 0.25], "Idle"),
        ((0.0, 0.5), 0, [0.5, 0.0, 0.5], "Idle"),
        ((-0.25, 0.5), 1, [0.25, 0.5, 0.25], "North"),
        ((0.8, 0.8), 0, [0.0, 0.5, 0.5], "East"),
        ((-0.8, 0.8), 1, [0.0, 0.5, 0.5], "North"),
        ((-2.0, -0.5), 1, [0.0, 0.0, 1.0], "West"),
        ((0.5, -2.0), 0, [0.5, 0.5, 0.0], "Idle"),
    ] {
        pair.advance(x, y, 0.0, true)?;
        assert_eq!(pair.aot.get_face(), face);
        assert_eq!(pair.aot.get_dominant(), dominant);
        let [a, b, c] = [pair.aot.get_a(), pair.aot.get_b(), pair.aot.get_c()];
        assert_eq!([a, b, c], weights);
        for (name, weight) in [("a", a), ("b", b), ("c", c)] {
            assert!(weight.is_sign_positive());
            let HostValue::Float(live) = pair.live.get(name)? else {
                panic!("{name}")
            };
            assert!(live.is_sign_positive());
        }
        assert_eq!(pair.aot.get_projected_x(), if face == 0 { b } else { -c });
        assert_eq!(pair.aot.get_projected_y(), if face == 0 { c } else { b });
    }
    Ok(())
}

#[test]
fn invalid_geometry_and_nonfinite_input_leave_the_last_valid_sample_intact() -> TestResult {
    let mut pair = Pair::new()?;
    pair.advance(0.25, 0.5, 0.25, true)?;
    assert_eq!(pair.aot.get_cycle(), 1.0);
    for fault in 1..=5 {
        pair.configure(fault)?;
    }
    for (x, y, t) in [
        (f64::NAN, 0.0, 0.0),
        (0.0, f64::INFINITY, 0.0),
        (0.0, 0.0, f64::NEG_INFINITY),
        (0.0, 1.0, f64::MAX),
    ] {
        pair.advance(x, y, t, false)?;
        assert_eq!(pair.aot.get_phase(), 0.25);
        assert_eq!(pair.aot.get_travel(), 0.25);
        assert_eq!(pair.aot.get_projected_x(), 0.25);
    }
    pair.advance(-1.0, 0.0, 0.5, true)?;
    assert_eq!(pair.aot.get_dominant(), "West");
    assert_eq!(pair.aot.get_phase(), 0.75);
    Ok(())
}

#[test]
fn movement_uses_one_phase_for_reverse_wraps_seek_and_bounded_markers() -> TestResult {
    let mut pair = Pair::new()?;
    pair.advance(0.25, 0.5, 0.25, true)?;
    pair.advance(-0.25, 0.5, 0.0, true)?;
    assert_eq!(pair.aot.get_phase(), 0.25);
    assert_eq!(pair.aot.get_delivered(), "+L");
    pair.advance(0.0, 1.0, 0.5, true)?;
    assert_eq!(pair.aot.get_delivered(), "+L+R+L");
    pair.advance(1.0, 0.0, -0.5, true)?;
    assert_eq!(pair.aot.get_delivered(), "+L+R+L-R");
    pair.aot.set_seek(true);
    pair.live.set("seek", true.into())?;
    pair.advance(1.0, 0.0, 2.0, true)?;
    assert_eq!(pair.aot.get_phase(), 0.125);
    assert_eq!(pair.aot.get_delivered(), "+L+R+L-R+L");
    pair.aot.set_seek(false);
    pair.live.set("seek", false.into())?;
    pair.advance(1.0, 0.0, 200.0, true)?;
    assert!(pair.aot.get_truncated());
    assert_eq!(pair.aot.get_delivered().len(), 10 + 128 * 2);
    Ok(())
}
