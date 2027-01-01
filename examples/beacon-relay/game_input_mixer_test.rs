use input_mixer_probe_ui::InputMixerProbe;
use input_relay_ui::InputRelay;
use xrack_interpreter::{Instance, Program};
use xrack_renderer_wgpu::preview::{GamepadInput, PreviewScene};
use xrack_runtime::{Component, ComponentExt, GamepadEvent, Value, Vector3D};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn preview_gamepad_batch_routes_to_generated_and_interpreted_windows() -> TestResult {
    let mut native = InputRelay::new();
    let live = interpret(
        include_str!("input-relay.xr"),
        "input-relay.xr",
        "InputRelay",
    )?;
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    let weak = native.as_weak();
    let mut native_preview = PreviewScene::new(Box::new(native));
    let mut native = weak
        .upgrade()
        .ok_or("preview lost its generated component")?;
    let mut live_preview = PreviewScene::new(Box::new(live.clone()));
    let sample = |buttons| {
        serde_json::json!({
            "device": 1, "connected": true, "buttons": buttons,
            "left": [1, 0], "right": [0, 0], "triggers": [0.0, 0.5]
        })
    };
    let feed = |preview: &mut PreviewScene, samples| -> TestResult<bool> {
        Ok(
            preview.gamepad_input(GamepadInput::decode(serde_json::json!({
                "reset": false, "samples": samples,
            }))?),
        )
    };
    for preview in [&mut native_preview, &mut live_preview] {
        assert!(preview.accepts_gamepad());
        assert!(feed(preview, vec![sample(1), sample(0)])?);
        assert!(!feed(preview, vec![sample(0)])?);
    }
    native.invoke_advance(1.0 / 60.0);
    live.invoke("advance", &[Value::Float(1.0 / 60.0)])?;
    assert_eq!(native.get_pulses(), 1);
    assert_eq!(live.get("pulses")?, Value::Int(1));
    assert_eq!(live.get("position")?, native.get_position().into());

    for preview in [&mut native_preview, &mut live_preview] {
        assert!(feed(preview, vec![sample(1)])?);
    }
    native.invoke_advance(1.0 / 60.0);
    live.invoke("advance", &[Value::Float(1.0 / 60.0)])?;
    for preview in [&mut native_preview, &mut live_preview] {
        preview.set_window_active(false);
        assert!(!preview.accepts_gamepad());
        assert!(!feed(preview, vec![sample(1)])?);
    }
    native.invoke_advance(1.0 / 60.0);
    live.invoke("advance", &[Value::Float(1.0 / 60.0)])?;
    assert_eq!(native.get_held(), 0);
    assert_eq!(native.get_released(), 1);
    assert_eq!(live.get("held")?, Value::Int(0));
    assert_eq!(live.get("released")?, Value::Int(1));
    assert_eq!(live.get("trigger")?, Value::Float(0.0));
    Ok(())
}

const ZERO: Vector3D = Vector3D::new(0.0, 0.0, 0.0);

fn interpret(source: &str, file: &str, name: &str) -> TestResult<Instance> {
    let filename = format!("examples/beacon-relay/{file}");
    let preview = xrack_compiler::prepare_preview(source, &filename, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, &filename, None)?;
    Ok(program.create(name)?)
}

fn probe() -> TestResult<(InputMixerProbe, Instance)> {
    Ok((
        InputMixerProbe::new(),
        interpret(
            include_str!("input-mixer-probe.xr"),
            "input-mixer-probe.xr",
            "InputMixerProbe",
        )?,
    ))
}

