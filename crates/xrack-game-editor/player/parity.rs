use player_ui::StudioPlayer;
use std::{cell::RefCell, rc::Rc};
use xrack_runtime::{Component, Value};
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(game: C, paused: impl Fn(&C) -> bool, aim: impl Fn(&C)) {
    let mut ui = UiDriver::headless(game, Size::new(390., 844.));
    assert!(!paused(ui.component()));
    ui.click("field");
    aim(ui.component());
    ui.click("pause-button");
    assert!(paused(ui.component()));
    assert!(ui.try_click("cast-button").is_err());
    let _ = ui.try_click("field");
    assert!(ui.try_click("next-button").is_err());
    ui.click("save-button");
    ui.resize(Size::new(852., 393.));
    ui.click("pause-button");
    assert!(!paused(ui.component()));
    ui.click("cast-button");
    ui.click("next-button");
    ui.click("field");
    aim(ui.component());
}

#[test]
fn touch_lifecycle_matches_interpreter() -> Result<(), Box<dyn std::error::Error>> {
    let mut native = StudioPlayer::new();
    native.set_multiple(true);
    native.set_has_skill(true);
    let entry = "crates/xrack-game-editor/player/viewport.xr";
    let preview = xrack_compiler::prepare_preview_with_ui_modules(
        &std::fs::read_to_string(entry)?,
        entry,
        Default::default(),
        None,
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?.create("StudioPlayer")?;
    live.set("multiple", Value::Bool(true))?;
    live.set("has-skill", Value::Bool(true))?;
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let output = a.clone();
    let _a = native.command().connect(move |(verb, x, z)| {
        if verb != "frame" {
            output.borrow_mut().push((verb.clone(), *x, *z));
        }
    });
    let output = b.clone();
    let _b = live.signal("command")?.connect(move |args| {
        if let [Value::String(verb), Value::Float(x), Value::Float(z)] = args.as_slice()
            && verb != "frame"
        {
            output.borrow_mut().push((verb.clone(), *x, *z));
        }
    });
    exercise(native, StudioPlayer::get_paused, |game| {
        game.as_weak()
            .upgrade()
            .unwrap()
            .invoke_move_on_map(0.6, 0.5);
    });
    exercise(
        live,
        |game| matches!(game.get("paused"), Ok(Value::Bool(true))),
        |game| {
            game.invoke("move-on-map", &[Value::Float(0.6), Value::Float(0.5)])
                .unwrap();
        },
    );
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        a.borrow().iter().map(|t| t.0.as_str()).collect::<Vec<_>>(),
        [
            "move", "move", "pause", "save", "resume", "cast", "next", "move", "move"
        ]
    );
    let events = a.borrow();
    assert!(events[1].1.abs() < 1e-6 && events[1].2 < 0.);
    assert!(events[8].1 > 0. && events[8].2.abs() < 1e-6);
    Ok(())
}
