use std::sync::Arc;

use buoy_pool_ui::{BuoyPool, PhysicsGroupProbe, PoolSensorEventProbe, SpawnSnapshotProbe};
use entity_hangar_ui::EntityHangar;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{RecordList, Value, scene3d::SceneModel};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn mounted_scopes_migrate_and_unload_without_erasing_the_parent_world() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("entity-hangar.xr"),
        "examples/beacon-relay/entity-hangar.xr",
        Default::default(),
    )?;
    let size = Size::new(730.0, 390.0);
    let mut aot = UiDriver::headless(EntityHangar::new(), size);
    let mut live = UiDriver::headless(
        Program::from_module(&preview.module)?.create("EntityHangar")?,
        size,
    );
    let mut snapshot = |buttons: &[&str]| -> TestResult<[i64; 7]> {
        for button in buttons {
            aot.click(button);
            live.click(button);
        }
        let app = aot.component();
        let values = [
            app.get_flat_body(),
            app.get_flat_sensor(),
            app.get_depth_body(),
            app.get_depth_sensor(),
            app.get_reserved_body(),
            app.get_reported_body(),
            app.get_reported_sensor(),
        ];
        for (name, value) in [
            "flat-body",
            "flat-sensor",
            "depth-body",
            "depth-sensor",
            "reserved-body",
            "reported-body",
            "reported-sensor",
        ]
        .into_iter()
        .zip(values)
        {
            assert_eq!(live.component().get(name)?, value.into(), "{name}");
        }
        assert_eq!(live.component().get("accepted")?, app.get_accepted().into());
        assert_eq!(live.component().get("message")?, app.get_message().into());
        assert_eq!(live.component().take_error(), None);
        Ok(values)
    };

    let [
        first_box,
        first_sensor,
        0,
        0,
        0,
        reported_box,
        reported_sensor,
    ] = snapshot(&["mount-button", "sync-button"])?
    else {
        return Err("initial 2D scope did not mount".into());
    };
    assert!(first_box > 0 && first_sensor > 0);
    assert_eq!((first_box, first_sensor), (reported_box, reported_sensor));
    let [
        flat_box,
        flat_sensor,
        0,
        0,
        reserved,
        reported_box,
        reported_sensor,
    ] = snapshot(&["to-reserved", "sync-button"])?
    else {
        return Err("rejected migration changed the spawned group".into());
    };
    assert_eq!(
        [flat_box, flat_sensor, reported_box, reported_sensor],
        [first_box, first_sensor, first_box, first_sensor]
    );
    assert!(reserved > 0);
    let [0, 0, moved_box, moved_sensor, wall, _, _] = snapshot(&["to-spatial", "sync-button"])?
    else {
        return Err("migration left bodies in the old world".into());
    };
    assert!(moved_box > 0 && moved_sensor > 0);
    assert_eq!(wall, reserved);
    assert_eq!(
        snapshot(&["sync-button"])?[2..5],
        [moved_box, moved_sensor, wall]
    );
    assert_eq!(snapshot(&["mount-button"])?[..5], [0, 0, 0, 0, wall]);
    let [0, 0, recreated_box, recreated_sensor, still_reserved, _, _] =
        snapshot(&["mount-button", "sync-button"])?
    else {
        return Err("could not reclaim the released groups".into());
    };
    assert!(recreated_box > moved_box && recreated_sensor > moved_sensor);
    assert_eq!(still_reserved, reserved);
    Ok(())
}

struct Both {
    native: UiDriver<BuoyPool>,
    live: UiDriver<Instance>,
}

