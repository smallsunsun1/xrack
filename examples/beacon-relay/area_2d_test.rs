use area_2d_ui::{Area2DProbe, AreaCrossingsProbe, AreaOccupancyProbe};
use sensor_patrol_ui::SensorPatrol;
use xrack_interpreter::Program;
use xrack_layout::{FrameCache, Interaction, Size};
use xrack_runtime::{Component, Length, Value};
use xrack_testing::FixedText;

#[test]
fn area_overlaps_follow_committed_layout_on_both_backends() -> Result<(), Box<dyn std::error::Error>>
{
    let preview = xrack_compiler::prepare_preview(
        include_str!("area-2d.xr"),
        "area-2d.xr",
        Default::default(),
    )?;
    let mut dynamic = Program::from_module(&preview.module)?.create("Area2DProbe")?;
    let mut native = Area2DProbe::new();
    let mut aot = FrameCache::default();
    let mut interpreter = FrameCache::default();
    let mut check = |native: &mut Area2DProbe,
                     dynamic: &mut xrack_interpreter::Instance,
                     [enters, exits, late]: [i64; 3]|
     -> Result<(), Box<dyn std::error::Error>> {
        settle(native, &mut aot, Size::new(100.0, 60.0));
        settle(dynamic, &mut interpreter, Size::new(100.0, 60.0));
        assert_eq!(
            [
                native.get_enters(),
                native.get_exits(),
                native.get_late_enters()
            ],
            [enters, exits, late]
        );
        for (name, value) in [("enters", enters), ("exits", exits), ("late-enters", late)] {
            assert_eq!(dynamic.get(name)?, Value::Int(value), "{name}");
        }
        if enters > 0 {
            assert_eq!(native.get_last_tag(), "rover");
            assert_eq!(dynamic.get("last-tag")?, Value::String("rover".into()));
            assert!(native.get_last_handle() > 0);
            assert!(matches!(dynamic.get("last-handle")?, Value::Int(handle) if handle > 0));
        }
        Ok(())
    };
    check(&mut native, &mut dynamic, [0, 0, 0])?;
    native.set_mover_x(Length(108.0));
    dynamic.set("mover-x", Length(108.0).into())?;
    check(&mut native, &mut dynamic, [0, 0, 0])?;
    native.set_mover_x(Length(115.0));
    dynamic.set("mover-x", Length(115.0).into())?;
    check(&mut native, &mut dynamic, [1, 0, 0])?;
    native.set_angle(118.0);
    dynamic.set("angle", Value::Float(118.0))?;
    check(&mut native, &mut dynamic, [1, 0, 0])?;
    native.set_mask(2);
    dynamic.set("mask", Value::Int(2))?;
    check(&mut native, &mut dynamic, [1, 1, 0])?;
    native.set_mask(1);
    dynamic.set("mask", Value::Int(1))?;
    check(&mut native, &mut dynamic, [2, 1, 0])?;
    native.set_present(false);
    dynamic.set("present", Value::Bool(false))?;
    check(&mut native, &mut dynamic, [2, 2, 0])?;

    // The first handler invalidates the pending enter for the second listener.
    native.set_close_on_enter(true);
    dynamic.set("close-on-enter", Value::Bool(true))?;
    native.set_present(true);
    dynamic.set("present", Value::Bool(true))?;
    check(&mut native, &mut dynamic, [3, 3, 0])?;
    assert!(!native.get_present());
    assert_eq!(dynamic.get("present")?, Value::Bool(false));
    assert_eq!(dynamic.take_error(), None);
    Ok(())
}

