use aisle_crossing_ui::AisleCrossing;
use tile_crowd_probe_ui::TileCrowdProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Value, Vector2D};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(source: &str, file: &str, name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        source,
        &format!("examples/beacon-relay/{file}"),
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

fn minimum_spacing(a: Point2D, b: Point2D, end_a: Point2D, end_b: Point2D) -> f64 {
    let x = a.x.0 - b.x.0;
    let y = a.y.0 - b.y.0;
    let dx = end_a.x.0 - end_b.x.0 - x;
    let dy = end_a.y.0 - end_b.y.0 - y;
    let squared = dx * dx + dy * dy;
    let time = if squared > 0.0 {
        (-(x * dx + y * dy) / squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x + dx * time).hypot(y + dy * time)
}

#[test]
fn the_tile_check_catches_diagonal_crossings_and_allows_tangent_motion() -> TestResult {
    let mut native = TileCrowdProbe::new();
    let live = interpret(
        include_str!("tile-crowd-probe.xr"),
        "tile-crowd-probe.xr",
        "TileCrowdProbe",
    )?;
    let unimpeded = Vector2D::new(Length(80.0), Length(80.0));
    assert_eq!(
        native.get_axis_sweep(),
        Point2D::new(Length(100.0), Length(100.0))
    );
    for tangent in [false, true] {
        native.invoke_solve(tangent);
        live.invoke("solve", &[tangent.into()])?;
        let velocity = native.get_velocity();
        assert_eq!(native.get_count(), 1);
        compare(
            &live,
            &[
                ("count", 1_i64.into()),
                ("velocity", Value::Vector2D(velocity)),
                ("diverted", native.get_diverted().into()),
            ],
        )?;
        if tangent {
            assert_eq!(velocity, Vector2D::new(Length(80.0), Length(0.0)));
            assert!(!native.get_diverted());
        } else {
            assert_ne!(velocity, unimpeded);
            assert!(native.get_diverted());
            for i in 0..=100 {
                let fraction = f64::from(i) / 100.0;
                let x = 20.0 + fraction * velocity.x.0;
                let y = 20.0 + fraction * velocity.y.0;
                assert!(!((32.0..88.0).contains(&x) && (32.0..88.0).contains(&y)));
            }
        }
    }
    native.set_columns(0);
    live.set("columns", 0_i64.into())?;
    native.invoke_solve(false);
    live.invoke("solve", &[false.into()])?;
    assert_eq!(native.get_count(), 0);
    compare(&live, &[("count", 0_i64.into())])
}

#[test]
fn both_carts_reach_their_docks_without_crossing_each_others_footprints() -> TestResult {
    let mut native = AisleCrossing::new();
    let live = interpret(
        include_str!("aisle-crossing.xr"),
        "aisle-crossing.xr",
        "AisleCrossing",
    )?;
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    for (head_on, close_lane) in [(false, false), (true, false), (false, true)] {
        if native.get_head_on() != head_on {
            native.invoke_switch_routes();
            live.invoke("switch-routes", &[])?;
        }
        assert_eq!(native.get_head_on(), head_on);
        native.invoke_dispatch();
        live.invoke("dispatch", &[])?;
        for tick in 0..600 {
            if tick == 24 && close_lane {
                assert!(native.invoke_toggle_lane());
                assert_eq!(live.invoke("toggle-lane", &[])?, Some(true.into()));
            }
            let earlier_red = native.get_red();
            let earlier_blue = native.get_blue();
            native.invoke_advance(1.0 / 60.0);
            live.invoke("advance", &[(1.0 / 60.0).into()])?;
            compare(
                &live,
                &[
                    ("red", Value::Point2D(native.get_red())),
                    ("blue", Value::Point2D(native.get_blue())),
                    ("closest", native.get_closest().into()),
                    ("adjustments", native.get_adjustments().into()),
                    ("arrived", native.get_arrived().into()),
                    ("lane-closed", native.get_lane_closed().into()),
                    ("red-rerouted", native.get_red_rerouted().into()),
                ],
            )?;
            assert!(
                minimum_spacing(
                    earlier_red,
                    earlier_blue,
                    native.get_red(),
                    native.get_blue()
                ) >= 24.0 - 1e-8
            );
            if native.get_arrived() {
                break;
            }
        }
        assert!(
            native.get_arrived(),
            "head-on {head_on}, lane closed {close_lane}: {:?} and {:?}",
            native.get_red(),
            native.get_blue()
        );
        if close_lane {
            assert!(native.get_red_rerouted());
        } else {
            assert!(native.get_adjustments() > 0);
        }
    }
    Ok(())
}