impl Both {
    fn open() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("buoy-pool.xr"),
            "examples/beacon-relay/buoy-pool.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("BuoyPool")?;
        live.set("automatic", false.into())?;
        let mut native = BuoyPool::new();
        native.set_automatic(false);
        let size = Size::new(768.0, 438.0);
        Ok(Self {
            native: UiDriver::headless(native, size),
            live: UiDriver::headless(live, size),
        })
    }

    fn live_slots(&self) -> TestResult<RecordList> {
        let Value::RecordList(slots) = self.live.component().get("slots")? else {
            return Err("missing interpreted slot model".into());
        };
        Ok(slots)
    }

    fn live_scene(&self) -> TestResult<Arc<SceneModel>> {
        let Value::SceneObjects(scene) = self.live.component().get("buoys")? else {
            return Err("missing interpreted buoy scene".into());
        };
        Ok(scene)
    }

    fn check(&self) -> TestResult {
        let native = self.native.component();
        let live = self.live.component();
        for (name, expected) in [
            ("capacity", native.get_capacity().into()),
            ("active-count", native.get_active_count().into()),
            ("clock", native.get_clock().into()),
            ("expired", native.get_expired().into()),
            ("selected", native.get_selected().into()),
            ("checkpoint-ready", native.get_checkpoint_ready().into()),
            ("sensors-ready", native.get_sensors_ready().into()),
            ("flat-sensor", native.get_flat_sensor().into()),
            ("depth-sensor", native.get_depth_sensor().into()),
            ("flat-entries", native.get_flat_entries().into()),
            ("flat-exits", native.get_flat_exits().into()),
            ("depth-entries", native.get_depth_entries().into()),
            ("depth-exits", native.get_depth_exits().into()),
            ("sensor-mode", native.get_sensor_mode().into()),
            ("probe-filtered", native.get_probe_filtered().into()),
            ("message", Value::String(native.get_message())),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        let slots = self.live_slots()?;
        let native_slots = native.get_slots();
        assert_eq!(slots.model().len(), native_slots.len());
        for (index, row) in native_slots.into_iter().enumerate() {
            let interpreted = slots.model().row_at(index as i64).ok_or("missing slot")?;
            for (name, expected) in [
                ("slot", row.slot.into()),
                ("kind", Value::String(row.kind)),
                ("ticket", row.ticket.into()),
                ("active", row.active.into()),
                ("deadline", row.deadline.into()),
                ("center", row.center.into()),
                ("position", row.position.into()),
                ("orientation", row.orientation.into()),
            ] {
                assert_eq!(
                    interpreted.field(name),
                    Some(&expected),
                    "row {index} {name}"
                );
            }
        }
        let visible_parts = (native.get_active_count() * 2) as usize;
        assert_eq!(native.get_buoys().objects().len(), visible_parts);
        assert_eq!(self.live_scene()?.objects().len(), visible_parts);
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn run(
        &mut self,
        method: &str,
        args: &[Value],
        action: impl FnOnce(&mut BuoyPool) -> Option<Value>,
    ) -> TestResult<Option<Value>> {
        let mut native = None;
        let mut live = None;
        self.native.update(|ui| native = action(ui));
        self.live.update(|ui| live = Some(ui.invoke(method, args)));
        assert_eq!(native, live.ok_or("interpreter did not run the command")??);
        self.check()?;
        Ok(native)
    }

    fn reserve(&mut self, count: i64, accepted: bool) -> TestResult {
        let result = self.run("reserve", &[count.into()], |ui| {
            Some(ui.invoke_reserve(count).into())
        })?;
        assert_eq!(result, Some(accepted.into()));
        Ok(())
    }

    fn deploy(&mut self, label: &str, x: f64, lifetime: i64, accepted: bool) -> TestResult {
        let result = self.run(
            "deploy",
            &[
                Value::String(label.into()),
                x.into(),
                0.0.into(),
                lifetime.into(),
            ],
            |ui| Some(ui.invoke_deploy(label.into(), x, 0.0, lifetime).into()),
        )?;
        assert_eq!(result, Some(accepted.into()));
        Ok(())
    }

    fn release(&mut self, slot: i64, ticket: i64, accepted: bool) -> TestResult {
        let result = self.run("recover", &[slot.into(), ticket.into()], |ui| {
            Some(ui.invoke_recover(slot, ticket).into())
        })?;
        assert_eq!(result, Some(accepted.into()));
        Ok(())
    }

    fn age(&mut self, ticks: i64) -> TestResult {
        self.run("advance", &[ticks.into()], |ui| {
            ui.invoke_advance(ticks);
            None
        })?;
        Ok(())
    }

    fn detect(&mut self, x: f64, z: f64, expected: [i64; 2]) -> TestResult {
        for (spatial, expected) in [false, true].into_iter().zip(expected) {
            let hit = self.run("detect-buoy", &[x.into(), z.into(), spatial.into()], |ui| {
                Some(ui.invoke_detect_buoy(x, z, spatial).into())
            })?;
            assert_eq!(hit, Some(expected.into()), "spatial query: {spatial}");
        }
        Ok(())
    }
}

#[test]
fn pool_sensors_follow_motion_expiry_and_checkpoint_restore_in_2d_and_3d() -> TestResult {
    let mut both = Both::open()?;
    both.reserve(2, true)?;
    both.deploy("sensor", -2.0, 8, true)?;
    let ui = both.native.component();
    let identity = ui.get_latest();
    let initial = [ui.get_flat_sensor(), ui.get_depth_sensor()];
    assert!(initial.iter().all(|handle| *handle > 0));
    assert!(ui.get_sensors_ready());
    both.detect(-2.0, 0.0, initial)?;
    both.run(
        "tow",
        &[
            identity.slot.into(),
            identity.ticket.into(),
            1.0.into(),
            0.6.into(),
        ],
        |ui| {
            Some(
                ui.invoke_tow(identity.slot, identity.ticket, 1.0, 0.6)
                    .into(),
            )
        },
    )?;
    both.detect(-2.0, 0.0, [0, 0])?;
    both.detect(1.0, 0.6, initial)?;
    both.run("save-checkpoint", &[], |ui| {
        ui.invoke_save_checkpoint();
        None
    })?;
    both.age(8)?;
    both.detect(1.0, 0.6, [0, 0])?;
    both.run("restore-checkpoint", &[], |ui| {
        Some(ui.invoke_restore_checkpoint().into())
    })?;
    let restored = both.native.component();
    let current = [restored.get_flat_sensor(), restored.get_depth_sensor()];
    assert!(current.into_iter().zip(initial).all(|(new, old)| new > old));
    both.detect(1.0, 0.6, current)?;
    both.release(identity.slot, identity.ticket, false)?;
    both.run("recall", &[], |ui| Some(ui.invoke_recall().into()))?;
    both.detect(1.0, 0.6, [0, 0])?;
    Ok(())
}

#[test]
fn pooled_box_volumes_rotate_and_change_filters_without_recreating_the_box() -> TestResult {
    let mut both = Both::open()?;
    both.reserve(1, true)?;
    both.deploy("survey", 0.0, 0, true)?;
    let ui = both.native.component();
    let spheres = [ui.get_flat_sensor(), ui.get_depth_sensor()];
    both.native.click("volume-button");
    both.live.click("volume-button");
    both.check()?;
    let ui = both.native.component();
    let boxes = [ui.get_flat_sensor(), ui.get_depth_sensor()];
    assert_eq!(ui.get_sensor_mode(), 1);
    assert!(
        boxes
            .into_iter()
            .zip(spheres)
            .all(|(next, prior)| next > prior)
    );
    both.detect(0.6, 0.0, boxes)?;
    both.detect(0.0, 0.6, [0, 0])?;

    both.native.click("volume-button");
    both.live.click("volume-button");
    both.check()?;
    let ui = both.native.component();
    assert_eq!(ui.get_sensor_mode(), 2);
    assert_eq!([ui.get_flat_sensor(), ui.get_depth_sensor()], boxes);
    both.detect(0.6, 0.0, [0, 0])?;
    both.detect(0.0, 0.6, boxes)?;

    both.native.click("scan-button");
    both.live.click("scan-button");
    both.check()?;
    let ui = both.native.component();
    assert_eq!((ui.get_flat_entries(), ui.get_depth_entries()), (1, 1));
    both.native.click("filter-button");
    both.live.click("filter-button");
    both.check()?;
    let ui = both.native.component();
    assert!(ui.get_probe_filtered());
    assert_eq!((ui.get_flat_exits(), ui.get_depth_exits()), (1, 1));
    assert_eq!([ui.get_flat_sensor(), ui.get_depth_sensor()], boxes);
    both.native.click("filter-button");
    both.live.click("filter-button");
    both.check()?;
    let ui = both.native.component();
    assert!(!ui.get_probe_filtered());
    assert_eq!((ui.get_flat_entries(), ui.get_depth_entries()), (2, 2));
    assert_eq!([ui.get_flat_sensor(), ui.get_depth_sensor()], boxes);

    both.run("save-checkpoint", &[], |ui| {
        ui.invoke_save_checkpoint();
        None
    })?;
    both.native.click("volume-button");
    both.live.click("volume-button");
    both.native.click("filter-button");
    both.live.click("filter-button");
    both.check()?;
    let restored = both.run("restore-checkpoint", &[], |ui| {
        Some(ui.invoke_restore_checkpoint().into())
    })?;
    assert_eq!(restored, Some(true.into()));
    let ui = both.native.component();
    assert_eq!(ui.get_sensor_mode(), 2);
    assert!(!ui.get_probe_filtered());
    let sensors = [ui.get_flat_sensor(), ui.get_depth_sensor()];
    both.detect(0.0, 0.6, sensors)?;
    Ok(())
}

#[test]
fn scan_controls_report_each_entry_and_exit_in_both_worlds() -> TestResult {
    let mut both = Both::open()?;
    both.reserve(2, true)?;
    both.deploy("survey", 0.0, 0, true)?;
    both.native.click("scan-button");
    both.live.click("scan-button");
    both.check()?;
    let ui = both.native.component();
    assert_eq!((ui.get_flat_entries(), ui.get_depth_entries()), (1, 1));
    both.age(1)?;
    let ui = both.native.component();
    assert_eq!((ui.get_flat_entries(), ui.get_depth_entries()), (1, 1));
    both.native.click("scan-button");
    both.live.click("scan-button");
    both.check()?;
    let ui = both.native.component();
    assert_eq!((ui.get_flat_exits(), ui.get_depth_exits()), (1, 1));
    Ok(())
}

struct SensorProbe {
    native: PoolSensorEventProbe,
    live: Instance,
}

impl SensorProbe {
    fn open() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("buoy-pool.xr"),
            "examples/beacon-relay/buoy-pool.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("PoolSensorEventProbe")?;
        let mut native = PoolSensorEventProbe::new();
        native.invoke_prepare();
        live.invoke("prepare", &[])?;
        Ok(Self { native, live })
    }

    fn step(&mut self, x: f64, replace_next: bool, expected: i64, events: &str) -> TestResult {
        assert_eq!(self.native.invoke_step_at(x, replace_next), expected);
        assert_eq!(
            self.live
                .invoke("step-at", &[x.into(), replace_next.into()])?,
            Some(expected.into())
        );
        self.check(events)
    }

    fn check(&self, events: &str) -> TestResult {
        assert_eq!(self.native.get_events().as_str(), events);
        assert_eq!(self.live.get("events")?, events.to_owned().into());
        for (name, value) in [
            ("step", self.native.get_step()),
            ("event-batch", self.native.get_event_batch()),
            ("second-ticket", self.native.get_second_ticket()),
        ] {
            assert_eq!(self.live.get(name)?, value.into());
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }
}

#[test]
fn batched_sensor_events_drop_stale_ticket_after_callback_replaces_a_slot() -> TestResult {
    let mut probe = SensorProbe::open()?;
    assert_eq!(probe.native.invoke_deliver(), 0);
    assert_eq!(probe.live.invoke("deliver", &[])?, Some(0_i64.into()));
    probe.step(0.25, false, 2, "0.1:in;1.2:in;")?;
    assert_eq!(probe.native.invoke_deliver(), 0);
    assert_eq!(probe.live.invoke("deliver", &[])?, Some(0_i64.into()));
    probe.step(3.0, false, 2, "0.1:out;1.2:out;")?;
    probe.step(0.25, true, 1, "0.1:in;")?;
    assert_eq!(probe.native.get_second_ticket(), 3);
    probe.step(0.25, false, 1, "1.3:in;")?;
    let mut batch = probe.native.get_event_batch();
    for _ in 0..2 {
        probe.native.invoke_reset_world();
        probe.live.invoke("reset-world", &[])?;
        probe.step(0.25, false, 2, "0.1:in;1.3:in;")?;
        assert_eq!(probe.native.get_step(), 1);
        batch += 1;
        assert_eq!(probe.native.get_event_batch(), batch);
    }
    Ok(())
}

#[test]
fn one_advance_delivers_crossings_in_each_sensors_order() -> TestResult {
    let mut probe = SensorProbe::open()?;
    assert_eq!(probe.native.invoke_run_crossing(), 4);
    assert_eq!(probe.live.invoke("run-crossing", &[])?, Some(4_i64.into()));
    probe.check("0.1:in;0.1:out;1.2:in;1.2:out;")?;
    assert_eq!(probe.native.get_step(), 9);
    assert_eq!(probe.native.get_event_batch(), 1);
    Ok(())
}

#[test]
fn grouped_scene_calls_agree_across_backends() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("buoy-pool.xr"),
        "examples/beacon-relay/buoy-pool.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("PhysicsGroupProbe")?;
    let mut native = PhysicsGroupProbe::new();
    for group in ["one", "two", "one"] {
        assert!(native.invoke_configure(group.into()));
        assert_eq!(
            live.invoke("configure", &[group.to_owned().into()])?,
            Some(true.into())
        );
    }
    let first = native.invoke_joint("one".into());
    let second = native.invoke_joint("two".into());
    assert!(first > 0 && second > first);
    let one = [Value::String("one".into())];
    let two = [Value::String("two".into())];
    assert_eq!(live.invoke("joint", &one)?, Some(first.into()));
    assert_eq!(live.invoke("joint", &two)?, Some(second.into()));
    assert!(native.invoke_clear("one".into()));
    assert_eq!(live.invoke("clear", &one)?, Some(true.into()));
    assert_eq!(native.invoke_joint("one".into()), 0);
    assert_eq!(native.invoke_joint("two".into()), second);
    assert_eq!(live.invoke("joint", &one)?, Some(0_i64.into()));
    assert_eq!(live.invoke("joint", &two)?, Some(second.into()));
    Ok(())
}

