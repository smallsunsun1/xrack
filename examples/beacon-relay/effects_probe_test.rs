//! Same authored animation, light controls and FX on both execution engines.
use effects_probe_ui::EffectsProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, ItemKind, Node, Value};
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn pair() -> TestResult<(EffectsProbe, Instance)> {
    const FILE: &str = "examples/beacon-relay/effects-probe.xr";
    let source = xrack_compiler::prepare_preview(
        include_str!("effects-probe.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&source.module, FILE, None)?;
    Ok((EffectsProbe::new(), program.create("EffectsProbe")?))
}

fn check(a: &EffectsProbe, b: &Instance) -> TestResult {
    for (key, value) in [
        ("clip", Value::String(a.get_clip().into())),
        ("accepted", a.get_accepted().into()),
        ("time", Value::Float(a.get_time())),
        ("frame", a.get_frame().into()),
        ("events", a.get_events().into()),
        ("endpoint", a.get_endpoint().into()),
        ("valid", a.get_valid().into()),
        ("follower", a.get_follower().into()),
        ("contacts", a.get_contacts().into()),
        ("appearance-valid", a.get_appearance_valid().into()),
        ("live", a.get_live().into()),
        ("drained", a.get_drained().into()),
        ("light-count", a.get_light_count().into()),
        ("layer-valid", a.get_layer_valid().into()),
        ("overflow", a.get_overflow().into()),
    ] {
        assert_eq!(b.get(key)?, value, "{key}");
    }
    assert_eq!(b.take_error(), None);
    Ok(())
}

#[test]
fn gait_switch_respects_contacts_without_replaying_them() -> TestResult {
    let (mut a, b) = pair()?;
    assert_eq!(a.get_contacts(), 2);
    for (phase, want) in [
        (0., 0.875),
        (0.25, 0.),
        (0.5, 0.375),
        (0.75, 0.75),
        (-0.5, 0.375),
    ] {
        a.set_phase(phase);
        b.set("phase", Value::Float(phase))?;
        assert!((a.get_follower() - want).abs() < 1e-6);
        check(&a, &b)?;
    }
    a.invoke_seek(0.5);
    b.invoke("seek", &[Value::Float(0.5)])?;
    for name in ["run", "stop", "missing"] {
        a.invoke_play(name.into());
        b.invoke("play", &[Value::String(name.into())])?;
        assert_eq!(a.get_accepted(), name == "run");
        assert_eq!(a.get_frame(), 0);
        assert_eq!(a.get_time(), 0.1875);
        assert_eq!(a.get_events(), 0);
        check(&a, &b)?;
    }
    a.invoke_step(0.1875);
    b.invoke("step", &[Value::Float(0.1875)])?;
    assert_eq!(a.get_events(), 1);
    a.set_speed(-1.);
    b.set("speed", Value::Float(-1.))?;
    a.invoke_play("walk".into());
    b.invoke("play", &[Value::String("walk".into())])?;
    assert_eq!(a.get_time(), 0.75);
    a.invoke_step(0.5);
    b.invoke("step", &[Value::Float(0.5)])?;
    assert_eq!(a.get_events(), 2);
    check(&a, &b)
}

#[test]
fn a_masked_action_is_applied_after_the_local_pose_crossfade() -> TestResult {
    let (mut a, b) = pair()?;
    for (blend, action, x, y) in [
        (0., 0., 20., 0.),
        (0.5, 0., 10. * 2f64.sqrt(), 10. * 2f64.sqrt()),
        (1., 1., -10., 10.),
    ] {
        a.set_blend(blend);
        b.set("blend", Value::Float(blend))?;
        a.set_action(action);
        b.set("action", Value::Float(action))?;
        check(&a, &b)?;
        assert!(a.get_valid());
        let p = a.get_endpoint();
        assert!(
            (p.x.0 - x).abs() < 0.00001 && (p.y.0 - y).abs() < 0.00001,
            "{p:?}"
        );
    }
    a.set_blend(1.1);
    b.set("blend", Value::Float(1.1))?;
    assert!(!a.get_valid());
    check(&a, &b)
}

#[test]
fn lights_preserve_indices_and_report_ill_formed_cones_and_overflow() -> TestResult {
    let (mut a, b) = pair()?;
    for (mode, count, valid) in [
        (0, 1, true),
        (5, 0, true),
        (6, 2, true),
        (8, 9, true),
        (9, 1, false),
        (12, 1, true),
        (13, 0, true),
        (14, 0, true),
        (15, 0, false),
        (16, 1, true),
        (17, 8, true),
        (18, 1, false),
        (19, 1, true),
        (20, 1, true),
        (21, 2, true),
        (24, 1, false),
        (25, 1, true),
        (28, 9, true),
        (29, 9, true),
        (30, 12, true),
        (0, 1, true),
    ] {
        a.set_mode(mode);
        b.set("mode", Value::Int(mode))?;
        check(&a, &b)?;
        assert_eq!(a.get_light_count(), count);
        assert_eq!(a.get_layer_valid(), valid);
        assert!(!a.get_overflow());
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
struct Stamp {
    frame: i64,
    width: f32,
    height: f32,
    opacity: f32,
    rotation: f32,
}

fn stamps(ui: &impl Component) -> Vec<Stamp> {
    fn scan(parent: &Node, out: &mut Vec<Stamp>) {
        for node in &parent.children {
            if node.kind == ItemKind::Sprite2D && node.element_id() != Some("hero") {
                out.push(Stamp {
                    frame: node.int("frame-index").unwrap_or_default(),
                    width: parent.length("width").unwrap_or_default(),
                    height: parent.length("height").unwrap_or_default(),
                    opacity: parent.opacity(),
                    rotation: parent.float("transform-rotation").unwrap_or_default(),
                });
            }
            scan(node, out);
        }
    }
    let mut buffer = Vec::new();
    scan(&ui.render_shared(), &mut buffer);
    buffer
}

#[test]
fn sheet_phase_is_stable_across_step_partition_expiry_and_capacity_changes() -> TestResult {
    let (mut a, b) = pair()?;
    let step = |a: &mut EffectsProbe, t: f64| -> TestResult<Vec<Stamp>> {
        a.invoke_step(t);
        b.invoke("step", &[Value::Float(t)])?;
        check(a, &b)?;
        let frame = stamps(a);
        assert_eq!(frame, stamps(&b));
        Ok(frame)
    };
    a.invoke_spray();
    b.invoke("spray", &[])?;
    let middle = step(&mut a, 0.5)?;
    assert_eq!(
        middle,
        [Stamp {
            frame: 2,
            width: 24.,
            height: 16.,
            opacity: 0.75,
            rotation: 45.
        }]
    );
    assert!(step(&mut a, 0.5)?.is_empty());
    assert_eq!(a.get_drained(), 1);
    a.invoke_reset();
    b.invoke("reset", &[])?;
    a.invoke_spray();
    b.invoke("spray", &[])?;
    for _ in 0..3 {
        step(&mut a, 0.125)?;
    }
    assert_eq!(step(&mut a, 0.125)?, middle);
    a.set_invalid_curve(true);
    b.set("invalid-curve", true.into())?;
    assert!(!a.get_appearance_valid());
    assert!(step(&mut a, 0.1)?.is_empty());
    assert_eq!(a.get_live(), 1);
    a.set_invalid_curve(false);
    b.set("invalid-curve", false.into())?;
    a.invoke_reset();
    b.invoke("reset", &[])?;
    a.set_variable(true);
    b.set("variable", true.into())?;
    a.invoke_spray();
    b.invoke("spray", &[])?;
    let initial = step(&mut a, 0.0625)?;
    assert_eq!(initial.len(), 3);
    a.set_capacity(2);
    b.set("capacity", 2i64.into())?;
    let retained = step(&mut a, 0.0625)?;
    assert_eq!(retained.len(), 2);
    for (x, y) in initial[1..].iter().zip(&retained) {
        assert_eq!(x.frame, y.frame);
    }
    Ok(())
}

#[test]
fn design_space_fits_odd_sizes_high_dpi_and_small_windows() -> TestResult {
    use xrack_runtime::{Length, Point2D};
    const FILE: &str = "examples/beacon-relay/effects-probe.xr";
    let source = xrack_compiler::prepare_preview(
        include_str!("effects-probe.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&source.module, FILE, None)?;
    let live = program.create("ViewportProbe")?;
    let mut ui = effects_probe_ui::ViewportProbe::new();
    let point = |x, y| Point2D::new(Length(x), Length(y));
    for (w, h, density, integral, zoom, offset, snapped) in [
        (800., 500., 1., false, 2.5, point(0., 25.), false),
        (803., 501., 1., true, 2., point(82., 71.), true),
        (800., 501., 2., true, 2.5, point(0., 25.5), true),
        (160., 160., 1., true, 0.5, point(0., 35.), false),
        (320., 180., 1., false, 1., point(0., 0.), false),
    ] {
        ui.set_screen_w(Length(w));
        ui.set_screen_h(Length(h));
        ui.set_density(density);
        ui.set_integral(integral);
        for (key, val) in [
            ("screen-w", Value::Length(Length(w))),
            ("screen-h", Value::Length(Length(h))),
            ("density", density.into()),
            ("integral", integral.into()),
        ] {
            live.set(key, val)?;
        }
        assert!(ui.get_valid());
        assert_eq!(ui.get_zoom(), zoom);
        assert_eq!(ui.get_origin(), offset);
        assert_eq!(ui.get_snapped(), snapped);
        for (x, y, inside) in [
            (0., 0., true),
            (160., 90., true),
            (-1., 80., false),
            (320., 0., false),
            (2., 180., false),
        ] {
            let at = point(offset.x.0 + x * zoom, offset.y.0 + y * zoom);
            ui.set_point(at);
            live.set("point", Value::Point2D(at))?;
            assert_eq!(ui.get_inside(), inside);
            assert_eq!(ui.get_local(), point(x, y));
            assert_eq!(ui.get_screen(), at);
            for (key, val) in [
                ("valid", true.into()),
                ("snapped", snapped.into()),
                ("origin", Value::Point2D(offset)),
                ("zoom", Value::Float(zoom)),
                ("local", Value::Point2D(point(x, y))),
                ("screen", Value::Point2D(at)),
                ("inside", inside.into()),
            ] {
                assert_eq!(live.get(key)?, val, "{w}x{h} {key}");
            }
        }
    }
    for density in [0., -1., f64::INFINITY, f64::NAN] {
        ui.set_density(density);
        live.set("density", Value::Float(density))?;
        assert!(!ui.get_valid() && !ui.get_inside() && !ui.get_snapped());
        assert_eq!(ui.get_zoom(), 1.);
        assert_eq!(live.get("valid")?, false.into());
        assert_eq!(live.get("zoom")?, Value::Float(1.));
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

// The exact same rig, changing inputs, and particle queries run as a native
// component and as an independently instantiated interpreted component.
struct Motion {
    native: effects_probe_ui::MotionProbe,
    live: Instance,
}

fn pt(x: f64, y: f64) -> xrack_runtime::Point2D {
    xrack_runtime::Point2D::new(xrack_runtime::Length(x), xrack_runtime::Length(y))
}

impl Motion {
    fn new() -> TestResult<Self> {
        const FILE: &str = "examples/beacon-relay/effects-probe.xr";
        let source = xrack_compiler::prepare_preview(
            include_str!("effects-probe.xr"),
            FILE,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&source.module, FILE, None)?;
        Ok(Self {
            native: effects_probe_ui::MotionProbe::new(),
            live: program.create("MotionProbe")?,
        })
    }

    fn check(&self) -> TestResult {
        let ui = &self.native;
        for (name, expected) in [
            ("settling", ui.get_settling().into()),
            ("ready", ui.get_ready().into()),
            ("tip", Value::Point2D(ui.get_tip())),
            ("pivot", Value::Point2D(ui.get_pivot())),
            ("count", ui.get_count().into()),
            ("drained", ui.get_drained().into()),
            ("first", Value::Point2D(ui.get_first())),
            ("last", Value::Point2D(ui.get_last())),
        ] {
            assert_eq!(self.live.get(name)?, expected, "{name}");
        }
        assert!(ui.get_ready());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn pose(&mut self, offset: f64, angle: f64, dt: f64, fade: f64) -> TestResult<f64> {
        let x = xrack_runtime::Length(offset);
        self.native.set_translation(x);
        self.native.set_angle(angle);
        self.live.set("translation", Value::Length(x))?;
        self.live.set("angle", angle.into())?;
        assert!(self.native.invoke_sample(dt, fade));
        assert_eq!(
            self.live.invoke("sample", &[dt.into(), fade.into()])?,
            Some(true.into())
        );
        self.check()?;
        Ok(self.native.get_pivot().x.0 - 40.)
    }

    fn anchor(&mut self, x: f64, y: f64) -> TestResult {
        let start = pt(x, y);
        self.native.invoke_anchor(start);
        self.live.invoke("anchor", &[Value::Point2D(start)])?;
        self.check()
    }

    fn sweep(&mut self, x: f64, y: f64, dt: f64) -> TestResult<Vec<[f64; 2]>> {
        let end = pt(x, y);
        self.native.invoke_walk(end, dt);
        self.live
            .invoke("walk", &[Value::Point2D(end), dt.into()])?;
        self.check()?;
        let mut result = Vec::new();
        for i in 0..self.native.get_count() {
            let pos = self.native.invoke_point(i);
            assert_eq!(
                self.live.invoke("point", &[i.into()])?,
                Some(Value::Point2D(pos))
            );
            result.push([pos.x.0, pos.y.0]);
        }
        Ok(result)
    }
}

#[test]
fn motion_cuts_match_outgoing_velocity_and_interrupted_pose() -> TestResult {
    let mut m = Motion::new()?;
    assert_eq!(m.pose(0., 0., 0.1, 0.)?, 0.);
    assert_eq!(m.pose(1., 0., 0.1, 0.)?, 1.);
    assert_eq!(m.pose(31., 0., 0.1, 0.4)?, 1.);
    assert!(m.native.get_settling());
    // Incoming motion is twice as fast. The first derivative at the cut
    // must match the old motion, rather than starting from rest.
    let x = m.pose(31.002, 0., 0.0001, 0.)?;
    assert!(((x - 1.) / 0.0001 - 10.).abs() < 0.001);
    let y = m.pose(33., 0., 0.0999, 0.)?;
    assert!((y - (33. - 30. * 0.896484375 - 10. * 0.073828125)).abs() < 1e-7);
    assert_eq!(m.pose(-10., 0., 0.1, 0.25)?, y);
    assert!(!m.native.invoke_sample(-1., 0.));
    assert_eq!(
        m.live.invoke("sample", &[(-1.).into(), 0.0.into()])?,
        Some(false.into())
    );
    m.check()?;
    assert_eq!(m.pose(-12., 0., 0.25, 0.)?, -12.);
    assert!(!m.native.get_settling());
    assert_eq!(m.pose(0., 0., 0.1, 0.3)?, -12.);
    m.native.invoke_restart();
    m.live.invoke("restart", &[])?;
    assert_eq!(m.native.get_pivot(), pt(40., 48.));
    assert!(!m.native.get_settling());
    m.check()
}

#[test]
fn shortest_arc_is_corrected_before_the_action_mask() -> TestResult {
    let mut m = Motion::new()?;
    m.pose(0., 170., 0.1, 0.)?;
    m.pose(0., -170., 0.1, 0.4)?;
    m.pose(0., -170., 0.2, 0.)?;
    let tip = m.native.get_tip();
    assert!(
        (tip.x.0 - 16.).abs() < 1e-8 && (tip.y.0 - 48.).abs() < 1e-8,
        "{tip:?}"
    );
    m.native.set_weight(1.);
    m.live.set("weight", Value::Float(1.))?;
    let bent = m.native.get_tip();
    assert!((bent.x.0 - 40.).abs() < 1e-8 && (bent.y.0 - 24.).abs() < 1e-8);
    m.check()?;
    m.pose(0., -170., 0.2, 0.)?;
    assert!(!m.native.get_settling());
    Ok(())
}

#[test]
fn swept_births_survive_corners_partitioning_and_teleports() -> TestResult {
    let mut m = Motion::new()?;
    m.anchor(0., 64.)?;
    assert_eq!(
        m.sweep(70., 64., 0.5)?,
        [[16., 64.], [32., 64.], [48., 64.], [64., 64.]]
    );
    let straight = m.sweep(70., 138., 0.5)?;
    assert_eq!(
        straight[4..],
        [
            [70., 74.],
            [70., 90.],
            [70., 106.],
            [70., 122.],
            [70., 138.]
        ]
    );
    m.native.invoke_restart();
    m.live.invoke("restart", &[])?;
    m.anchor(0., 64.)?;
    m.sweep(35., 64., 0.25)?;
    m.sweep(70., 64., 0.25)?;
    m.sweep(70., 101., 0.25)?;
    assert_eq!(m.sweep(70., 138., 0.25)?, straight);
    assert_eq!(m.sweep(200., 10., 0.1)?, straight);
    assert_eq!(m.sweep(184., 10., 0.1)?.last(), Some(&[184., 10.]));
    m.anchor(192., 35.)?;
    assert_eq!(m.sweep(177., 35., 0.1)?.len(), 10);
    assert_eq!(m.sweep(176., 35., 0.1)?.last(), Some(&[176., 35.]));
    m.native.set_capacity(2);
    m.live.set("capacity", Value::Int(2))?;
    assert_eq!(m.sweep(112., 35., 0.5)?, [[128., 35.], [112., 35.]]);
    Ok(())
}

#[test]
fn time_distance_and_velocity_share_the_same_birth_clock() -> TestResult {
    let mut m = Motion::new()?;
    m.native.set_rate(4.);
    m.live.set("rate", Value::Float(4.))?;
    m.native.set_spacing(xrack_runtime::Length(20.));
    m.live
        .set("spacing", Value::Length(xrack_runtime::Length(20.)))?;
    m.native.set_carry(0.5);
    m.live.set("carry", Value::Float(0.5))?;
    m.anchor(0., 60.)?;
    let points = m.sweep(80., 60., 1.)?;
    assert_eq!(
        points,
        [
            [50., 60.],
            [50., 60.],
            [60., 60.],
            [60., 60.],
            [70., 60.],
            [70., 60.],
            [80., 60.],
            [80., 60.]
        ]
    );
    let landed = m.sweep(230., 60., 0.5)?;
    assert_eq!(landed.len(), 10);
    assert_eq!(landed[8..], [[230., 60.], [230., 60.]]);
    Ok(())
}

#[test]
fn a_stopped_trail_drains_once_and_resumes_without_a_bridge() -> TestResult {
    let mut m = Motion::new()?;
    m.anchor(0., 32.)?;
    assert_eq!(m.sweep(16., 32., 0.25)?, [[16., 32.]]);
    m.native.set_drawing(false);
    m.live.set("drawing", false.into())?;
    assert!(m.sweep(24., 32., 4.)?.is_empty());
    assert!(m.sweep(60., 32., 0.25)?.is_empty());
    assert_eq!(m.native.get_drained(), 1);
    m.native.set_drawing(true);
    m.live.set("drawing", true.into())?;
    assert!(m.sweep(100., 32., 0.25)?.is_empty());
    assert_eq!(m.sweep(116., 32., 0.25)?, [[116., 32.]]);
    assert_eq!(m.native.get_drained(), 1);
    Ok(())
}

#[test]
fn shared_effect_clock_and_artwork_coordinates_match_on_both_backends() -> TestResult {
    use effects_probe_ui::StageProbe;
    const FILE: &str = "examples/beacon-relay/effects-probe.xr";
    let source = xrack_compiler::prepare_preview(
        include_str!("effects-probe.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&source.module, FILE, None)?;
    let mut a = StageProbe::new();
    let b = program.create("StageProbe")?;
    let check = |a: &StageProbe| -> TestResult {
        for (key, value) in [
            ("current", Value::Int(a.get_current())),
            ("backlog", a.get_backlog().into()),
            ("published", a.get_published().into()),
            ("delta", a.get_delta().into()),
            ("changes", a.get_changes().into()),
            ("available", a.get_available().into()),
            ("mapped", a.get_mapped().into()),
            ("restored", a.get_restored().into()),
            ("names", a.get_names().into()),
        ] {
            assert_eq!(b.get(key)?, value, "{key}");
        }
        assert_eq!(b.take_error(), None);
        Ok(())
    };
    assert_eq!(a.get_names(), 1);
    assert!(a.get_available());
    assert_eq!(a.get_mapped().x.0, 160.);
    assert_eq!(a.get_mapped().y.0, 88.);
    assert!((a.get_restored().x.0 - 14.).abs() < 1e-6);
    assert!((a.get_restored().y.0 - 20.).abs() < 1e-6);
    check(&a)?;
    for (elapsed, now, pending) in [(0.2, 4, 8), (0., 8, 4), (0., 12, 0), (-1., 12, 0)] {
        a.invoke_advance(elapsed);
        b.invoke("advance", &[Value::Float(elapsed)])?;
        check(&a)?;
        assert_eq!(
            (a.get_current(), a.get_published(), a.get_backlog()),
            (now, now, pending)
        );
    }
    a.set_running(false);
    b.set("running", false.into())?;
    a.invoke_advance(1.);
    b.invoke("advance", &[1f64.into()])?;
    check(&a)?;
    assert_eq!(a.get_changes(), 3);
    a.invoke_offset(-1);
    b.invoke("offset", &[Value::Int(-1)])?;
    check(&a)?;
    assert_eq!(a.get_current(), 11);
    assert_eq!(a.get_delta(), -1);
    a.invoke_jump(-1);
    b.invoke("jump", &[Value::Int(-1)])?;
    check(&a)?;
    assert_eq!(a.get_changes(), 4);
    a.set_zoom(0.);
    b.set("zoom", 0f64.into())?;
    assert!(!a.get_available());
    check(&a)?;
    a.set_source("".into());
    b.set("source", Value::String(String::new()))?;
    assert_eq!(a.get_names(), 0);
    check(&a)
}

#[test]
fn emitter_accepts_large_bursts_trims_and_exposes_the_current_capacity() -> TestResult {
    let (mut native, live) = pair()?;
    for (request, actual, amount, count) in [
        (777, 777, 1024, 777),
        (96, 96, 40, 96),
        (65000, 16384, 640, 736),
        (-3, 0, 0, 0),
    ] {
        native.set_capacity(request);
        live.set("capacity", Value::Int(request))?;
        assert_eq!(native.get_admitted(), actual);
        assert_eq!(native.get_capped(), actual != request);
        assert_eq!(live.get("capped")?, Value::Bool(request != actual));
        assert_eq!(live.get("admitted")?, Value::Int(actual));
        native.invoke_many(amount);
        live.invoke("many", &[Value::Int(amount)])?;
        native.invoke_step(0.001);
        live.invoke("step", &[Value::Float(0.001)])?;
        assert_eq!(native.get_live(), count);
        check(&native, &live)?;
    }
    native.invoke_step(10.);
    live.invoke("step", &[Value::Float(10.)])?;
    assert_eq!(native.get_live(), 0);
    check(&native, &live)
}