#[test]
fn sensor_shape_changes_only_report_actual_overlap_transitions()
-> Result<(), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("sensor-patrol.xr"),
        "sensor-patrol.xr",
        Default::default(),
    )?;
    let mut live = Program::from_module(&preview.module)?.create("SensorPatrol")?;
    let mut native = SensorPatrol::new();
    let mut native_cache = FrameCache::default();
    let mut live_cache = FrameCache::default();
    let size = Size::new(590.0, 475.0);
    for (shape, spot, detected, enters, exits) in [
        ("rectangle", 0, false, 0, 0),
        ("rectangle", 1, true, 1, 0),
        ("ellipse", 1, false, 1, 1),
        ("capsule", 1, false, 1, 1),
        ("capsule", 2, true, 2, 1),
        ("ellipse", 2, true, 2, 1),
        ("invalid", 2, false, 2, 2),
        ("rectangle", 2, true, 3, 2),
        ("ellipse", 0, false, 3, 3),
    ] {
        native.set_sensor_shape(shape.to_owned());
        live.set("sensor-shape", shape.to_owned().into())?;
        native.set_spot(spot);
        live.set("spot", spot.into())?;
        settle(&mut native, &mut native_cache, size);
        settle(&mut live, &mut live_cache, size);
        assert_eq!(
            (
                native.get_detected(),
                native.get_enters(),
                native.get_exits()
            ),
            (detected, enters, exits),
            "{shape} at {spot}"
        );
        assert_eq!(live.get("detected")?, detected.into());
        assert_eq!(live.get("enters")?, enters.into());
        assert_eq!(live.get("exits")?, exits.into());
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn committed_occupancy_precedes_events_and_keeps_distinct_handles()
-> Result<(), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("area-2d.xr"),
        "area-2d.xr",
        Default::default(),
    )?;
    let mut live = Program::from_module(&preview.module)?.create("AreaOccupancyProbe")?;
    let mut native = AreaOccupancyProbe::new();
    let mut native_cache = FrameCache::default();
    let mut live_cache = FrameCache::default();
    let size = Size::new(150.0, 100.0);
    native.set_first_present(true);
    native.set_second_present(true);
    live.set("first-present", true.into())?;
    live.set("second-present", true.into())?;
    let input = Interaction::default();
    let _uncommitted = native_cache.prepare(native.render_shared(), size, &input, |scene| {
        xrack_layout::prepare_scene_with_input(&mut native, scene, size, &mut FixedText, &input)
    });
    let _uncommitted_live = live_cache.prepare(live.render_shared(), size, &input, |scene| {
        xrack_layout::prepare_scene_with_input(&mut live, scene, size, &mut FixedText, &input)
    });
    assert_eq!(native.get_count(), 0);
    assert_eq!(live.get("count")?, 0_i64.into());

    let mut commit = |native: &mut AreaOccupancyProbe,
                      live: &mut xrack_interpreter::Instance,
                      count: i64,
                      silent_count: i64,
                      enters: i64,
                      exits: i64|
     -> Result<(Vec<i64>, Vec<i64>), Box<dyn std::error::Error>> {
        settle(native, &mut native_cache, size);
        settle(live, &mut live_cache, size);
        assert_eq!(
            (
                native.get_count(),
                native.get_silent_count(),
                native.get_enters(),
                native.get_exits()
            ),
            (count, silent_count, enters, exits)
        );
        for (name, expected) in [
            ("count", count),
            ("silent-count", silent_count),
            ("enters", enters),
            ("exits", exits),
        ] {
            assert_eq!(live.get(name)?, expected.into());
        }
        let native_handles = native.model_handles().snapshot();
        let Value::IntList(live_handles) = live.get("handles")? else {
            panic!("expected overlap handles");
        };
        for handles in [&native_handles, &live_handles] {
            assert_eq!(handles.len(), count as usize);
            assert!(handles.iter().all(|&handle| handle > 0));
            assert!(handles.windows(2).all(|pair| pair[0] < pair[1]));
        }
        assert_eq!(live.take_error(), None);
        Ok((native_handles, live_handles))
    };

    let (native_handles, live_handles) = commit(&mut native, &mut live, 2, 2, 2, 0)?;
    assert_eq!(native.get_first_enter_count(), 2);
    assert_eq!(live.get("first-enter-count")?, 2_i64.into());
    assert_eq!(native.model_tags().snapshot(), ["rover", "rover"]);
    assert_eq!(
        live.get("tags")?,
        Value::StringList(vec!["rover".into(), "rover".into()])
    );

    native.set_second_tag("partner".into());
    live.set("second-tag", "partner".to_owned().into())?;
    let current = commit(&mut native, &mut live, 2, 2, 2, 0)?;
    assert_eq!(current, (native_handles.clone(), live_handles.clone()));
    let partner_index = |tags: &[String]| tags.iter().position(|tag| tag == "partner");
    let native_partner =
        native_handles[partner_index(&native.model_tags().snapshot()).expect("native partner tag")];
    let Value::StringList(tags) = live.get("tags")? else {
        panic!("expected overlap tags");
    };
    let live_partner = live_handles[partner_index(&tags).expect("interpreted partner tag")];

    native.set_second_layer(2);
    live.set("second-layer", 2_i64.into())?;
    let (native_remaining, live_remaining) = commit(&mut native, &mut live, 1, 1, 2, 1)?;
    assert!(!native_remaining.contains(&native_partner));
    assert!(!live_remaining.contains(&live_partner));
    assert_eq!(native.get_first_exit_count(), 1);
    assert_eq!(live.get("first-exit-count")?, 1_i64.into());

    native.set_scanning(false);
    live.set("scanning", false.into())?;
    commit(&mut native, &mut live, 0, 1, 2, 2)?;

    native.set_first_present(false);
    native.set_second_layer(1);
    native.set_scanning(true);
    live.set("first-present", false.into())?;
    live.set("second-layer", 1_i64.into())?;
    live.set("scanning", true.into())?;
    let (native_remaining, live_remaining) = commit(&mut native, &mut live, 1, 1, 3, 2)?;
    assert_eq!(native_remaining, [native_partner]);
    assert_eq!(live_remaining, [live_partner]);

    native.set_second_present(false);
    live.set("second-present", false.into())?;
    commit(&mut native, &mut live, 0, 0, 3, 3)?;
    Ok(())
}