#[test]
fn checkpoint_restores_entities_lifetimes_and_slot_order_with_fresh_handles() -> TestResult {
    let mut both = Both::open()?;
    both.reserve(4, true)?;
    both.deploy("leave first", -2.0, 0, true)?;
    let first = both.native.component().get_latest();
    both.deploy("leave second", 0.0, 0, true)?;
    let second = both.native.component().get_latest();
    both.deploy("saved buoy", 1.5, 10, true)?;
    let saved = both.native.component().get_latest();
    both.release(second.slot, second.ticket, true)?;
    both.release(first.slot, first.ticket, true)?;
    both.age(6)?;
    let native_model = both.native.component().model_slots();
    let live_model = both.live_slots()?;
    let index = usize::try_from(saved.slot)?;
    let native_key = native_model.row_key(index).ok_or("missing native row")?;
    let live_key = live_model
        .model()
        .row_key(index)
        .ok_or("missing interpreter row")?;
    let original = native_model
        .row_at(saved.slot)
        .ok_or("missing saved buoy")?;
    both.run("save-checkpoint", &[], |ui| {
        ui.invoke_save_checkpoint();
        None
    })?;
    both.age(4)?;
    assert_eq!(both.native.component().get_expired(), 1);
    both.reserve(5, true)?;
    both.deploy("post-checkpoint", -1.0, 0, true)?;
    let newer_ticket = both.native.component().get_latest().ticket;
    let restored = both.run("restore-checkpoint", &[], |ui| {
        Some(ui.invoke_restore_checkpoint().into())
    })?;
    assert_eq!(restored, Some(true.into()));
    let native = both.native.component();
    assert_eq!(native.get_capacity(), 4);
    assert_eq!(native.get_clock(), 6);
    assert_eq!(native.get_expired(), 0);
    assert_eq!(native.get_active_count(), 1);
    assert!(native.get_selected());
    let fresh = native.get_latest();
    assert_eq!(fresh.slot, saved.slot);
    assert!(fresh.ticket > newer_ticket);
    assert_eq!(native_model.row_key(index), Some(native_key));
    assert_eq!(live_model.model().row_key(index), Some(live_key));
    let buoy = native_model
        .row_at(saved.slot)
        .ok_or("restored buoy absent")?;
    assert_eq!(buoy.center, original.center);
    assert_eq!(buoy.position, original.position);
    assert_eq!(buoy.orientation, original.orientation);
    assert_eq!(buoy.deadline, original.deadline);
    both.release(saved.slot, saved.ticket, false)?;
    both.deploy("next", 0.0, 0, true)?;
    assert_eq!(both.native.component().get_latest().slot, first.slot);
    both.deploy("then", 0.0, 0, true)?;
    assert_eq!(both.native.component().get_latest().slot, second.slot);
    both.age(3)?;
    assert_eq!(both.native.component().get_active_count(), 3);
    both.age(1)?;
    assert_eq!(both.native.component().get_active_count(), 2);
    assert_eq!(both.native.component().get_expired(), 1);
    both.run("restore-checkpoint", &[], |ui| {
        Some(ui.invoke_restore_checkpoint().into())
    })?;
    assert_eq!(both.native.component().get_clock(), 6);
    assert_eq!(both.native.component().get_active_count(), 1);
    both.release(fresh.slot, fresh.ticket, false)?;
    Ok(())
}

