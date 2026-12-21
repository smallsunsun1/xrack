#![cfg(test)]

use sequence_probe_ui::SequenceProbe;
use std::time::Duration;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Size;
use xrack_runtime::{Component, Value};
use xrack_testing::UiDriver;

fn interpret(source: &str, file: &str, name: &str) -> Instance {
    let path = format!("examples/layout/{file}");
    let preview = xrack_compiler::prepare_preview(source, &path, Default::default()).unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create(name)
        .unwrap()
}

struct Pair {
    aot: SequenceProbe,
    live: Instance,
}

impl Pair {
    fn new() -> Self {
        Self {
            aot: SequenceProbe::new(),
            live: interpret(
                include_str!("sequence-probe.xr"),
                "sequence-probe.xr",
                "SequenceProbe",
            ),
        }
    }

    fn check(&self) {
        let a = &self.aot;
        for (field, value) in [
            ("time", Value::Float(a.get_time())),
            ("duration", a.get_duration().into()),
            ("progress", a.get_progress().into()),
            ("spring-valid", a.get_spring_valid().into()),
            ("a", a.get_a().into()),
            ("b", a.get_b().into()),
            ("first", a.get_first().into()),
            ("middle", a.get_middle().into()),
            ("last", a.get_last().into()),
            ("events", a.get_events().into()),
            ("playing", a.get_playing().into()),
            ("paused", a.get_paused().into()),
            ("backwards", a.get_backwards().into()),
        ] {
            assert_eq!(self.live.get(field).unwrap(), value, "{field}");
        }
        let Value::Float(bounce) = self.live.get("bounce").unwrap() else {
            panic!("invalid spring value")
        };
        assert!((bounce - a.get_bounce()).abs() < 1e-10);
        assert_eq!(self.live.take_error(), None);
    }

    fn command(&mut self, name: &str, call: fn(&mut SequenceProbe) -> bool) -> bool {
        let result = call(&mut self.aot);
        assert_eq!(self.live.invoke(name, &[]).unwrap(), Some(result.into()));
        self.check();
        result
    }

    fn advance(&mut self, delta: f64) -> bool {
        let result = self.aot.invoke_advance(delta);
        assert_eq!(
            self.live.invoke("advance", &[delta.into()]).unwrap(),
            Some(result.into())
        );
        self.check();
        result
    }
}

#[test]
fn parallel_join_pause_and_stagger_use_one_clock() {
    let mut p = Pair::new();
    assert!(p.command("start", SequenceProbe::invoke_start));
    assert_eq!(p.aot.get_duration(), 2.);
    assert!(p.advance(0.25));
    assert_eq!((p.aot.get_a(), p.aot.get_b()), (1., 0.5));
    assert_eq!(p.aot.get_events(), "");
    assert!(p.advance(0.375));
    assert_eq!(p.aot.get_events(), "+join");
    assert_eq!(p.aot.get_first(), 0.);
    assert!(p.advance(0.5));
    assert_eq!(
        (p.aot.get_first(), p.aot.get_middle(), p.aot.get_last()),
        (0.75, 0.25, 0.)
    );
    assert!(p.command("pause", SequenceProbe::invoke_pause));
    assert!(!p.advance(10.));
    assert_eq!(p.aot.get_time(), 1.125);
    assert!(p.command("resume", SequenceProbe::invoke_resume));
    assert!(p.advance(10.));
    assert!(!p.advance(1.));
    assert_eq!(p.aot.get_last(), 1.);
    assert_eq!(p.aot.get_events(), "+join+dealt>");
    assert!(p.command("reverse", SequenceProbe::invoke_reverse));
    assert!(p.advance(2.));
    assert_eq!(p.aot.get_time(), 0.);
    assert_eq!(p.aot.get_events(), "+join+dealt>-dealt-join<");
}

