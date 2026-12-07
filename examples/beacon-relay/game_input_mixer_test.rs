use input_mixer_probe_ui::InputMixerProbe;
use input_relay_ui::InputRelay;
use xrack_interpreter::{Instance, Program};
use xrack_renderer_wgpu::preview::{GamepadInput, PreviewScene};
use xrack_runtime::{Component, GamepadEvent, Value, Vector3D};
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
    let mut native_preview = PreviewScene::new(Box::new(native.clone()));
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
