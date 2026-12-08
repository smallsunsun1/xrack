use fade_relay_ui::FadeRelay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Both {
    native: UiDriver<FadeRelay>,
    live: UiDriver<Instance>,
}

impl Both {
    fn open() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("fade-relay.xr"),
            "examples/beacon-relay/fade-relay.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("FadeRelay")?;
        live.set("automatic", false.into())?;
        let mut native = FadeRelay::new();
        native.set_automatic(false);
        let size = Size::new(710.0, 403.0);
        Ok(Self {
            native: UiDriver::headless(native, size),
            live: UiDriver::headless(live, size),
        })
    }

    fn check(&self) -> TestResult {
        let native = self.native.component();
        let live = self.live.component();
        for (key, value) in [
            ("busy", native.get_busy().into()),
            ("opacity-level", native.get_opacity_level().into()),
            ("phase-name", Value::String(native.get_phase_name().into())),
            ("room", Value::String(native.get_room().into())),
            ("room-ticket", native.get_room_ticket().into()),
            ("load-requests", native.get_load_requests().into()),
            ("scene-commits", native.get_scene_commits().into()),
            ("transitions", native.get_transitions().into()),
            ("docks", native.get_docks().into()),
            ("ridges", native.get_ridges().into()),
            ("dock-charge", native.get_dock_charge().into()),
            ("ridge-signal", native.get_ridge_signal().into()),
            (
                "last-result",
                Value::String(native.get_last_result().into()),
            ),
            ("held-under-cover", native.get_held_under_cover().into()),
        ] {
            assert_eq!(live.get(key)?, value, "{key}");
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn go(&mut self, target: &str) -> TestResult<i64> {
        let mut ticket = 0;
        self.native
            .update(|ui| ticket = ui.invoke_go(target.into()));
        let mut outcome = None;
        self.live.update(|ui| {
            outcome = Some(ui.invoke("go", &[Value::String(target.into())]));
        });
        assert_eq!(outcome.ok_or("missing go result")??, Some(ticket.into()));
        self.check()?;
        Ok(ticket)
    }

    fn tick(&mut self, seconds: f64) -> TestResult {
        self.native.update(|ui| ui.invoke_tick(seconds));
        let mut outcome = None;
        self.live.update(|ui| {
            outcome = Some(ui.invoke("tick", &[seconds.into()]));
        });
        outcome.ok_or("missing tick result")??;
        self.check()
    }

    fn reply(&mut self, method: &str, ticket: i64, expected: bool) -> TestResult {
        self.native.update(|ui| {
            let applied = match method {
                "cancel" => ui.invoke_cancel(ticket),
                "missing" => ui.invoke_missing(ticket),
                "confirm" => ui.invoke_confirm(ticket),
                _ => panic!("unknown callback {method}"),
            };
            assert_eq!(applied, expected);
        });
        let mut outcome = None;
        self.live.update(|ui| {
            outcome = Some(ui.invoke(method, &[ticket.into()]));
        });
        assert_eq!(
            outcome.ok_or("missing callback result")??,
            Some(expected.into())
        );
        self.check()
    }

    fn click(&mut self, name: &str) -> TestResult {
        self.native.click(name);
        self.live.click(name);
        self.check()
    }

    fn construct(&mut self) -> TestResult {
        for _ in 0..12 {
            let native = self.native.finish_loader_frame();
            let live = self.live.finish_loader_frame();
            if !native && !live {
                return self.check();
            }
        }
        Err("loader work did not settle".into())
    }
}

#[test]
fn a_real_loader_commits_under_cover_and_suspends_scene_input() -> TestResult {
    let mut both = Both::open()?;
    assert!(both.go("dock")? > 0);
    both.tick(0.16)?;
    assert_eq!(both.native.component().get_opacity_level(), 0.5);
    both.tick(0.16)?;
    assert_eq!(both.native.component().get_opacity_level(), 1.0);
    assert_eq!(both.native.component().get_phase_name(), "Loading");
    assert_eq!(both.native.component().get_room(), "");
    both.construct()?;
    assert_eq!(both.native.component().get_phase_name(), "Revealing");
    assert_eq!(both.native.component().get_room(), "dock");
    assert!(both.native.try_click("charge-panel").is_err());
    assert!(both.live.try_click("charge-panel").is_err());
    both.check()?;
    assert_eq!(both.native.component().get_dock_charge(), 0);
    both.tick(1.0)?;
    both.click("charge-panel")?;
    assert_eq!(both.native.component().get_dock_charge(), 1);

    assert!(both.go("ridge")? > 0);
    both.tick(1.0)?;
    assert_eq!(both.native.component().get_room(), "dock");
    assert_eq!(both.native.component().get_ridges(), 0);
    both.construct()?;
    assert_eq!(both.native.component().get_room(), "ridge");
    assert_eq!(both.native.component().get_scene_commits(), 2);
    assert!(both.native.component().get_held_under_cover());
    both.tick(1.0)?;
    both.click("signal-panel")?;
    assert_eq!(both.native.component().get_ridge_signal(), 1);
    Ok(())
}

#[test]
fn cancel_failure_and_timeout_hold_the_instance_and_reject_stale_replies() -> TestResult {
    let mut both = Both::open()?;
    let first = both.go("dock")?;
    both.tick(1.0)?;
    both.construct()?;
    both.tick(1.0)?;
    both.click("charge-panel")?;
    let room_ticket = both.native.component().get_room_ticket();

    let cancelled = both.go("ridge")?;
    both.tick(1.0)?;
    both.reply("cancel", cancelled, true)?;
    both.construct()?;
    assert_eq!(both.native.component().get_ridges(), 0);
    both.tick(1.0)?;
    assert_eq!(both.native.component().get_last_result(), "Load cancelled");

    let failed = both.go("missing")?;
    assert_eq!(both.go("ridge")?, 0);
    both.tick(1.0)?;
    both.reply("confirm", cancelled, false)?;
    both.reply("missing", failed, true)?;
    both.tick(1.0)?;
    assert_eq!(both.native.component().get_last_result(), "Scene rejected");

    let timed_out = both.go("missing")?;
    both.tick(1.0)?;
    both.reply("confirm", first, false)?;
    both.tick(1.5)?;
    assert_eq!(both.native.component().get_phase_name(), "Revealing");
    both.reply("confirm", timed_out, false)?;
    both.tick(1.0)?;
    assert_eq!(both.native.component().get_last_result(), "Load timed out");
    assert_eq!(both.native.component().get_room_ticket(), room_ticket);
    assert_eq!(both.native.component().get_docks(), 1);
    assert_eq!(both.native.component().get_scene_commits(), 1);
    assert_eq!(both.native.component().get_transitions(), 4);
    both.click("charge-panel")?;
    assert_eq!(both.native.component().get_dock_charge(), 2);

    assert!(both.go("ridge")? > timed_out);
    both.tick(1.0)?;
    both.construct()?;
    both.tick(1.0)?;
    assert_eq!(both.native.component().get_room(), "ridge");
    assert_eq!(both.native.component().get_ridges(), 1);
    Ok(())
}
