use encounter_probe_ui::EncounterProbe;
use relay_watch_ui::RelayWatch;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Value};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpreted(source: &str, filename: &str, component: &str) -> TestResult<Instance> {
    let path = format!("examples/relay-outpost/{filename}");
    let preview = xrack_compiler::prepare_preview(source, &path, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(component)?)
}

fn compare<const N: usize>(instance: &Instance, values: [(&str, Value); N]) -> TestResult {
    for (name, expected) in values {
        assert_eq!(instance.get(name)?, expected, "{name}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

struct Probe {
    aot: EncounterProbe,
    live: Instance,
}

impl Probe {
    fn new() -> TestResult<Self> {
        Ok(Self {
            aot: EncounterProbe::new(),
            live: interpreted(
                include_str!("encounter-probe.xr"),
                "encounter-probe.xr",
                "EncounterProbe",
            )?,
        })
    }

    fn check(&self) -> TestResult {
        assert!(self.aot.get_committed());
        compare(
            &self.live,
            [
                ("ticket", self.aot.get_ticket().into()),
                ("alive", self.aot.get_alive().into()),
                ("pending", self.aot.get_pending().into()),
                ("cancelled", self.aot.get_cancelled().into()),
                ("committed", self.aot.get_committed().into()),
                ("phase", Value::String(self.aot.get_phase().into())),
                ("events", Value::String(self.aot.get_events().into())),
                ("id", Value::String(self.aot.get_id().into())),
            ],
        )
    }

    fn start(&mut self, accepted: bool) -> TestResult {
        assert_eq!(self.aot.invoke_start(), accepted);
        assert_eq!(self.live.invoke("start", &[])?, Some(accepted.into()));
        self.check()
    }

    fn advance(&mut self, seconds: f64) -> TestResult {
        self.aot.invoke_advance(seconds);
        self.live.invoke("advance", &[seconds.into()])?;
        self.check()
    }

    fn retire(&mut self, ticket: i64, id: &str, defeat: bool, accepted: bool) -> TestResult {
        assert_eq!(self.aot.invoke_retire(ticket, id.into(), defeat), accepted);
        assert_eq!(
            self.live.invoke(
                "retire",
                &[ticket.into(), Value::String(id.into()), defeat.into()]
            )?,
            Some(accepted.into()),
        );
        self.check()
    }
}

#[test]
fn staged_waves_survive_source_edits_and_backpressure_preserves_tied_spawn_order() -> TestResult {
    let mut probe = Probe::new()?;
    probe.aot.set_delay(f64::NAN);
    probe.live.set("delay", f64::NAN.into())?;
    probe.start(false)?;
    probe.aot.set_delay(0.25);
    probe.live.set("delay", 0.25.into())?;
    probe.aot.set_later_id("entry".into());
    probe.live.set("later-id", Value::String("entry".into()))?;
    probe.start(false)?;
    probe.aot.set_later_id("exit".into());
    probe.live.set("later-id", Value::String("exit".into()))?;
    probe.aot.set_next_time(-1.0);
    probe.live.set("next-time", (-1.0).into())?;
    probe.start(false)?;
    probe.aot.set_next_time(1.0);
    probe.live.set("next-time", 1.0.into())?;
    probe.start(true)?;
    probe.start(false)?;
    let ticket = probe.aot.get_ticket();
    assert!(ticket > 0);
    assert_eq!(probe.aot.get_phase(), "intermission");
    probe.advance(f64::INFINITY)?;
    probe.advance(0.25)?;
    let first = probe.aot.get_id();
    assert_eq!(probe.aot.get_events(), "+a");

    probe.aot.invoke_edit_input();
    probe.live.invoke("edit-input", &[])?;
    probe.advance(4.0)?;
    assert_eq!((probe.aot.get_alive(), probe.aot.get_pending()), (1, 2));
    probe.retire(ticket, &first, true, true)?;
    probe.retire(ticket, &first, true, false)?;
    assert_eq!(probe.aot.get_phase(), "spawning");
    probe.aot.set_limit(2);
    probe.live.set("limit", 2_i64.into())?;
    probe.advance(0.0)?;
    assert_eq!((probe.aot.get_alive(), probe.aot.get_pending()), (2, 0));
    assert_eq!(probe.aot.get_events(), "+a-a+b+c");
    let second = probe.aot.get_id();
    probe.retire(ticket, &second, false, true)?;
    let third = probe.aot.get_id();
    probe.retire(ticket, &third, true, true)?;
    assert_eq!(probe.aot.get_events(), "+a-a+b+c~b-c!entry");

    probe.advance(0.25)?;
    assert_eq!(probe.aot.get_phase(), "intermission");
    probe.advance(0.25)?;
    assert_eq!(probe.aot.get_phase(), "spawning");
    assert_eq!(probe.aot.get_alive(), 0);
    probe.advance(1.0)?;
    let last = probe.aot.get_id();
    probe.retire(ticket, &last, true, true)?;
    assert_eq!(probe.aot.get_phase(), "complete");
    assert_eq!(probe.aot.get_events(), "+a-a+b+c~b-c!entry+d-d!exit");
    probe.start(false)?;
    assert_eq!(probe.aot.get_phase(), "complete");
    Ok(())
}

#[test]
fn cancel_detaches_a_cleanup_snapshot_and_invalidates_tickets_and_actor_ids() -> TestResult {
    let mut probe = Probe::new()?;
    probe.start(true)?;
    probe.advance(0.25)?;
    let ticket = probe.aot.get_ticket();
    let id = probe.aot.get_id();
    assert!(probe.aot.invoke_cancel(ticket));
    assert_eq!(
        probe.live.invoke("cancel", &[ticket.into()])?,
        Some(true.into())
    );
    probe.check()?;
    assert_eq!(probe.aot.get_cancelled(), 1);
    assert_eq!(probe.aot.get_phase(), "idle");
    probe.retire(ticket, &id, true, false)?;

    probe.start(true)?;
    probe.advance(0.25)?;
    let next = probe.aot.get_ticket();
    let actor = probe.aot.get_id();
    assert!(next > ticket);
    assert_ne!(id, actor);
    probe.retire(ticket, &actor, true, false)?;
    probe.retire(next, &id, true, false)?;
    probe.retire(next, &actor, true, true)?;
    Ok(())
}

fn check_watch(aot: &RelayWatch, live: &Instance) -> TestResult {
    assert_eq!(aot.get_alive(), aot.get_scene_count());
    compare(
        live,
        [
            ("alive", aot.get_alive().into()),
            ("pending", aot.get_pending().into()),
            ("scene-count", aot.get_scene_count().into()),
            ("ticket", aot.get_ticket().into()),
            ("cleared", aot.get_cleared().into()),
            ("hits", aot.get_hits().into()),
            ("first-id", Value::String(aot.get_first_id().into())),
            ("wave", Value::String(aot.get_wave().into())),
        ],
    )
}

#[test]
fn a_3d_pick_and_2d_map_interception_remove_the_same_live_actor_from_both_views() -> TestResult {
    let mut native = RelayWatch::new();
    native.set_automatic(false);
    let viewport = Size::new(744.0, 427.0);
    let mut aot = UiDriver::headless(native, viewport);
    let live = interpreted(
        include_str!("relay-watch.xr"),
        "relay-watch.xr",
        "RelayWatch",
    )?;
    live.set("automatic", false.into())?;
    let mut live = UiDriver::headless(live, viewport);
    aot.click("launch-button");
    live.click("launch-button");
    aot.click("step-button");
    live.click("step-button");
    check_watch(aot.component(), live.component())?;
    assert_eq!(
        (aot.component().get_alive(), aot.component().get_pending()),
        (2, 1)
    );

    let target = aot.component().get_projected_first();
    aot.update(|app| {
        assert!(
            app.invoke_intercept_3d(target),
            "{target:?} picked {:?}",
            app.get_picked_id()
        )
    });
    live.update(|app| {
        assert_eq!(
            app.invoke("intercept-3d", &[target.into()]).unwrap(),
            Some(true.into())
        )
    });
    check_watch(aot.component(), live.component())?;
    assert_eq!(aot.component().get_alive(), 1);

    aot.click("step-button");
    live.click("step-button");
    assert_eq!(aot.component().get_alive(), 2);
    let map = Point2D::new(Length(226.0), Length(76.0));
    for accepted in [true, false] {
        aot.update(|app| assert_eq!(app.invoke_intercept_2d(map), accepted));
        live.update(|app| {
            assert_eq!(
                app.invoke("intercept-2d", &[map.into()]).unwrap(),
                Some(accepted.into())
            )
        });
    }
    check_watch(aot.component(), live.component())?;
    assert_eq!(
        (aot.component().get_alive(), aot.component().get_hits()),
        (1, 2)
    );
    let next = aot.component().get_projected_first();
    aot.update(|app| {
        assert!(
            app.invoke_intercept_3d(next),
            "{next:?} picked {:?}",
            app.get_picked_id()
        )
    });
    live.update(|app| {
        assert_eq!(
            app.invoke("intercept-3d", &[next.into()]).unwrap(),
            Some(true.into())
        )
    });
    check_watch(aot.component(), live.component())?;
    assert_eq!(
        (aot.component().get_alive(), aot.component().get_cleared()),
        (0, 1)
    );
    assert_eq!(aot.component().get_wave(), "deck");
    Ok(())
}
