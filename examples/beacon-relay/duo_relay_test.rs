use duo_relay_ui::DuoRelay;
use gamepad_router_probe_ui::GamepadRouterProbe;
use split_screen_probe_ui::SplitScreenProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{ComponentExt, GamepadEvent, Value, Vector3D};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Relay {
    native: DuoRelay,
    live: Instance,
}

impl Relay {
    fn load() -> TestResult<Self> {
        let name = "examples/beacon-relay/duo-relay.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("duo-relay.xr"),
            name,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, name, None)?;
        let live = program.create("DuoRelay")?;
        let mut native = DuoRelay::new();
        native.set_realtime(false);
        live.set("realtime", false.into())?;
        Ok(Self { native, live })
    }

    fn pad(&mut self, device: i64, buttons: i64, x: f64, y: f64) {
        self.deliver(GamepadEvent {
            device,
            connected: true,
            left_stick: Vector3D::new(x, y, 0.0),
            buttons,
            ..GamepadEvent::default()
        });
    }

    fn deliver(&mut self, event: GamepadEvent) {
        self.native.gamepad_changed(event);
        self.live.gamepad_changed(event);
    }

    fn advance(&mut self, seconds: f64) -> TestResult {
        self.native.invoke_advance(seconds);
        self.live.invoke("advance", &[Value::Float(seconds)])?;
        self.check()
    }

    fn check(&self) -> TestResult {
        let native = &self.native;
        for (name, expected) in [
            ("player-one", native.get_player_one().into()),
            ("player-two", native.get_player_two().into()),
            ("one-position", native.get_one_position().into()),
            ("two-position", native.get_two_position().into()),
            ("one-pulses", native.get_one_pulses().into()),
            ("two-pulses", native.get_two_pulses().into()),
            ("one-powered", native.get_one_powered().into()),
            ("two-powered", native.get_two_powered().into()),
            ("linked", native.get_linked().into()),
            ("view-split", native.get_view_split().into()),
            ("split-progress", native.get_split_progress().into()),
        ] {
            assert_eq!(self.live.get(name)?, expected, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }
}

#[test]
fn viewport_split_holds_thresholds_and_keeps_slot_input_local() -> TestResult {
    let file = "examples/beacon-relay/split-screen-probe.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("split-screen-probe.xr"),
        file,
        Default::default(),
    )?;
    let live = Program::from_module(&prepared.module)?.create("SplitScreenProbe")?;
    let viewport = Size::new(240.0, 140.0);
    let mut native = UiDriver::headless(SplitScreenProbe::new(), viewport);
    let mut interpreted = UiDriver::headless(live.clone(), viewport);

    assert_eq!(native.bounds("first").width, 200.0);
    assert_eq!(interpreted.bounds("first").width, 200.0);
    assert!(native.try_click("second").is_err());
    assert!(interpreted.try_click("second").is_err());

    let update = |native: &mut UiDriver<SplitScreenProbe>,
                  interpreted: &mut UiDriver<Instance>,
                  distance: f64,
                  seconds: f64,
                  split: bool,
                  progress: f64|
     -> TestResult {
        native.update(|probe| {
            probe.set_distance(distance);
            assert!(probe.invoke_step(seconds));
        });
        live.set("distance", distance.into())?;
        assert_eq!(live.invoke("step", &[seconds.into()])?, Some(true.into()));
        interpreted.update(|_| {});
        assert_eq!(native.component().get_split(), split);
        assert_eq!(live.get("split")?, split.into());
        assert_eq!(native.component().get_progress(), progress);
        assert_eq!(live.get("progress")?, progress.into());
        Ok(())
    };

    update(&mut native, &mut interpreted, 12.0, 0.0625, false, 0.0)?;
    update(&mut native, &mut interpreted, 9.0, 0.0625, false, 0.0)?;
    update(&mut native, &mut interpreted, 12.0, 0.1875, true, 0.25)?;
    assert_eq!(native.bounds("first").width, 173.25);
    assert_eq!(interpreted.bounds("second").width, 24.75);
    update(&mut native, &mut interpreted, 9.0, 0.1875, true, 1.0)?;
    for name in ["first", "second"] {
        assert_eq!(native.bounds(name), interpreted.bounds(name));
        assert_eq!(native.bounds(name).width, 96.0);
    }
    assert_eq!(native.bounds("second").x, 114.0);
    native.click("first");
    interpreted.click("first");
    assert_eq!(native.component().get_first_clicks(), 1);
    assert_eq!(live.get("first-clicks")?, 1_i64.into());
    assert_eq!(native.component().get_second_clicks(), 0);
    assert_eq!(live.get("second-clicks")?, 0_i64.into());
    native.click("second");
    interpreted.click("second");
    assert_eq!(native.component().get_second_clicks(), 1);
    assert_eq!(live.get("second-clicks")?, 1_i64.into());

    native.update(|probe| probe.set_stacked(true));
    live.set("stacked", true.into())?;
    interpreted.update(|_| {});
    assert_eq!(native.bounds("second"), interpreted.bounds("second"));
    assert_eq!(native.bounds("second").y, 64.0);
    assert_eq!(native.bounds("second").height, 46.0);
    update(&mut native, &mut interpreted, 7.0, 0.0625, true, 1.0)?;
    update(&mut native, &mut interpreted, 9.0, 0.0625, true, 1.0)?;
    update(&mut native, &mut interpreted, 7.0, 0.25, false, 0.5)?;
    update(&mut native, &mut interpreted, 7.0, 0.125, false, 0.0)?;
    assert_eq!(native.bounds("first").height, 100.0);
    assert_eq!(interpreted.bounds("first").height, 100.0);
    assert!(native.try_click("second").is_err());
    assert!(interpreted.try_click("second").is_err());

    native.update(|probe| probe.set_forced(true));
    live.set("forced", true.into())?;
    update(&mut native, &mut interpreted, 0.0, 0.125, true, 0.5)?;
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn players_join_on_fresh_edges_and_disconnect_without_shifting_slots() -> TestResult {
    let mut relay = Relay::load()?;
    relay.pad(7, 257, 1.0, 0.0);
    relay.advance(0.1)?;
    assert_eq!(relay.native.get_player_one(), 0);
    assert_eq!(relay.native.get_one_position().x.0, 96.0);

    relay.pad(7, 0, 0.0, 0.0);
    relay.pad(7, 257, 0.0, 0.0);
    relay.pad(9, 0, 0.0, 0.0);
    relay.pad(9, 258, 0.0, 0.0);
    relay.pad(7, 1, 1.0, 0.0);
    relay.pad(9, 2, 0.0, 1.0);
    relay.advance(0.1)?;
    assert_eq!(relay.native.get_player_one(), 7);
    assert_eq!(relay.native.get_player_two(), 9);
    assert_eq!(relay.native.get_one_pulses(), 0);
    assert_eq!(relay.native.get_two_pulses(), 0);
    assert!(relay.native.get_one_position().x.0 > 96.0);
    assert_eq!(relay.native.get_one_position().y.0, 62.0);
    assert_eq!(relay.native.get_two_position().x.0, 96.0);
    assert!(relay.native.get_two_position().y.0 > 153.0);

    relay.pad(11, 0, 0.0, 0.0);
    relay.pad(11, 257, 1.0, 0.0);
    relay.deliver(GamepadEvent::disconnected(7));
    let stopped = relay.native.get_one_position();
    let two_y = relay.native.get_two_position().y.0;
    relay.advance(0.1)?;
    assert_eq!(relay.native.get_one_position(), stopped);
    assert!(relay.native.get_two_position().y.0 > two_y);
    assert_eq!(relay.native.get_player_one(), 0);
    assert_eq!(relay.native.get_player_two(), 9);

    relay.pad(11, 257, 1.0, 0.0);
    relay.check()?;
    assert_eq!(
        relay.native.get_player_one(),
        0,
        "held menu button is not a fresh join"
    );
    relay.pad(11, 0, 0.0, 0.0);
    relay.pad(11, 256, 0.0, 0.0);
    relay.check()?;
    assert_eq!(relay.native.get_player_one(), 11);
    assert_eq!(relay.native.get_player_two(), 9);
    Ok(())
}

#[test]
fn each_players_mapping_powers_only_its_relay() -> TestResult {
    let mut relay = Relay::load()?;
    for device in [1, 2] {
        relay.pad(device, 0, 0.0, 0.0);
        relay.pad(device, 256, 0.0, 0.0);
    }
    relay.pad(1, 2, 1.0, 0.0);
    relay.advance((308.0 - 96.0) / 168.0)?;
    assert!((relay.native.get_one_position().x.0 - 308.0).abs() < 1e-9);
    assert_eq!(relay.native.get_two_position().x.0, 96.0);
    assert_eq!(relay.native.get_one_pulses(), 0);

    relay.pad(1, 1, 0.0, 0.0);
    relay.pad(1, 0, 0.0, 0.0);
    relay.advance(0.02)?;
    assert!(relay.native.get_one_powered());
    assert!(!relay.native.get_linked());

    relay.pad(2, 1, 1.0, 0.0);
    relay.advance((512.0 - 96.0) / 168.0)?;
    assert!((relay.native.get_two_position().x.0 - 512.0).abs() < 1e-9);
    assert_eq!(relay.native.get_two_pulses(), 0);
    relay.pad(2, 2, 0.0, 0.0);
    relay.pad(2, 0, 0.0, 0.0);
    relay.advance(0.02)?;
    assert!(relay.native.get_linked());
    assert_eq!(relay.native.get_one_pulses(), 1);
    assert_eq!(relay.native.get_two_pulses(), 1);
    Ok(())
}

#[test]
fn explicit_assignment_releases_the_old_slot_and_can_leave_without_unplugging() -> TestResult {
    let mut native = GamepadRouterProbe::new();
    let name = "examples/beacon-relay/gamepad-router-probe.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("gamepad-router-probe.xr"),
        name,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, name, None)?;
    let live = program.create("GamepadRouterProbe")?;
    let set = |native: &mut GamepadRouterProbe, device, player, accepted| -> TestResult {
        assert_eq!(native.invoke_assign(device, player), accepted);
        assert_eq!(
            live.invoke("assign", &[Value::Int(device), Value::Int(player)])?,
            Some(Value::Bool(accepted))
        );
        Ok(())
    };
    let send = |native: &mut GamepadRouterProbe, id, buttons| -> TestResult {
        assert!(native.invoke_attach(id, buttons));
        assert_eq!(
            live.invoke("attach", &[Value::Int(id), Value::Int(buttons)])?,
            Some(Value::Bool(true))
        );
        Ok(())
    };
    let check = |native: &GamepadRouterProbe| -> TestResult {
        for (name, expected) in [
            ("one", native.get_one().into()),
            ("two", native.get_two().into()),
            ("events", native.get_events().into()),
            ("released-slot", native.get_released_slot().into()),
            ("last-slot", native.get_last_slot().into()),
            ("last-buttons", native.get_last_buttons().into()),
            ("last-x", native.get_last_x().into()),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    };

    set(&mut native, 41, 1, false)?;
    send(&mut native, 41, 1)?;
    send(&mut native, 42, 2)?;
    set(&mut native, 41, 1, true)?;
    set(&mut native, 41, 1, true)?;
    set(&mut native, 42, 1, false)?;
    check(&native)?;
    assert_eq!(native.get_events(), 1);
    assert_eq!(native.get_one(), 41);
    assert_eq!(native.get_last_x(), 0.0);

    set(&mut native, 41, 2, true)?;
    check(&native)?;
    assert_eq!(native.get_events(), 3);
    assert_eq!(native.get_released_slot(), 1);
    assert_eq!(native.get_last_slot(), 2);
    assert_eq!(native.get_one(), 0);
    assert_eq!(native.get_two(), 41);
    send(&mut native, 41, 1)?;
    check(&native)?;
    assert_eq!(native.get_last_buttons(), 0);
    assert_eq!(native.get_last_x(), 0.75);

    assert!(native.invoke_release(2));
    assert_eq!(
        live.invoke("release", &[Value::Int(2)])?,
        Some(Value::Bool(true))
    );
    check(&native)?;
    assert_eq!(native.get_two(), 0);
    assert_eq!(native.get_released_slot(), 2);
    set(&mut native, 41, 1, true)?;
    send(&mut native, 41, 0)?;
    send(&mut native, 41, 1)?;
    check(&native)?;
    assert_eq!(native.get_last_slot(), 1);
    assert_eq!(native.get_last_buttons(), 1);
    Ok(())
}