#[test]
fn invalid_restarts_preserve_the_active_plan_and_seeking_is_silent() {
    let mut p = Pair::new();
    assert!(p.command("start", SequenceProbe::invoke_start));
    assert!(p.advance(0.25));
    p.aot.set_copies(0);
    p.live.set("copies", 0_i64.into()).unwrap();
    assert!(!p.command("start", SequenceProbe::invoke_start));
    p.aot.set_copies(5);
    p.live.set("copies", 5_i64.into()).unwrap();
    p.aot.set_duplicate(true);
    p.live.set("duplicate", true.into()).unwrap();
    assert!(!p.command("start", SequenceProbe::invoke_start));
    p.aot.set_duplicate(false);
    p.live.set("duplicate", false.into()).unwrap();
    p.aot.set_orphan(true);
    p.live.set("orphan", true.into()).unwrap();
    assert!(!p.command("start", SequenceProbe::invoke_start));
    assert_eq!((p.aot.get_time(), p.aot.get_duration()), (0.25, 2.));
    assert!(!p.advance(-1.));
    assert!(p.aot.invoke_seek(1.));
    assert_eq!(
        p.live.invoke("seek", &[1.0.into()]).unwrap(),
        Some(true.into())
    );
    p.check();
    assert_eq!(p.aot.get_events(), "");
    assert!(p.command("reverse", SequenceProbe::invoke_reverse));
    assert!(p.advance(0.5));
    assert_eq!(p.aot.get_events(), "-join");
    assert!(p.command("cancel", SequenceProbe::invoke_cancel));
    assert!(!p.command("cancel", SequenceProbe::invoke_cancel));
    assert_eq!(
        (p.aot.get_time(), p.aot.get_events()),
        (0.5, "-join!".into())
    );
    p.aot.set_orphan(false);
    p.live.set("orphan", false.into()).unwrap();
    assert!(p.command("start", SequenceProbe::invoke_start));
    assert_eq!(p.aot.get_duration(), 2.5);
    assert!(p.command("reverse", SequenceProbe::invoke_reverse));
    assert!(p.advance(0.1));
    assert!(!p.aot.get_playing());
}

#[test]
fn cancelling_from_a_cue_suppresses_pending_events_and_finish_can_restart() {
    let mut p = Pair::new();
    p.aot.set_interrupt(true);
    p.live.set("interrupt", true.into()).unwrap();
    assert!(p.command("start", SequenceProbe::invoke_start));
    assert!(p.advance(3.));
    assert_eq!(p.aot.get_events(), "+join!");
    assert!(!p.aot.get_playing());
    p.aot.set_interrupt(false);
    p.live.set("interrupt", false.into()).unwrap();
    p.aot.set_restart_on_finish(true);
    p.live.set("restart-on-finish", true.into()).unwrap();
    assert!(p.command("start", SequenceProbe::invoke_start));
    assert!(p.advance(2.));
    assert_eq!(p.aot.get_events(), "+join!+join+dealt>");
    assert!(p.aot.get_playing());
    assert_eq!(p.aot.get_time(), 0.);
    assert!(p.advance(0.2));
}

#[test]
fn spring_is_reversible_and_stop_silently_rewinds() {
    let mut p = Pair::new();
    assert!(p.command("start", SequenceProbe::invoke_start));
    assert!(p.advance(0.75));
    let peak = p.aot.get_bounce();
    assert!(peak > 1.);
    assert!(p.advance(0.25));
    assert!(p.command("reverse", SequenceProbe::invoke_reverse));
    assert!(p.advance(0.25));
    assert_eq!(p.aot.get_bounce(), peak);
    for damping in [20., 32., -1.] {
        p.aot.set_damping(damping);
        p.live.set("damping", damping.into()).unwrap();
        p.check();
        assert_eq!(p.aot.get_spring_valid(), damping > 0.);
        assert!((0.0..1.).contains(&p.aot.get_bounce()));
    }
    assert_eq!(p.aot.get_bounce(), p.aot.get_progress());
    assert!(p.command("pause", SequenceProbe::invoke_pause));
    assert!(p.command("stop", SequenceProbe::invoke_stop));
    assert!(!p.aot.get_playing() && !p.aot.get_paused() && !p.aot.get_backwards());
    assert_eq!(p.aot.get_bounce(), 0.);
    assert_eq!(p.aot.get_events(), "+join");
}

#[test]
fn frame_clock_pauses_resumes_and_cancels_the_deal() {
    fn exercise<C: Component>(app: C, time: impl Fn(&C) -> f64) {
        let mut ui = UiDriver::headless(app, Size::new(768., 444.));
        let tick = Duration::from_millis(50);
        for _ in 0..5 {
            ui.advance_frame(tick);
        }
        let first = time(ui.component());
        assert!(first > 0.);
        ui.click("pause");
        ui.advance_frame(Duration::from_secs(3));
        assert_eq!(time(ui.component()), first);
        ui.click("pause");
        ui.advance_frame(tick);
        ui.advance_frame(tick);
        let resumed = time(ui.component());
        assert!(resumed > first && resumed <= first + 0.11);
        ui.click("backwards");
        ui.advance_frame(tick);
        assert!(time(ui.component()) < resumed);
        ui.click("cancel");
        let frozen = time(ui.component());
        ui.advance_frame(tick);
        assert_eq!(time(ui.component()), frozen);
        ui.click("restart");
        assert_eq!(time(ui.component()), 0.);
    }
    exercise(deal_ui::DealDemo::new(), deal_ui::DealDemo::get_elapsed);
    exercise(
        interpret(include_str!("deal.xr"), "deal.xr", "DealDemo"),
        |app| {
            let Value::Float(time) = app.get("elapsed").unwrap() else {
                panic!("invalid time")
            };
            time
        },
    );
}
