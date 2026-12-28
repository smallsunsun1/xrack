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
        (8, 8, false),
        (9, 1, false),
        (0, 1, true),
    ] {
        a.set_mode(mode);
        b.set("mode", Value::Int(mode))?;
        check(&a, &b)?;
        assert_eq!(a.get_light_count(), count);
        assert_eq!(a.get_layer_valid(), valid);
        assert_eq!(a.get_overflow(), mode == 8);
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