#[test]
fn a_loaded_profile_reprojects_live_axes_and_rejects_invalid_payloads() -> TestResult {
    let (mut native, live) = probe()?;
    let high = (1_i64 << 62).to_string();
    let profile = |movement: &str, dead_zone: &str, dpad: &str| {
        [
            "gamepad-profile-1",
            movement,
            dead_zone,
            dpad,
            "1",
            "1",
            &high,
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>()
    };
    let load = |native: &mut InputMixerProbe, tokens: Vec<String>, expected| -> TestResult {
        assert_eq!(native.invoke_load_pad_profile(tokens.clone()), expected);
        assert_eq!(
            live.invoke("load-pad-profile", &[Value::StringList(tokens)])?,
            Some(Value::Bool(expected))
        );
        Ok(())
    };
    let baseline = profile("xy", "0", "1");
    load(&mut native, baseline.clone(), true)?;
    let left = Vector3D::new(0.2, 0.6, 0.0);
    let right = Vector3D::new(0.0, 0.6, 0.0);
    assert!(native.invoke_feed_pad(1, true, 1 | 8192, left, right));
    assert_eq!(
        live.invoke(
            "feed-pad",
            &[
                1.into(),
                true.into(),
                8193.into(),
                left.into(),
                right.into()
            ]
        )?,
        Some(Value::Bool(true))
    );
    frame(&mut native, &live, [1_i64 << 62, 1_i64 << 62, 0])?;
    assert_eq!(native.get_movement(), left);

    let invalid = |index: usize, value: &str| {
        let mut tokens = baseline.clone();
        tokens[index] = value.into();
        tokens
    };
    for tokens in [
        invalid(0, "gamepad-profile-2"),
        invalid(1, "unknown-plane"),
        invalid(2, "NaN"),
        invalid(2, "1.0"),
        invalid(3, "2"),
        invalid(4, "9223372036854775807"),
        invalid(5, "3"),
        invalid(6, "4611686018427387905"),
        baseline[..6].to_vec(),
    ] {
        load(&mut native, tokens, false)?;
        assert_eq!(native.invoke_save_pad_profile(), baseline);
        assert_eq!(
            live.invoke("save-pad-profile", &[])?,
            Some(Value::StringList(baseline.clone()))
        );
    }
    frame(&mut native, &live, [1_i64 << 62, 0, 0])?;

    let updated = profile("horizontal", "0.4", "0");
    load(&mut native, updated.clone(), true)?;
    frame(&mut native, &live, [1_i64 << 62, 0, 0])?;
    assert_eq!(native.get_movement(), ZERO);
    assert!((native.get_look().y - (0.6 - 0.4) / (1.0 - 0.4)).abs() < 1e-12);
    assert_eq!(native.invoke_save_pad_profile(), updated);
    assert_eq!(
        live.invoke("save-pad-profile", &[])?,
        Some(Value::StringList(updated))
    );
    Ok(())
}

#[test]
fn capture_ignores_held_buttons_rejects_conflicts_and_preserves_other_actions() -> TestResult {
    let (mut native, live) = probe()?;
    let profile: Vec<String> = [
        "gamepad-profile-1",
        "xz",
        "0.18",
        "1",
        "2",
        "1",
        "1",
        "2",
        "2",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert!(native.invoke_load_pad_profile(profile.clone()));
    assert_eq!(
        live.invoke("load-pad-profile", &[Value::StringList(profile.clone())])?,
        Some(Value::Bool(true))
    );
    let direction = Vector3D::new(0.8, 0.0, 0.0);
    let pad = |native: &mut InputMixerProbe, device, connected, buttons| -> TestResult {
        assert!(native.invoke_feed_pad(device, connected, buttons, direction, direction));
        assert_eq!(
            live.invoke(
                "feed-pad",
                &[
                    device.into(),
                    connected.into(),
                    buttons.into(),
                    direction.into(),
                    direction.into()
                ]
            )?,
            Some(Value::Bool(true))
        );
        Ok(())
    };
    let begin = |native: &mut InputMixerProbe| -> TestResult {
        assert!(native.invoke_begin_binding(1));
        assert_eq!(
            live.invoke("begin-binding", &[1.into()])?,
            Some(Value::Bool(true))
        );
        Ok(())
    };
    let state = |native: &InputMixerProbe, action, conflict, button, device| -> TestResult {
        for (name, actual, expected) in [
            ("rebind-action", native.get_rebind_action(), action),
            (
                "conflicting-button",
                native.get_conflicting_button(),
                conflict,
            ),
            ("rebound-button", native.get_rebound_button(), button),
            ("rebound-device", native.get_rebound_device(), device),
        ] {
            assert_eq!(actual, expected, "{name}");
            assert_eq!(live.get(name)?, Value::Int(expected), "{name}");
        }
        Ok(())
    };

    pad(&mut native, 1, true, 1)?;
    frame(&mut native, &live, [1, 1, 0])?;
    begin(&mut native)?;
    frame(&mut native, &live, [0, 0, 1])?;
    assert_eq!(native.get_movement(), ZERO);
    assert_eq!(native.get_look(), ZERO);
    pad(&mut native, 1, true, 1)?;
    state(&native, 1, 0, 0, 0)?;
    pad(&mut native, 1, true, 3)?;
    state(&native, 1, 2, 0, 0)?;
    assert_eq!(native.invoke_save_pad_profile(), profile);
    frame(&mut native, &live, [0, 0, 0])?;

    pad(&mut native, 1, false, 0)?;
    pad(&mut native, 2, true, 4)?;
    state(&native, 1, 2, 0, 0)?;
    pad(&mut native, 2, true, 0)?;
    pad(&mut native, 2, true, 4)?;
    state(&native, 0, 0, 4, 2)?;
    assert_eq!(native.get_rebound_action(), 1);
    assert_eq!(live.get("rebound-action")?, Value::Int(1));
    frame(&mut native, &live, [0, 0, 0])?;
    assert!(native.get_movement().x > 0.5);

    pad(&mut native, 2, true, 0)?;
    pad(&mut native, 2, true, 4)?;
    frame(&mut native, &live, [1, 1, 0])?;
    pad(&mut native, 2, true, 0)?;
    pad(&mut native, 2, true, 2)?;
    frame(&mut native, &live, [2, 2, 1])?;

    begin(&mut native)?;
    native.invoke_cancel_binding();
    live.invoke("cancel-binding", &[])?;
    state(&native, 0, 0, 4, 2)?;
    pad(&mut native, 2, true, 2)?;
    frame(&mut native, &live, [0, 0, 2])?;
    pad(&mut native, 2, true, 0)?;
    pad(&mut native, 2, true, 2)?;
    frame(&mut native, &live, [2, 2, 0])
}

#[test]
fn input_profile_can_be_restored_in_another_process() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("pad.json");
    let mut native = InputRelay::new();
    let output = path.clone();
    native
        .on_store_input_profile(move |tokens| checkpoint_storage::write(&output, &tokens).is_ok());
    native.invoke_toggle_pulse_rebind();
    native.invoke_simulated_pad(true);
    let tokens = checkpoint_storage::read(&path)?;
    assert_eq!(
        tokens,
        ["gamepad-profile-1", "xz", "0.18", "1", "1", "2", "1"]
    );
    for backend in ["aot", "interpreter"] {
        let output = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "game_input_mixer_test::input_profile_process_worker",
            ])
            .env("XRACK_TEST_INPUT_PROFILE", &path)
            .env("XRACK_TEST_INPUT_BACKEND", backend)
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
    Ok(())
}

