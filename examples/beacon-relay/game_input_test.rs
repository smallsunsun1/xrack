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
}

impl Driver {
    fn prepare(&mut self, app: &mut impl Component, active: bool) -> PreparedFrame {
        let size = Size::new(300.0, 90.0);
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
