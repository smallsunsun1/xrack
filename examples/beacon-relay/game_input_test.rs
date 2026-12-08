use control_deck_ui::ControlDeck;
use game_input_ui::GameInputProbe;
use xrack_interpreter::Program;
use xrack_layout::{FocusObservers, FrameCache, Interaction, Point, PreparedFrame, Size};
use xrack_runtime::{Component, EventResult, KeyEvent, KeyModifiers, KeyPhase, Value};
use xrack_testing::FixedText;

#[derive(Default)]
struct Driver {
    cache: FrameCache,
    focus: FocusObservers,
    input: Interaction,
    viewport: Option<Size>,
}

impl Driver {
    fn prepare(&mut self, app: &mut impl Component, active: bool) -> PreparedFrame {
        let size = self.viewport.unwrap_or(Size::new(300.0, 90.0));
        let frame = self
            .cache
            .prepare(app.render_shared(), size, &self.input, |scene| {
                xrack_layout::prepare_scene_with_input(
                    app,
                    scene,
                    size,
                    &mut FixedText,
                    &self.input,
                )
            });
        self.input.reconcile_frame(&frame, None);
        self.focus
            .publish_frame(&mut self.input, app, &frame, active);
        frame
    }

    fn focus(&mut self, app: &mut impl Component, x: f32) {
        self.focus_at(app, x, 24.0);
    }

    fn focus_at(&mut self, app: &mut impl Component, x: f32, y: f32) {
        let frame = self.prepare(app, true);
        self.input
            .pointer_move(frame.scene(), frame.layout(), Point { x, y });
        let Some(target) = self.input.hovered.clone() else {
            panic!("expected a focus target at ({x}, {y})");
        };
        self.input
            .focus_target(frame.scene(), frame.layout(), target);
        self.prepare(app, true);
    }

    fn key(
        &mut self,
        app: &mut impl Component,
        key: &str,
        pressed: bool,
        repeat: bool,
        modifiers: KeyModifiers,
    ) -> Option<EventResult> {
        let frame = self.prepare(app, true);
        let route = self.input.key_route(frame.scene(), frame.layout())?;
        let phase = if pressed {
            KeyPhase::CapturePressed
        } else {
            KeyPhase::CaptureReleased
        };
        let event = KeyEvent {
            key: key.to_owned(),
            repeat,
            modifiers,
            ..Default::default()
        };
        route.dispatch(app, frame.scene(), frame.layout(), phase, &event)
    }
}

fn verify<C: Component>(
    mut app: C,
    read: impl Fn(&C) -> (i64, bool, i64, i64),
    config: impl Fn(&mut C, bool, bool, bool),
) {
    let mut driver = Driver::default();
    driver.focus(&mut app, 45.0);
    let send = |driver: &mut Driver, app: &mut C, key, pressed| {
        driver.key(app, key, pressed, false, KeyModifiers::default())
    };
    let accept = Some(EventResult::Accept);
    assert_eq!(read(&app), (0, false, 0, 0));
    assert_eq!(send(&mut driver, &mut app, "ArrowRight", true), accept);
    assert_eq!(
        driver.key(&mut app, "ArrowRight", true, true, KeyModifiers::default()),
        accept
    );
    assert_eq!(send(&mut driver, &mut app, "D", true), accept);
    assert_eq!(send(&mut driver, &mut app, "ArrowRight", false), accept);
    assert_eq!(read(&app), (1, true, 1, 0));
    assert_eq!(send(&mut driver, &mut app, "ArrowLeft", true), accept);
    assert_eq!(read(&app), (0, true, 1, 0));
    assert_eq!(send(&mut driver, &mut app, "d", false), accept);
    assert_eq!(read(&app), (-1, false, 1, 1));
    send(&mut driver, &mut app, "ArrowLeft", false);

    // A complete tap between game updates remains visible in both counters.
    send(&mut driver, &mut app, "ArrowRight", true);
    send(&mut driver, &mut app, "ArrowRight", false);
    assert_eq!(read(&app), (0, false, 2, 2));
    let command = KeyModifiers {
        primary: true,
        ..Default::default()
    };
    assert_eq!(driver.key(&mut app, "d", true, false, command), None);
    assert_eq!(read(&app), (0, false, 2, 2));

    send(&mut driver, &mut app, "d", true);
    driver.prepare(&mut app, false);
    assert_eq!(read(&app), (0, false, 3, 3));
    assert_eq!(
        driver.key(&mut app, "d", true, true, KeyModifiers::default()),
        accept
    );
    assert_eq!(read(&app), (0, false, 3, 3));

    send(&mut driver, &mut app, "d", true);
    driver.focus(&mut app, 132.0);
    assert_eq!(read(&app), (0, false, 4, 4));
    assert_eq!(send(&mut driver, &mut app, "d", true), None);
    assert_eq!(read(&app), (0, false, 4, 4));

    driver.focus(&mut app, 45.0);
    assert_eq!(send(&mut driver, &mut app, "ArrowRight", true), accept);
    config(&mut app, true, true, true);
    driver.prepare(&mut app, true);
    assert_eq!(read(&app), (0, false, 5, 5));
    assert_eq!(send(&mut driver, &mut app, "ArrowRight", true), None);
    assert_eq!(send(&mut driver, &mut app, "ArrowUp", true), accept);
    config(&mut app, false, true, true);
    driver.prepare(&mut app, true);
    assert_eq!(read(&app), (0, false, 6, 6));
    assert_eq!(send(&mut driver, &mut app, "ArrowUp", true), None);

    config(&mut app, true, false, true);
    assert_eq!(
        send(&mut driver, &mut app, "ArrowUp", true),
        Some(EventResult::Reject)
    );
    assert_eq!(read(&app), (1, true, 7, 6));
    driver.focus(&mut app, 250.0);
    assert_eq!(read(&app), (0, false, 7, 7));

    driver.focus_at(&mut app, 45.0, 62.0);
    assert_eq!(send(&mut driver, &mut app, "d", true), accept);
    assert_eq!(read(&app), (0, false, 7, 7));
    assert_eq!(send(&mut driver, &mut app, "d", false), accept);
}