#[test]
fn invalid_pool_checkpoints_leave_both_backends_untouched() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("buoy-pool.xr"),
        "examples/beacon-relay/buoy-pool.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("SpawnSnapshotProbe")?;
    let mut native = SpawnSnapshotProbe::new();
    native.invoke_prepare();
    live.invoke("prepare", &[])?;
    for free in [vec![2, 2], vec![0, 1], vec![1, 3], vec![1]] {
        assert!(!native.invoke_restore_with_free(free.clone()));
        assert_eq!(
            live.invoke("restore-with-free", &[Value::IntModel(free.into())])?,
            Some(false.into())
        );
    }
    for (deadline, x) in [(3, 0.0), (-1, 0.0), (8, f64::INFINITY)] {
        assert!(!native.invoke_restore_with_row(deadline, x));
        assert_eq!(
            live.invoke("restore-with-row", &[deadline.into(), x.into()])?,
            Some(false.into())
        );
    }
    for (name, value) in [
        ("ticket", native.get_ticket()),
        ("clock", native.get_clock()),
        ("active-count", native.get_active_count()),
    ] {
        assert_eq!(live.get(name)?, value.into());
    }
    assert_eq!(
        (
            native.get_ticket(),
            native.get_clock(),
            native.get_active_count()
        ),
        (1, 3, 1)
    );
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn released_slots_keep_their_row_identity_and_reject_stale_tickets() -> TestResult {
    let mut both = Both::open()?;
    both.deploy("survey", 0.0, 0, false)?;
    both.reserve(2, true)?;
    let native = both.native.component().model_slots();
    let live = both.live_slots()?;
    let native_key = native.row_key(0).ok_or("missing native row")?;
    let live_key = live.model().row_key(0).ok_or("missing interpreter row")?;
    both.deploy("survey", -1.4, 30, true)?;
    let first = both.native.component().get_latest();
    assert_eq!(first.slot, 0);
    assert_eq!(first.ticket, 1);
    both.deploy("persistent", 2.0, 0, true)?;
    both.deploy("full", 0.0, 0, false)?;
    both.release(first.slot, first.ticket, true)?;
    both.deploy("replacement", 1.0, 0, true)?;
    let replacement = both.native.component().get_latest();
    assert_eq!(first.slot, replacement.slot);
    assert!(replacement.ticket > first.ticket);
    both.release(first.slot, first.ticket, false)?;
    for (ticket, accepted) in [(first.ticket, false), (replacement.ticket, true)] {
        let moved = both.run(
            "tow",
            &[
                replacement.slot.into(),
                ticket.into(),
                0.0.into(),
                1.0.into(),
            ],
            |ui| Some(ui.invoke_tow(replacement.slot, ticket, 0.0, 1.0).into()),
        )?;
        assert_eq!(moved, Some(accepted.into()));
    }
    assert_eq!(native.row_key(0), Some(native_key));
    assert_eq!(live.model().row_key(0), Some(live_key));
    both.reserve(4, true)?;
    both.reserve(3, false)?;
    assert_eq!(native.row_key(0), Some(native_key));
    assert_eq!(live.model().row_key(0), Some(live_key));
    Ok(())
}

