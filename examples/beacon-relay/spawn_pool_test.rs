use std::sync::Arc;

use buoy_pool_ui::BuoyPool;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{RecordList, Value, scene3d::SceneModel};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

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