#[test]
fn focus_scoped_game_actions_are_reactive_and_match_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("game-input.xr"),
        "game-input.xr",
        Default::default(),
    )?;
    let interp = Program::from_module(&preview.module)?.create("GameInputProbe")?;
    verify(
        GameInputProbe::new(),
        |app| {
            (
                app.get_axis(),
                app.get_pressed(),
                app.get_presses(),
                app.get_releases(),
            )
        },
        |app, enabled, capture, remapped| {
            app.set_game_on(enabled);
            app.set_capture(capture);
            app.set_remapped(remapped);
        },
    );
    verify(
        interp.clone(),
        |app| {
            let int = |name| match app.get(name).unwrap() {
                Value::Int(i) => i,
                value => panic!("{name}: {value:?}"),
            };
            (
                int("axis"),
                app.get("pressed").unwrap() == Value::Bool(true),
                int("presses"),
                int("releases"),
            )
        },
        |app, enabled, capture, remapped| {
            app.set("game-on", enabled.into()).unwrap();
            app.set("capture", capture.into()).unwrap();
            app.set("remapped", remapped.into()).unwrap();
        },
    );
    assert_eq!(interp.take_error(), None);
    Ok(())
}

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn control_deck() -> TestResult<(ControlDeck, xrack_interpreter::Instance)> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("control-deck.xr"),
        "examples/beacon-relay/control-deck.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("ControlDeck")?;
    let mut native = ControlDeck::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    Ok((native, live))
}

fn on_controls(app: &mut impl Component) -> Driver {
    let mut driver = Driver {
        viewport: Some(Size::new(780.0, 478.0)),
        ..Default::default()
    };
    driver.focus_at(app, 80.0, 348.0);
    driver
}

