use fade_relay_ui::FadeRelay;
use std::{path::PathBuf, process::Command};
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
        let size = Size::new(710.0, 449.0);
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
            ("entrance", native.get_entrance().into()),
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
            ("saved-ready", native.get_saved_ready().into()),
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

    fn finish(&mut self) -> TestResult {
        self.tick(1.0)?;
        self.construct()?;
        self.tick(1.0)
    }

    fn travel(&mut self, room: &str) -> TestResult {
        assert!(self.go(room)? > 0);
        self.finish()?;
        assert_eq!(self.native.component().get_room(), room);
        Ok(())
    }

    fn save(&mut self) -> TestResult<Vec<String>> {
        let mut saved = Vec::new();
        self.native.update(|ui| saved = ui.invoke_save_state());
        assert!(!saved.is_empty());
        assert_eq!(
            self.live.component().invoke("save-state", &[])?,
            Some(Value::StringList(saved.clone()))
        );
        Ok(saved)
    }

    fn load(&mut self, tokens: Vec<String>) -> TestResult<i64> {
        let mut ticket = 0;
        self.native
            .update(|ui| ticket = ui.invoke_load_state(tokens.clone()));
        let mut result = None;
        self.live
            .update(|ui| result = Some(ui.invoke("load-state", &[Value::StringList(tokens)])));
        assert_eq!(result.ok_or("missing load result")??, Some(ticket.into()));
        self.check()?;
        Ok(ticket)
    }

    fn reject_arrival(&mut self, reject: bool) -> TestResult {
        self.native.update(|ui| ui.set_reject_arrival(reject));
        let mut result = None;
        self.live
            .update(|ui| result = Some(ui.set("reject-arrival", reject.into())));
        result.ok_or("missing apply setting")??;
        self.check()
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

#[test]
fn visiting_rooms_again_rebuilds_their_loaders_and_restores_each_rooms_state() -> TestResult {
    let mut both = Both::open()?;
    both.travel("dock")?;
    both.click("charge-panel")?;
    both.click("charge-panel")?;
    both.travel("ridge")?;
    assert_eq!(both.native.component().get_entrance(), "dock bridge");
    both.click("signal-panel")?;

    both.travel("dock")?;
    assert_eq!(both.native.component().get_entrance(), "ridge stair");
    assert_eq!(both.native.component().get_docks(), 2);
    assert_eq!(both.native.component().get_dock_charge(), 2);
    both.click("charge-panel")?;
    both.travel("ridge")?;
    assert_eq!(both.native.component().get_ridges(), 2);
    assert_eq!(both.native.component().get_ridge_signal(), 1);
    both.travel("dock")?;
    assert_eq!(both.native.component().get_dock_charge(), 3);
    Ok(())
}

#[test]
fn rejected_archive_switch_preserves_live_and_cached_state_then_restores_in_place() -> TestResult {
    let mut both = Both::open()?;
    both.travel("dock")?;
    both.click("charge-panel")?;
    both.travel("ridge")?;
    both.click("signal-panel")?;
    both.click("save-button")?;
    let saved = both.save()?;
    let mut invalid = saved.clone();
    let index = invalid
        .iter()
        .position(|token| token == "dock")
        .ok_or("missing inactive room")?;
    invalid[index + 2] = "-1".into();
    assert_eq!(both.load(invalid)?, 0);

    both.click("signal-panel")?;
    both.travel("dock")?;
    both.click("charge-panel")?;
    both.reject_arrival(true)?;
    let room_ticket = both.native.component().get_room_ticket();
    let rejected = both.load(saved.clone())?;
    assert!(rejected > 0);
    both.finish()?;
    assert_eq!(both.native.component().get_room_ticket(), room_ticket);
    assert_eq!(both.native.component().get_room(), "dock");
    assert_eq!(both.native.component().get_dock_charge(), 2);
    assert_eq!(both.native.component().get_last_result(), "Scene rejected");
    both.reply("confirm", rejected, false)?;

    both.reject_arrival(false)?;
    both.travel("ridge")?;
    assert_eq!(both.native.component().get_ridge_signal(), 2);
    let mounts = both.native.component().get_ridges();
    both.click("restore-button")?;
    both.finish()?;
    assert_eq!(both.native.component().get_ridges(), mounts);
    assert_eq!(both.native.component().get_ridge_signal(), 1);
    both.travel("dock")?;
    assert_eq!(both.native.component().get_dock_charge(), 1);
    Ok(())
}

#[test]
fn room_archive_worker() -> TestResult {
    let Some(path) = std::env::var_os("XRACK_ROOM_ARCHIVE_PATH").map(PathBuf::from) else {
        return Ok(());
    };
    let mut both = Both::open()?;
    match std::env::var("XRACK_ROOM_ARCHIVE_PHASE")?.as_str() {
        "write" => {
            both.travel("dock")?;
            both.click("charge-panel")?;
            both.click("charge-panel")?;
            both.travel("ridge")?;
            both.click("signal-panel")?;
            checkpoint_storage::write(&path, &both.save()?)?;
        }
        "read" => {
            assert!(both.load(checkpoint_storage::read(&path)?)? > 0);
            both.finish()?;
            assert_eq!(both.native.component().get_room(), "ridge");
            assert_eq!(both.native.component().get_entrance(), "dock bridge");
            assert_eq!(both.native.component().get_ridge_signal(), 1);
            both.travel("dock")?;
            assert_eq!(both.native.component().get_dock_charge(), 2);
        }
        phase => return Err(format!("unknown archive worker phase {phase}").into()),
    }
    Ok(())
}

#[test]
fn room_archive_restores_active_and_inactive_rooms_in_a_fresh_process() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("rooms.json");
    let test_executable = std::env::current_exe()?;
    for phase in ["write", "read"] {
        let result = Command::new(&test_executable)
            .args(["--exact", "scene_transition_test::room_archive_worker"])
            .env("XRACK_ROOM_ARCHIVE_PATH", &path)
            .env("XRACK_ROOM_ARCHIVE_PHASE", phase)
            .output()?;
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{phase}: {}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr),
        );
    }
    Ok(())
}
