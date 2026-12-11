use cross_dock_ui::CrossDock;
use crowd_motion_probe_ui::CrowdMotionProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value, Vector3D};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(source: &str, file: &str, name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        source,
        &format!("examples/relay-outpost/{file}"),
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

fn compare(live: &Instance, values: &[(&str, Value)]) -> TestResult {
    for (name, expected) in values {
        assert_eq!(live.get(name)?, *expected, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn swept_distance(a: Point3D, b: Point3D, end_a: Point3D, end_b: Point3D) -> f64 {
    let start_x = a.x - b.x;
    let start_z = a.z - b.z;
    let dx = end_a.x - end_b.x - start_x;
    let dz = end_a.z - end_b.z - start_z;
    let squared = dx * dx + dz * dz;
    let time = if squared > 0.0 {
        (-(start_x * dx + start_z * dz) / squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (start_x + dx * time).hypot(start_z + dz * time)
}

fn apply(point: Point3D, velocity: Vector3D) -> Point3D {
    Point3D::new(point.x + velocity.x, point.y, point.z + velocity.z)
}

#[test]
fn sweep_safety_covers_midstep_crossings_static_walls_and_separate_floors() -> TestResult {
    let mut native = CrowdMotionProbe::new();
    let live = interpret(
        include_str!("crowd-motion-probe.xr"),
        "crowd-motion-probe.xr",
        "CrowdMotionProbe",
    )?;
    let a = Point3D::new(-1.25, 0.52, 0.0);
    let b = Point3D::new(1.25, 0.52, 0.0);
    for scene in 0_i64..=3 {
        native.invoke_solve(scene);
        live.invoke("solve", &[scene.into()])?;
        let west = native.get_west();
        let east = native.get_east();
        compare(
            &live,
            &[
                ("count", native.get_count().into()),
                ("west", Value::Vector3D(west)),
                ("east", Value::Vector3D(east)),
                ("diverted", native.get_diverted().into()),
            ],
        )?;
        if scene == 3 {
            assert_eq!(native.get_count(), 0);
        } else {
            assert_eq!(native.get_count(), 2);
        }
        if scene < 2 {
            let nearest = swept_distance(a, b, apply(a, west), apply(b, east));
            assert!(
                nearest >= 0.5 - 1e-8,
                "{scene}: {west:?}, {east:?}, {nearest}"
            );
            assert!(native.get_diverted());
        }
        if scene == 1 {
            assert!(apply(a, west).x <= -0.30 + 1e-8);
            assert!(apply(b, east).x >= 0.30 - 1e-8);
        } else if scene == 2 {
            assert_eq!(west, Vector3D::new(2.5, 0.0, 0.0));
            assert_eq!(east, Vector3D::new(-2.5, 0.0, 0.0));
            assert!(!native.get_diverted());
        }
    }
    Ok(())
}

#[test]
fn the_rovers_finish_crossing_and_head_on_routes_without_overlapping() -> TestResult {
    let mut native = CrossDock::new();
    let live = interpret(include_str!("cross-dock.xr"), "cross-dock.xr", "CrossDock")?;
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    for (head_on, narrow) in [(false, false), (true, false), (true, true)] {
        if narrow {
            native.invoke_switch_deck();
            live.invoke("switch-deck", &[])?;
        } else if head_on {
            native.invoke_switch_routes();
            live.invoke("switch-routes", &[])?;
        }
        assert_eq!(native.get_head_on(), head_on);
        assert_eq!(native.get_narrow_deck(), narrow);
        native.invoke_dispatch();
        live.invoke("dispatch", &[])?;
        for _ in 0..480 {
            let a = native.get_red();
            let b = native.get_blue();
            native.invoke_advance(1.0 / 60.0);
            live.invoke("advance", &[(1.0 / 60.0).into()])?;
            compare(
                &live,
                &[
                    ("red", Value::Point3D(native.get_red())),
                    ("blue", Value::Point3D(native.get_blue())),
                    ("deviations", native.get_deviations().into()),
                    ("closest", native.get_closest().into()),
                    ("docked", native.get_docked().into()),
                    ("route-requests", native.get_route_requests().into()),
                    ("edge-rejections", native.get_edge_rejections().into()),
                ],
            )?;
            assert!(swept_distance(a, b, native.get_red(), native.get_blue()) >= 0.56 - 1e-8);
            if narrow {
                for center in [native.get_red(), native.get_blue()] {
                    assert!(center.z.abs() <= 0.442 && center.y > 1.73, "{center:?}");
                }
            }
            if native.get_docked() {
                break;
            }
        }
        assert!(
            native.get_docked(),
            "{head_on}: {:?} and {:?}",
            native.get_red(),
            native.get_blue()
        );
        assert!(native.get_deviations() > 0);
        assert_eq!(native.get_route_requests(), 2);
        if narrow {
            assert!(native.get_edge_rejections() > 0);
        }
    }
    Ok(())
}
