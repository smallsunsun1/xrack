//! One live component instance through portrait, rotation and a level transition.
use app_ui::Switchyard;
use std::{path::Path, time::Duration};
use xrack_runtime::{Component, Value};
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(page: C, state: impl Fn(&C) -> (i64, i64, i64)) {
    let mut ui = UiDriver::headless(page, Size::new(390., 844.));
    let step = |ui: &mut UiDriver<C>| {
        for _ in 0..4 {
            ui.advance_frame(Duration::from_millis(17));
        }
    };
    step(&mut ui);
    assert_eq!(state(ui.component()), (0, 8, 0));
    assert!(ui.try_click("next-button").is_err());
    for (index, (width, height)) in [(320., 480.), (390., 844.), (844., 390.), (1024., 768.)]
        .into_iter()
        .enumerate()
    {
        ui.resize(Size::new(width, height));
        let mut last = 0.;
        for id in [
            "left-button",
            "up-button",
            "down-button",
            "right-button",
            "reset-button",
            "next-button",
        ] {
            let bounds = ui.bounds(id);
            if id == "reset-button" && width < 540. {
                last = 0.;
            }
            assert!(
                bounds.x >= last
                    && bounds.y >= 0.
                    && bounds.x + bounds.width <= width + 0.01
                    && bounds.y + bounds.height <= height + 0.01,
                "{id} at {width}x{height}: {bounds:?}"
            );
            assert!(bounds.width >= 44. && bounds.height >= 44.);
            last = bounds.x + bounds.width;
        }
        let grid = ui.bounds("grid");
        let map = ui.bounds("map-panel");
        assert!(
            grid.x >= map.x
                && grid.y >= map.y
                && grid.x + grid.width <= map.x + map.width + 0.01
                && grid.y + grid.height <= map.y + map.height + 0.01
        );
        assert!(map.y + map.height <= ui.bounds("left-button").y);
        if width >= 540. || height >= 570. {
            let world = ui.bounds("world-panel");
            assert!(world.x >= map.x + map.width || world.y >= map.y + map.height);
            assert!(
                world.x + world.width <= width + 0.01
                    && world.y + world.height <= ui.bounds("left-button").y
            );
        }
        if index == 0 {
            ui.click("up-button");
            step(&mut ui);
            assert_eq!(state(ui.component()), (0, 8, 0));
        }
        ui.click("right-button");
        step(&mut ui);
        assert_eq!(
            state(ui.component()),
            (0, 9 + index as i64, if index < 2 { 1 } else { 2 })
        );
    }
    ui.click("next-button");
    step(&mut ui);
    assert_eq!(state(ui.component()), (1, 8, 0));
    ui.resize(Size::new(390., 844.));
    ui.click("down-button");
    step(&mut ui);
    assert_eq!(state(ui.component()), (1, 15, 1));
    ui.click("reset-button");
    step(&mut ui);
    assert_eq!(state(ui.component()), (0, 8, 0));
}

#[test]
fn mobile_controls_and_levels_match_in_aot_and_interpreter()
-> Result<(), Box<dyn std::error::Error>> {
    exercise(Switchyard::new(), |ui| {
        (ui.get_level(), ui.get_cell(), ui.get_energy())
    });
    let entry = "templates/switchyard/ui/switchyard.xr";
    let preview = xrack_compiler::prepare_preview_with_ui_modules(
        &std::fs::read_to_string(entry)?,
        entry,
        Default::default(),
        Some(Path::new("crates/xrack/ui")),
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?.create("Switchyard")?;
    exercise(live, |game| {
        let get = |key| match game.get(key).unwrap() {
            Value::Int(v) => v,
            _ => panic!("Expected integer"),
        };
        (get("level"), get("cell"), get("energy"))
    });
    Ok(())
}
