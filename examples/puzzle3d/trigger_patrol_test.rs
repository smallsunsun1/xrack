use trigger_patrol_ui::TriggerPatrol;
use xrack_interpreter::{Instance, Program};
use xrack_layout::{FrameCache, Interaction, Size};
use xrack_runtime::{Component, PhysicsWorld3D, Value};
use xrack_testing::FixedText;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn declarative_trigger_occupancy_matches_the_world_and_committed_callbacks() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("trigger-patrol.xr"),
        "trigger-patrol.xr",
        Default::default(),
    )?;
    let mut live = Program::from_module(&preview.module)?.create("TriggerPatrol")?;
    let mut native = TriggerPatrol::new();
    let mut native_frames = FrameCache::default();
    let mut live_frames = FrameCache::default();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    let mut commit = |native: &mut TriggerPatrol, live: &mut Instance| {
        settle(native, &mut native_frames);
        settle(live, &mut live_frames);
    };
    assert_eq!(native.get_count(), 0);
    assert_eq!(live.get("occupants")?, Value::IntList(Vec::new()));
    commit(&mut native, &mut live);
    let native_world = native.get_world();
    let Value::PhysicsWorld3D(live_world) = live.get("world")? else {
        return Err("missing interpreted physics world".into());
    };
    let native_alpha = native_world.body_by_id("alpha");
    let native_beta = native_world.body_by_id("beta");
    let live_alpha = live_world.body_by_id("alpha");
    let live_beta = live_world.body_by_id("beta");

    let step = |native: &mut TriggerPatrol, live: &Instance| -> TestResult {
        native.invoke_step();
        live.invoke("step", &[])?;
        Ok(())
    };
    let check = |native: &TriggerPatrol,
                 live: &Instance,
                 expected_native: &[i64],
                 expected_live: &[i64]|
     -> TestResult {
        let count = expected_native.len() as i64;
        assert_eq!(native.get_count(), count);
        assert_eq!(live.get("count")?, count.into());
        assert_eq!(native.model_occupants().snapshot(), expected_native);
        assert_eq!(
            live.get("occupants")?,
            Value::IntList(expected_live.to_vec())
        );
        assert_eq!(native.model_reported().snapshot(), expected_native);
        assert_eq!(
            live.get("reported")?,
            Value::IntList(expected_live.to_vec())
        );
        assert_eq!(live.take_error(), None);
        Ok(())
    };
    let move_alpha = |native: &mut TriggerPatrol, live: &Instance, inside: bool| -> TestResult {
        assert!(native.invoke_move_alpha(inside));
        assert_eq!(
            live.invoke("move-alpha", &[inside.into()])?,
            Some(true.into())
        );
        Ok(())
    };
    let move_beta = |native: &mut TriggerPatrol, live: &Instance, inside: bool| -> TestResult {
        assert!(native.invoke_move_beta(inside));
        assert_eq!(
            live.invoke("move-beta", &[inside.into()])?,
            Some(true.into())
        );
        Ok(())
    };

    assert!(
        native_alpha > 0 && native_alpha < native_beta && live_alpha > 0 && live_alpha < live_beta
    );
    check(&native, &live, &[], &[])?;
    move_alpha(&mut native, &live, true)?;
    move_beta(&mut native, &live, true)?;
    check(&native, &live, &[], &[])?;
    step(&mut native, &live)?;
    check(
        &native,
        &live,
        &[native_alpha, native_beta],
        &[live_alpha, live_beta],
    )?;
    assert_eq!(native.get_entries(), 0);
    assert_eq!(live.get("entries")?, 0_i64.into());
    commit(&mut native, &mut live);
    assert_eq!(native.get_entries(), 2);
    assert_eq!(live.get("entries")?, 2_i64.into());
    assert_eq!(native.get_first_entry_count(), 2);
    assert_eq!(live.get("first-entry-count")?, 2_i64.into());

    native.set_sensor_enabled(false);
    live.set("sensor-enabled", false.into())?;
    commit(&mut native, &mut live);
    step(&mut native, &live)?;
    commit(&mut native, &mut live);
    check(&native, &live, &[], &[])?;
    assert_eq!(native.get_exits(), 2);
    assert_eq!(live.get("exits")?, 2_i64.into());

    native.set_beta_reports(false);
    live.set("beta-reports", false.into())?;
    native.set_sensor_enabled(true);
    live.set("sensor-enabled", true.into())?;
    commit(&mut native, &mut live);
    step(&mut native, &live)?;
    commit(&mut native, &mut live);
    check(&native, &live, &[native_alpha], &[live_alpha])?;

    native.set_beta_reports(true);
    live.set("beta-reports", true.into())?;
    commit(&mut native, &mut live);
    step(&mut native, &live)?;
    check(&native, &live, &[native_alpha], &[live_alpha])?;
    move_beta(&mut native, &live, false)?;
    step(&mut native, &live)?;
    move_beta(&mut native, &live, true)?;
    step(&mut native, &live)?;
    commit(&mut native, &mut live);
    check(
        &native,
        &live,
        &[native_alpha, native_beta],
        &[live_alpha, live_beta],
    )?;

    native.set_alpha_present(false);
    live.set("alpha-present", false.into())?;
    commit(&mut native, &mut live);
    check(&native, &live, &[native_beta], &[live_beta])?;
    step(&mut native, &live)?;
    commit(&mut native, &mut live);
    assert_eq!(native.get_exits(), 3);
    assert_eq!(live.get("exits")?, 3_i64.into());
    native.set_sensor_present(false);
    live.set("sensor-present", false.into())?;
    commit(&mut native, &mut live);
    check(&native, &live, &[], &[])?;
    for world in [&native_world, &live_world] {
        assert_eq!(world.body_by_id("gate"), 0);
        assert!(world.trigger_bodies(0).is_empty());
    }
    Ok(())
}

fn settle(ui: &mut impl Component, cache: &mut FrameCache) {
    let size = Size::new(668.0, 465.0);
    let input = Interaction::default();
    for _ in 0..16 {
        let frame = cache.prepare(ui.render_shared(), size, &input, |scene| {
            xrack_layout::prepare_scene_with_input(ui, scene, size, &mut FixedText, &input)
        });
        if xrack_runtime::dispatch_loader_events(ui, frame.scene()) {
            return;
        }
    }
    panic!("trigger occupancy did not settle");
}