#[test]
fn swept_area_events_follow_committed_motion_without_changing_occupancy()
-> Result<(), Box<dyn std::error::Error>> {
    let program = xrack_compiler::prepare_preview(
        include_str!("area-2d.xr"),
        "area-2d.xr",
        Default::default(),
    )?;
    let mut live = Program::from_module(&program.module)?.create("AreaCrossingsProbe")?;
    let mut native = AreaCrossingsProbe::new();
    let mut native_cache = FrameCache::default();
    let mut live_cache = FrameCache::default();
    let size = Size::new(150.0, 100.0);
    settle(&mut native, &mut native_cache, size);
    settle(&mut live, &mut live_cache, size);

    native.set_rover_x(Length(95.0));
    live.set("rover-x", Length(95.0).into())?;
    let input = Interaction::default();
    let _staged_native = native_cache.prepare(native.render_shared(), size, &input, |scene| {
        xrack_layout::prepare_scene_with_input(&mut native, scene, size, &mut FixedText, &input)
    });
    let _staged_live = live_cache.prepare(live.render_shared(), size, &input, |scene| {
        xrack_layout::prepare_scene_with_input(&mut live, scene, size, &mut FixedText, &input)
    });
    assert_eq!(native.get_crossings(), 0);
    assert_eq!(live.get("crossings")?, 0_i64.into());

    for (x, width, offset, epoch, mask, expected, trace) in [
        (5.0, 4.0, 0.0, 0, 1, [0, 0, 0, 0], ""),
        (95.0, 4.0, 0.0, 0, 1, [2, 0, 0, 0], "AB"),
        (95.0, 4.0, 0.0, 0, 1, [2, 0, 0, 0], "AB"),
        (5.0, 4.0, 0.0, 1, 1, [2, 0, 0, 0], "AB"),
        (95.0, 6.0, 0.0, 1, 1, [2, 0, 0, 0], "AB"),
        (5.0, 6.0, 0.0, 1, 1, [4, 0, 0, 0], "ABBA"),
        (32.0, 6.0, 0.0, 1, 1, [4, 1, 0, 1], "ABBA"),
        (95.0, 6.0, 0.0, 1, 1, [5, 1, 1, 0], "ABBAB"),
        (5.0, 6.0, -90.0, 1, 1, [5, 1, 1, 0], "ABBAB"),
        (5.0, 6.0, 0.0, 1, 0, [5, 1, 1, 0], "ABBAB"),
        (95.0, 6.0, 0.0, 1, 0, [5, 1, 1, 0], "ABBAB"),
    ] {
        native.set_rover_x(Length(x));
        native.set_rover_width(Length(width));
        native.set_gate_offset(Length(offset));
        native.set_rover_epoch(epoch);
        native.set_gate_mask(mask);
        live.set("rover-x", Length(x).into())?;
        live.set("rover-width", Length(width).into())?;
        live.set("gate-offset", Length(offset).into())?;
        live.set("rover-epoch", epoch.into())?;
        live.set("gate-mask", mask.into())?;
        settle(&mut native, &mut native_cache, size);
        settle(&mut live, &mut live_cache, size);
        assert_eq!(
            [
                native.get_crossings(),
                native.get_enters(),
                native.get_exits(),
                native.get_gate_occupancy()
            ],
            expected,
            "x={x}, width={width}, offset={offset}, epoch={epoch}, mask={mask}"
        );
        for (name, value) in ["crossings", "enters", "exits", "gate-occupancy"]
            .into_iter()
            .zip(expected)
        {
            assert_eq!(live.get(name)?, value.into(), "{name} at x={x}");
        }
        assert_eq!(native.get_trace(), trace);
        assert_eq!(live.get("trace")?, trace.to_owned().into());
        let first = native.get_first_fraction();
        let second = native.get_second_fraction();
        assert_eq!(live.get("first-fraction")?, first.into());
        assert_eq!(live.get("second-fraction")?, second.into());
        if trace == "AB" {
            assert!((0.22..0.27).contains(&first), "first entry {first}");
            assert!((0.62..0.69).contains(&second), "second entry {second}");
        } else if trace == "ABBA" {
            assert!((0.60..0.66).contains(&first), "reverse first entry {first}");
            assert!(
                (0.19..0.24).contains(&second),
                "reverse second entry {second}"
            );
        }
        assert_eq!(native.get_unrelated_crossings(), 0);
        assert_eq!(live.get("unrelated-crossings")?, 0_i64.into());
        if expected[0] > 0 {
            assert_eq!(native.get_last_tag(), "scout");
            assert!(native.get_last_handle() > 0);
            assert_eq!(live.get("last-tag")?, "scout".to_owned().into());
            assert!(matches!(live.get("last-handle")?, Value::Int(handle) if handle > 0));
        }
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

fn settle(ui: &mut impl Component, cache: &mut FrameCache, size: Size) {
    let input = Interaction::default();
    for _ in 0..12 {
        let frame = cache.prepare(ui.render_shared(), size, &input, |scene| {
            xrack_layout::prepare_scene_with_input(ui, scene, size, &mut FixedText, &input)
        });
        if xrack_runtime::dispatch_loader_events(ui, frame.scene()) {
            return;
        }
    }
    panic!("area overlap handlers did not settle");
}