fn compare_controls(native: &ControlDeck, live: &xrack_interpreter::Instance) -> TestResult {
    for (field, expected) in [
        ("axis", native.get_axis().into()),
        ("right-presses", native.get_right_presses().into()),
        ("right-releases", native.get_right_releases().into()),
        ("pulse-presses", native.get_pulse_presses().into()),
        ("right-key", Value::String(native.get_right_key().into())),
        ("pulse-key", Value::String(native.get_pulse_key().into())),
        ("awaiting", Value::String(native.get_awaiting().into())),
        ("conflict", Value::String(native.get_conflict().into())),
        ("pad-button", native.get_pad_button().into()),
        ("waiting-pad", native.get_waiting_pad().into()),
    ] {
        assert_eq!(live.get(field)?, expected, "{field}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn key_change(
    native: &mut ControlDeck,
    live: &xrack_interpreter::Instance,
    action: &str,
) -> TestResult {
    assert!(native.invoke_begin_key(action.into()));
    assert_eq!(
        live.invoke("begin-key", &[Value::String(action.into())])?,
        Some(true.into())
    );
    compare_controls(native, live)
}

#[test]
fn keyboard_capture_releases_held_actions_rejects_conflicts_and_does_not_play_the_bound_key()
-> TestResult {
    let (mut native, mut live) = control_deck()?;
    let mut aot_router = on_controls(&mut native);
    let mut live_router = on_controls(&mut live);
    let modifiers = KeyModifiers::default();
    let send = |native: &mut ControlDeck,
                live: &mut xrack_interpreter::Instance,
                aot: &mut Driver,
                interpreted: &mut Driver,
                key: &str,
                down: bool,
                repeat: bool|
     -> TestResult {
        assert_eq!(
            aot.key(native, key, down, repeat, modifiers),
            interpreted.key(live, key, down, repeat, modifiers)
        );
        compare_controls(native, live)
    };

    send(
        &mut native,
        &mut live,
        &mut aot_router,
        &mut live_router,
        "d",
        true,
        false,
    )?;
    assert_eq!(native.get_axis(), 1);
    key_change(&mut native, &live, "east")?;
    aot_router.prepare(&mut native, true);
    live_router.prepare(&mut live, true);
    assert_eq!(native.get_axis(), 0);
    assert_eq!(native.get_right_releases(), 1);
    send(
        &mut native,
        &mut live,
        &mut aot_router,
        &mut live_router,
        "A",
        true,
        false,
    )?;
    assert_eq!(native.get_conflict(), "west");
    assert_eq!(native.get_awaiting(), "east");
    send(
        &mut native,
        &mut live,
        &mut aot_router,
        &mut live_router,
        "Q",
        true,
        true,
    )?;
    assert_eq!(native.get_awaiting(), "east");
    send(
        &mut native,
        &mut live,
        &mut aot_router,
        &mut live_router,
        "Q",
        true,
        false,
    )?;
    assert_eq!(native.get_right_key(), "q");
    assert_eq!(native.get_awaiting(), "");
    assert_eq!(native.get_axis(), 0);
    assert_eq!(native.get_right_presses(), 1);
    send(
        &mut native,
        &mut live,
        &mut aot_router,
        &mut live_router,
        "q",
        false,
        false,
    )?;
    send(
        &mut native,
        &mut live,
        &mut aot_router,
        &mut live_router,
        "q",
        true,
        false,
    )?;
    assert_eq!(native.get_axis(), 1);
    assert_eq!(native.get_right_presses(), 2);

    key_change(&mut native, &live, "pulse")?;
    aot_router.key(&mut native, "Space", true, false, modifiers);
    live_router.key(&mut live, " ", true, false, modifiers);
    compare_controls(&native, &live)?;
    assert_eq!(native.get_pulse_key(), "Space");
    assert_eq!(native.get_pulse_presses(), 0);
    aot_router.key(&mut native, "Space", false, false, modifiers);
    live_router.key(&mut live, " ", false, false, modifiers);
    aot_router.key(&mut native, "Space", true, false, modifiers);
    live_router.key(&mut live, " ", true, false, modifiers);
    compare_controls(&native, &live)?;
    assert_eq!(native.get_pulse_presses(), 1);
    Ok(())
}

#[test]
fn combined_profile_restores_both_devices_and_rejects_invalid_sections_atomically() -> TestResult {
    let (mut native, _) = control_deck()?;
    let mut router = on_controls(&mut native);
    assert!(native.invoke_begin_key("east".into()));
    router.key(&mut native, "q", true, false, KeyModifiers::default());
    assert!(native.invoke_begin_pad());
    native.invoke_simulate_gamepad(2);
    assert_eq!(native.get_right_key(), "q");
    assert_eq!(native.get_pad_button(), 2);
    let saved = native.invoke_export_profile();
    let temporary = tempfile::tempdir()?;
    let filename = temporary.path().join("controls.json");
    native.on_store_profile(move |tokens| checkpoint_storage::write(&filename, &tokens).is_ok());
    assert!(native.invoke_save_profile());

    let filename = temporary.path().join("controls.json");
    let from_disk = checkpoint_storage::read(&filename)?;
    assert_eq!(from_disk, saved);
    let (mut restarted, live) = control_deck()?;
    let data = from_disk.clone();
    restarted.on_read_profile(move || data.clone());
    assert!(restarted.invoke_load_profile());
    assert_eq!(
        live.invoke("import-profile", &[Value::StringList(from_disk)])?,
        Some(true.into())
    );
    compare_controls(&restarted, &live)?;
    assert_eq!(restarted.get_right_key(), "q");
    assert_eq!(restarted.get_pad_button(), 2);

    let keyboard = saved
        .iter()
        .position(|token| token == "keyboard-profile-1")
        .ok_or("missing keyboard")?;
    let gamepad = saved
        .iter()
        .position(|token| token == "gamepad-profile-1")
        .ok_or("missing gamepad")?;
    let rebound = saved
        .iter()
        .position(|token| token == "q")
        .ok_or("missing remapping")?;
    let mut invalid_pad = saved.clone();
    invalid_pad[rebound] = "j".into();
    invalid_pad[gamepad] = "future-gamepad".into();
    let mut invalid_keyboard = saved.clone();
    invalid_keyboard[keyboard] = "future-keyboard".into();
    invalid_keyboard[gamepad + 5] = "4".into();
    for rejected in [invalid_pad, invalid_keyboard] {
        assert!(!restarted.invoke_import_profile(rejected.clone()));
        assert_eq!(
            live.invoke("import-profile", &[Value::StringList(rejected)])?,
            Some(false.into())
        );
        compare_controls(&restarted, &live)?;
        assert_eq!(restarted.invoke_export_profile(), saved);
    }
    assert_eq!(
        live.get("status")?,
        Value::String("Input profile rejected".into())
    );
    Ok(())
}