#[test]
fn input_profile_process_worker() -> TestResult {
    let Some(path) = std::env::var_os("XRACK_TEST_INPUT_PROFILE") else {
        return Ok(());
    };
    let tokens = checkpoint_storage::read(std::path::Path::new(&path))?;
    let press = GamepadEvent {
        device: 1,
        connected: true,
        buttons: 1,
        ..GamepadEvent::default()
    };
    if std::env::var("XRACK_TEST_INPUT_BACKEND")? == "aot" {
        let mut relay = InputRelay::new();
        relay.set_realtime(false);
        assert!(relay.invoke_load_input_profile(tokens.clone()));
        assert!(relay.get_pulse_on_east());
        relay.gamepad_changed(press);
        relay.invoke_advance(1.0 / 60.0);
        assert_eq!(relay.get_pulses(), 0);
        relay.gamepad_changed(GamepadEvent {
            buttons: 2,
            ..press
        });
        relay.invoke_advance(1.0 / 60.0);
        assert_eq!(relay.get_pulses(), 1);
        assert_eq!(relay.invoke_save_input_profile(), tokens);
    } else {
        let mut relay = interpret(
            include_str!("input-relay.xr"),
            "input-relay.xr",
            "InputRelay",
        )?;
        relay.set("realtime", false.into())?;
        assert_eq!(
            relay.invoke("load-input-profile", &[Value::StringList(tokens.clone())])?,
            Some(Value::Bool(true))
        );
        assert_eq!(relay.get("pulse-on-east")?, Value::Bool(true));
        relay.gamepad_changed(press);
        relay.invoke("advance", &[Value::Float(1.0 / 60.0)])?;
        assert_eq!(relay.get("pulses")?, Value::Int(0));
        relay.gamepad_changed(GamepadEvent {
            buttons: 2,
            ..press
        });
        relay.invoke("advance", &[Value::Float(1.0 / 60.0)])?;
        assert_eq!(relay.get("pulses")?, Value::Int(1));
        assert_eq!(
            relay.invoke("save-input-profile", &[])?,
            Some(Value::StringList(tokens))
        );
    }
    Ok(())
}