#[test]
fn elapsed_ticks_only_change_the_scene_when_a_deadline_is_due() -> TestResult {
    let mut both = Both::open()?;
    both.reserve(4, true)?;
    both.deploy("soon", -1.0, 6, true)?;
    both.deploy("later", 0.0, 20, true)?;
    both.deploy("also soon", 1.0, 6, true)?;
    both.deploy("persistent", 2.0, 0, true)?;
    let scene = both.native.component().get_buoys();
    let live_scene = both.live_scene()?;
    both.age(-1)?;
    both.age(5)?;
    assert!(Arc::ptr_eq(&scene, &both.native.component().get_buoys()));
    assert!(Arc::ptr_eq(&live_scene, &both.live_scene()?));
    both.age(1)?;
    assert_eq!(both.native.component().get_active_count(), 2);
    assert_eq!(both.native.component().get_expired(), 2);
    assert!(both.native.component().get_selected());
    both.age(i64::MAX)?;
    both.age(1)?;
    assert_eq!(both.native.component().get_clock(), i64::MAX);
    assert_eq!(both.native.component().get_expired(), 3);
    assert_eq!(both.native.component().get_active_count(), 1);
    both.deploy("deadline overflow", 1.0, 1, false)?;
    Ok(())
}

#[test]
fn invalid_requests_leave_capacity_and_clear_preserves_reserved_rows() -> TestResult {
    let mut both = Both::open()?;
    both.reserve(-1, false)?;
    both.reserve(2049, false)?;
    both.reserve(2, true)?;
    both.deploy("", 0.0, 0, false)?;
    both.deploy("invalid lifetime", 0.0, -1, false)?;
    both.deploy("invalid position", f64::INFINITY, 0, false)?;
    both.deploy("clear me", -1.0, 4, true)?;
    let first = both.native.component().get_latest();
    assert_eq!(first.ticket, 1);
    let removed = both.run("recall", &[], |ui| Some(ui.invoke_recall().into()))?;
    assert_eq!(removed, Some(1_i64.into()));
    both.age(5)?;
    assert_eq!(both.native.component().get_expired(), 0);
    both.deploy("new", 1.0, 8, true)?;
    let latest = both.native.component().get_latest();
    assert_eq!(latest.slot, first.slot);
    assert_eq!(latest.ticket, first.ticket + 1);
    both.release(first.slot, first.ticket, false)?;
    Ok(())
}