#[test]
fn mapped_pad_aliases_release_and_rearm_without_phantom_presses() -> TestResult {
    let (mut native, live) = probe()?;
    let high = 1_i64 << 62;
    let configure = |native: &mut InputMixerProbe, first, second, action, accepted| -> TestResult {
        assert_eq!(native.invoke_configure(first, second, action), accepted);
        assert_eq!(
            live.invoke("configure", &[first.into(), second.into(), action.into()])?,
            Some(Value::Bool(accepted))
        );
        Ok(())
    };
    let pad = |native: &mut InputMixerProbe, device, connected, buttons| -> TestResult {
        let look = Vector3D::new(0.0, 0.8, 0.0);
        assert!(native.invoke_feed_pad(device, connected, buttons, ZERO, look));
        assert_eq!(
            live.invoke(
                "feed-pad",
                &[
                    device.into(),
                    connected.into(),
                    buttons.into(),
                    ZERO.into(),
                    look.into()
                ]
            )?,
            Some(Value::Bool(true))
        );
        Ok(())
    };
    configure(&mut native, 1, 2, high, true)?;
    pad(&mut native, 1, true, 1 | 8192 | 1024)?;
    frame(&mut native, &live, [high, high, 0])?;
    let movement = native.get_movement();
    assert!((movement.x - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
    assert!((movement.z + std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
    assert_eq!(native.get_movement_source(), "gamepad 1");
    let look = native.get_look();
    assert_eq!((look.x, look.z), (0.0, 0.0));
    assert!((look.y - (0.8 - 0.18) / (1.0 - 0.18)).abs() < 1e-12);

    pad(&mut native, 1, true, 3)?;
    frame(&mut native, &live, [high, 0, 0])?;
    pad(&mut native, 1, true, 2 | 8192)?;
    frame(&mut native, &live, [high, 0, 0])?;
    configure(&mut native, 1, 2, high + 1, false)?;
    configure(&mut native, 3, 2, 1, false)?;
    configure(&mut native, 1, 2, high, true)?;
    frame(&mut native, &live, [high, 0, 0])?;

    configure(&mut native, 2, 4, 1, true)?;
    frame(&mut native, &live, [0, 0, high])?;
    assert_eq!(native.get_movement(), Vector3D::new(1.0, 0.0, 0.0));
    pad(&mut native, 1, true, 2)?;
    frame(&mut native, &live, [0, 0, 0])?;
    pad(&mut native, 1, true, 2 | 4)?;
    frame(&mut native, &live, [1, 1, 0])?;
    pad(&mut native, 1, true, 2)?;
    frame(&mut native, &live, [0, 0, 1])?;
    pad(&mut native, 1, true, 0)?;
    pad(&mut native, 1, true, 2)?;
    pad(&mut native, 2, true, 2)?;
    frame(&mut native, &live, [1, 1, 0])?;
    pad(&mut native, 1, false, 0)?;
    frame(&mut native, &live, [1, 0, 0])?;
    pad(&mut native, 2, false, 0)?;
    frame(&mut native, &live, [0, 0, 1])?;

    feed(&mut native, &live, "keys", [ZERO; 2], 0.0, [1, 0, 0], true)?;
    pad(&mut native, 1, true, 2)?;
    frame(&mut native, &live, [1, 1, 0])?;
    configure(&mut native, 1, 4, 1, true)?;
    frame(&mut native, &live, [1, 0, 0])?;
    assert!(native.invoke_disconnect("keys".into()));
    live.invoke("disconnect", &["keys".to_owned().into()])?;
    frame(&mut native, &live, [0, 0, 1])
}

fn feed(
    native: &mut InputMixerProbe,
    live: &Instance,
    id: &str,
    axes: [Vector3D; 2],
    dead_zone: f64,
    masks: [i64; 3],
    accepted: bool,
) -> TestResult {
    let [movement, look] = axes;
    let [held, pressed, released] = masks;
    assert_eq!(
        native.invoke_feed(
            id.into(),
            movement,
            look,
            dead_zone,
            held,
            pressed,
            released
        ),
        accepted
    );
    assert_eq!(
        live.invoke(
            "feed",
            &[
                id.to_owned().into(),
                movement.into(),
                look.into(),
                dead_zone.into(),
                held.into(),
                pressed.into(),
                released.into()
            ]
        )?,
        Some(Value::Bool(accepted))
    );
    Ok(())
}

fn frame(native: &mut InputMixerProbe, live: &Instance, masks: [i64; 3]) -> TestResult {
    native.invoke_consume();
    live.invoke("consume", &[])?;
    assert_eq!(
        [
            native.get_held(),
            native.get_pressed(),
            native.get_released()
        ],
        masks
    );
    for (name, value) in [
        ("held", masks[0].into()),
        ("pressed", masks[1].into()),
        ("released", masks[2].into()),
        ("movement", Value::Vector3D(native.get_movement())),
        ("look", Value::Vector3D(native.get_look())),
        (
            "movement-source",
            Value::String(native.get_movement_source().into()),
        ),
        (
            "look-source",
            Value::String(native.get_look_source().into()),
        ),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn an_action_releases_only_after_its_last_source_and_preserves_short_taps() -> TestResult {
    let (mut native, live) = probe()?;
    let high = 1_i64 << 62;
    let both = high + 1;
    feed(
        &mut native,
        &live,
        "keys",
        [ZERO; 2],
        0.0,
        [both, 0, 0],
        true,
    )?;
    frame(&mut native, &live, [both, both, 0])?;
    feed(&mut native, &live, "pad", [ZERO; 2], 0.2, [1, 1, 0], true)?;
    feed(&mut native, &live, "touch", [ZERO; 2], 0.0, [0, 1, 1], true)?;
    frame(&mut native, &live, [both, 0, 0])?;

    feed(
        &mut native,
        &live,
        "keys",
        [ZERO; 2],
        0.0,
        [0, 0, both],
        true,
    )?;
    frame(&mut native, &live, [1, 0, high])?;
    assert!(native.invoke_disconnect("pad".into()));
    assert_eq!(
        live.invoke("disconnect", &["pad".to_owned().into()])?,
        Some(Value::Bool(true))
    );
    frame(&mut native, &live, [0, 0, 1])?;
    feed(&mut native, &live, "touch", [ZERO; 2], 0.0, [0, 1, 1], true)?;
    assert!(!native.invoke_disconnect("unpaired".into()));
    assert_eq!(
        live.invoke("disconnect", &["unpaired".to_owned().into()])?,
        Some(Value::Bool(false))
    );
    frame(&mut native, &live, [0, 1, 1])?;
    frame(&mut native, &live, [0, 0, 0])
}

#[test]
fn axes_choose_the_strongest_source_per_channel_and_disconnect_falls_back() -> TestResult {
    let (mut native, live) = probe()?;
    let keyboard = Vector3D::new(0.3, 0.0, 0.0);
    let look = Vector3D::new(0.0, 0.5, 0.0);
    feed(
        &mut native,
        &live,
        "keys",
        [keyboard, look],
        0.0,
        [0; 3],
        true,
    )?;
    feed(
        &mut native,
        &live,
        "pad",
        [Vector3D::new(0.0, 0.0, 0.6), ZERO],
        0.2,
        [0; 3],
        true,
    )?;
    feed(
        &mut native,
        &live,
        "pad",
        [Vector3D::new(f64::NAN, 0.0, 0.0), ZERO],
        0.2,
        [0; 3],
        false,
    )?;
    frame(&mut native, &live, [0; 3])?;
    assert_eq!(native.get_movement_source(), "pad");
    assert!((native.get_movement().z - 0.5).abs() < 1e-12);
    assert_eq!(native.get_look_source(), "keys");
    assert_eq!(native.get_look(), look);

    assert!(native.invoke_disconnect("pad".into()));
    live.invoke("disconnect", &["pad".to_owned().into()])?;
    frame(&mut native, &live, [0; 3])?;
    assert_eq!(native.get_movement(), keyboard);
    feed(
        &mut native,
        &live,
        "pad",
        [Vector3D::new(1.0, 0.0, 1.0), ZERO],
        0.15,
        [0; 3],
        true,
    )?;
    frame(&mut native, &live, [0; 3])?;
    let unit = native.get_movement();
    assert!((unit.x.hypot(unit.z) - 1.0).abs() < 1e-12);
    Ok(())
}

fn drive<C: Component>(component: C, advance: impl Fn(&mut C, f64)) -> UiDriver<C> {
    let mut ui = UiDriver::headless(component, Size::new(596.0, 405.0));
    ui.click("record-button");
    ui.click("pad-button");
    ui.click("tap-button");
    for _ in 0..24 {
        ui.update(|app| advance(app, 1.0 / 60.0));
    }
    assert_eq!(ui.node("pulse-count").text("text"), Some("Pulses   1"));
    ui.click("replay-button");
    for _ in 0..24 {
        ui.update(|app| advance(app, 1.0 / 60.0));
    }
    assert_eq!(ui.node("pulse-count").text("text"), Some("Pulses   1"));
    assert_eq!(ui.node("status").text("text"), Some("Replay finished"));
    ui
}

#[test]
fn mixed_input_can_be_recorded_and_replayed_with_the_same_motion_and_pulse() -> TestResult {
    let mut native = InputRelay::new();
    let live = interpret(
        include_str!("input-relay.xr"),
        "input-relay.xr",
        "InputRelay",
    )?;
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    let aot = drive(native, InputRelay::invoke_advance);
    let interpreter = drive(live, |app, step| {
        app.invoke("advance", &[step.into()]).unwrap();
    });
    assert_eq!(aot.component().get_recorded_ticks(), 24);
    assert_eq!(aot.component().get_pulses(), 1);
    assert!(aot.component().get_position().x.0 > 140.0);
    assert_eq!(
        interpreter.component().get("position")?,
        Value::Point2D(aot.component().get_position())
    );
    assert_eq!(
        interpreter.component().get("recorded-ticks")?,
        Value::Int(24)
    );
    Ok(())
}

#[test]
fn live_remap_button_changes_the_physical_pulse_in_both_backends() -> TestResult {
    fn run<C: Component>(component: C, advance: impl Fn(&mut C)) {
        let mut ui = UiDriver::headless(component, Size::new(596.0, 405.0));
        let pad = GamepadEvent {
            device: 1,
            connected: true,
            buttons: 3,
            ..GamepadEvent::default()
        };
        ui.update(|game| {
            game.gamepad_changed(pad);
            advance(game);
        });
        assert_eq!(ui.node("pulse-count").text("text"), Some("Pulses   1"));
        ui.click("remap-button");
        assert_eq!(ui.node("remap-button").text("text"), Some("Cancel binding"));
        ui.update(|game| {
            game.gamepad_changed(GamepadEvent { buttons: 2, ..pad });
            advance(game);
        });
        assert_eq!(ui.node("pulse-count").text("text"), Some("Pulses   1"));
        ui.update(|game| {
            game.gamepad_changed(GamepadEvent { buttons: 0, ..pad });
            game.gamepad_changed(GamepadEvent { buttons: 2, ..pad });
            advance(game);
        });
        assert_eq!(
            ui.node("remap-button").text("text"),
            Some("Pulse: East button")
        );
        assert_eq!(ui.node("pulse-count").text("text"), Some("Pulses   1"));
        ui.update(|game| {
            game.gamepad_changed(GamepadEvent { buttons: 0, ..pad });
            game.gamepad_changed(GamepadEvent { buttons: 2, ..pad });
            advance(game);
        });
        assert_eq!(ui.node("pulse-count").text("text"), Some("Pulses   2"));
    }

    let mut native = InputRelay::new();
    native.set_realtime(false);
    run(native, |game| game.invoke_advance(1.0 / 60.0));
    let live = interpret(
        include_str!("input-relay.xr"),
        "input-relay.xr",
        "InputRelay",
    )?;
    live.set("realtime", false.into())?;
    run(live, |game| {
        game.invoke("advance", &[Value::Float(1.0 / 60.0)]).unwrap();
    });
    Ok(())
}

#[test]
fn a_restored_pulse_setting_is_used_by_the_reloaded_mapper() -> TestResult {
    let relay = || {
        interpret(
            include_str!("input-relay.xr"),
            "input-relay.xr",
            "InputRelay",
        )
    };
    let previous = relay()?;
    previous.set("realtime", false.into())?;
    previous.invoke("toggle-pulse-rebind", &[])?;
    previous.invoke("simulated-pad", &[true.into()])?;
    let mut live = relay()?;
    live.restore_preview_state(&previous)?;
    assert_eq!(live.get("pulse-on-east")?, Value::Bool(true));
    let pad = GamepadEvent {
        device: 1,
        connected: true,
        buttons: 1,
        ..GamepadEvent::default()
    };
    live.gamepad_changed(pad);
    live.invoke("advance", &[Value::Float(1.0 / 60.0)])?;
    assert_eq!(live.get("pulses")?, Value::Int(0));
    live.gamepad_changed(GamepadEvent { buttons: 2, ..pad });
    live.invoke("advance", &[Value::Float(1.0 / 60.0)])?;
    assert_eq!(live.get("pulses")?, Value::Int(1));
    Ok(())
}

#[test]
fn native_window_gamepad_snapshots_mix_record_and_replay_in_both_backends() -> TestResult {
    let mut native = InputRelay::new();
    let mut live = interpret(
        include_str!("input-relay.xr"),
        "input-relay.xr",
        "InputRelay",
    )?;
    assert!(native.accepts_gamepad());
    assert!(live.accepts_gamepad());
    assert!(!InputMixerProbe::new().accepts_gamepad());
    assert!(!native.dispatch("root", "gamepad-changed"));
    assert!(!live.dispatch("root", "gamepad-changed"));
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    native.invoke_begin_recording();
    live.invoke("begin-recording", &[])?;
    let press = GamepadEvent {
        device: 3,
        connected: true,
        left_stick: Vector3D::new(0.65, 0.2, 0.0),
        right_stick: Vector3D::new(0.0, 0.8, 0.0),
        buttons: 1,
        right_trigger: 0.75,
        ..GamepadEvent::default()
    };
    let mut step = |events: &[GamepadEvent], masks: [i64; 3]| -> TestResult {
        for &event in events {
            native.gamepad_changed(event);
            live.gamepad_changed(event);
        }
        native.invoke_advance(1.0 / 60.0);
        live.invoke("advance", &[Value::Float(1.0 / 60.0)])?;
        if let Some(event) = events.last() {
            assert_eq!(native.get_trigger(), event.right_trigger);
        }
        let [held, pressed, released] = masks;
        for (property, expected) in [
            ("position", native.get_position().into()),
            ("source", native.get_source().into()),
            ("held", held.into()),
            ("pressed", pressed.into()),
            ("released", released.into()),
            ("trigger", native.get_trigger().into()),
        ] {
            assert_eq!(live.get(property)?, expected, "{property}");
        }
        assert_eq!(
            [
                native.get_held(),
                native.get_pressed(),
                native.get_released()
            ],
            masks
        );
        assert_eq!(live.take_error(), None);
        Ok(())
    };
    step(
        &[
            press,
            GamepadEvent {
                buttons: 0,
                ..press
            },
        ],
        [0, 1, 1],
    )?;
    step(&[press, GamepadEvent { device: 4, ..press }], [1, 1, 0])?;
    step(&[GamepadEvent::disconnected(3)], [1, 0, 0])?;
    step(&[GamepadEvent::disconnected(4)], [0, 0, 1])?;
    assert_eq!(native.get_source(), "");
    assert_eq!(native.get_pulses(), 2);
    let recorded = native.get_position();
    assert!(recorded.x.0 > 100.0 && recorded.y.0 > 90.0);
    native.invoke_play_recording();
    live.invoke("play-recording", &[])?;
    for _ in 0..4 {
        native.invoke_advance(1.0 / 60.0);
        live.invoke("advance", &[Value::Float(1.0 / 60.0)])?;
    }
    assert_eq!(native.get_position(), recorded);
    assert_eq!(live.get("position")?, recorded.into());
    assert_eq!(native.get_pulses(), 2);
    assert_eq!(live.get("pulses")?, Value::Int(2));
    Ok(())
}