#[test]
fn spawn_batches_defer_nested_work_and_invalidate_reused_tickets() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("buoy-pool.xr"),
        "examples/beacon-relay/buoy-pool.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("SpawnBatchProbe")?;
    let mut native = buoy_pool_ui::SpawnBatchProbe::new();
    let check =
        |app: &buoy_pool_ui::SpawnBatchProbe, active, queued, clock, log: &str| -> TestResult {
            assert!(app.get_safe());
            assert_eq!(app.get_instances(), active);
            assert_eq!(live.get("instances")?, Value::Int(active));
            assert_eq!(
                (app.get_active_count(), app.get_queued(), app.get_clock()),
                (active, queued, clock)
            );
            assert_eq!(app.get_log(), log);
            for (name, value) in [
                ("active-count", Value::Int(active)),
                ("queued", Value::Int(queued)),
                ("clock", Value::Int(clock)),
                ("log", Value::String(log.to_owned())),
                ("safe", Value::Bool(true)),
            ] {
                assert_eq!(live.get(name)?, value, "{name}");
            }
            assert_eq!(live.take_error(), None);
            Ok(())
        };

    assert!(native.invoke_prepare());
    assert_eq!(live.invoke("prepare", &[])?, Some(true.into()));
    let mut log = String::from("+0:1@3 +1:2@3 +2:3@3 ");
    check(&native, 3, 2, 0, &log)?;
    native.invoke_checkpoint();
    live.invoke("checkpoint", &[])?;
    for invalid in [vec![0, 0], vec![3], vec![-1], vec![1, 2, 0, 3]] {
        assert!(!native.invoke_invalid(invalid.clone()));
        assert_eq!(
            live.invoke("invalid", &[Value::IntModel(invalid.into())])?,
            Some(false.into())
        );
        check(&native, 3, 2, 0, &log)?;
    }
    assert_eq!(native.invoke_flush(), 2);
    assert_eq!(live.invoke("flush", &[])?, Some(2.into()));
    log.push_str("Q0:1@1 Q2:3@1 ");
    check(&native, 1, 1, 0, &log)?;

    assert!(native.invoke_reuse());
    assert_eq!(live.invoke("reuse", &[])?, Some(true.into()));
    log.push_str("+2:4@2 E2:4@1 +2:5@2 R2:5@1 ");
    check(&native, 1, 1, 1, &log)?;
    assert_eq!(native.invoke_flush(), 1);
    assert_eq!(live.invoke("flush", &[])?, Some(1.into()));
    log.push_str("Q1:2@0 ");
    check(&native, 0, 0, 1, &log)?;

    assert!(native.invoke_load());
    assert_eq!(live.invoke("load", &[])?, Some(true.into()));
    log.push_str("load@2 ");
    check(&native, 3, 2, 0, &log)?;
    assert_eq!(native.invoke_clear(), 3);
    assert_eq!(live.invoke("clear", &[])?, Some(3.into()));
    log.push_str("C0:6@0 C1:7@0 C2:8@0 ");
    assert_eq!(native.invoke_flush(), 0);
    assert_eq!(live.invoke("flush", &[])?, Some(0.into()));
    check(&native, 0, 0, 0, &log)
}

#[test]
fn live_prefabs_preserve_survivors_and_drop_retired_or_restored_keys() -> TestResult {
    let mut both = Both::open()?;
    both.reserve(8, true)?;
    let native = both.native.component().model_instances();
    let Value::RecordList(live) = both.live.component().get("instances")? else {
        return Err("missing interpreted instance model".into());
    };
    let keys = |index| (native.row_key(index), live.model().row_key(index));
    assert_eq!(keys(0), (None, None));
    both.deploy("first", -1.0, 2, true)?;
    let first = keys(0);
    both.deploy("survivor", 1.0, 0, true)?;
    let second = keys(1);
    assert!(first.0.is_some() && first.1.is_some() && second.0.is_some() && second.1.is_some());
    let survivor = both.native.component().get_latest();
    both.run(
        "tow",
        &[
            survivor.slot.into(),
            survivor.ticket.into(),
            0.0.into(),
            1.0.into(),
        ],
        |ui| {
            Some(
                ui.invoke_tow(survivor.slot, survivor.ticket, 0.0, 1.0)
                    .into(),
            )
        },
    )?;
    assert_eq!(keys(1), second);
    both.age(2)?;
    assert_eq!(keys(0), second);
    assert_eq!(keys(1), (None, None));
    assert_eq!(both.native.component().get_current_index(), 0);
    assert_eq!(both.live.component().get("current-index")?, Value::Int(0));
    both.deploy("replacement", -1.0, 0, true)?;
    assert_eq!(both.native.component().get_latest().slot, 0);
    let replacement = keys(1);
    assert_ne!(replacement.0, first.0);
    assert_ne!(replacement.1, first.1);
    both.run("save-checkpoint", &[], |ui| {
        ui.invoke_save_checkpoint();
        None
    })?;
    both.run("restore-checkpoint", &[], |ui| {
        Some(ui.invoke_restore_checkpoint().into())
    })?;
    assert_eq!(native.len(), 2);
    assert_eq!(live.model().len(), 2);
    for i in 0..2 {
        let (a, b) = keys(i);
        assert!(![first.0, second.0, replacement.0].contains(&a));
        assert!(![first.1, second.1, replacement.1].contains(&b));
    }
    assert_eq!(both.native.component().get_current_index(), 0);
    assert_eq!(both.live.component().get("current-index")?, Value::Int(0));
    both.run("recall", &[], |ui| Some(ui.invoke_recall().into()))?;
    assert_eq!(keys(0), (None, None));
    Ok(())
}
