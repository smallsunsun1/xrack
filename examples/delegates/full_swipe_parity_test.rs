#![cfg(test)]

use std::time::{Duration, Instant};

use delegates_ui::SwipeDemo;
use xrack_interpreter::{HostValue, load_mlir_file};
use xrack_layout::{ControlInput, Interaction, ScrollGestureKind};
use xrack_runtime::{Component, ControlAction, SwipeSide};
use xrack_testing::{Point, Size, UiDriver};

const ROW: &[usize] = &[0, 2, 0, 0];

fn pan<C: Component>(ui: &UiDriver<C>, destination: f32) -> (Interaction, Point, Instant) {
    let bounds = ui.layout_at(ROW).unwrap().bounds;
    let center = bounds.y + bounds.height * 0.5;
    let start = Point {
        x: bounds.x + bounds.width * 0.94,
        y: center,
    };
    let end = Point {
        x: bounds.x + bounds.width * destination,
        y: center,
    };
    let mut interaction = Interaction::default();
    let now = Instant::now();
    assert!(interaction.begin_scroll_gesture(
        ui.scene(),
        ui.layout(),
        start,
        now,
        ScrollGestureKind::Touch
    ));
    assert!(interaction.move_scroll_gesture(
        ui.scene(),
        ui.layout(),
        end,
        now + Duration::from_millis(40)
    ));
    (interaction, end, now + Duration::from_millis(80))
}

fn send<C: Component>(ui: &mut UiDriver<C>, action: ControlInput) {
    let snapshot = ui.scene().clone();
    ui.update(|app| assert!(app.control_at(&snapshot, &action.path, action.action)));
}

fn exercise<C: Component>(
    component: C,
    allow: impl Fn(&mut C, bool),
    reorder: impl FnOnce(&mut C),
) {
    let mut ui = UiDriver::headless(component, Size::new(560.0, 370.0));
    let (mut gesture, end, now) = pan(&ui, 0.06);
    let revealed = gesture
        .end_scroll_gesture(ui.scene(), ui.layout(), end, now)
        .control
        .unwrap();
    assert_eq!(
        revealed.action,
        ControlAction::SwipeDelegate(SwipeSide::Right)
    );
    send(&mut ui, revealed);
    send(
        &mut ui,
        ControlInput {
            path: ROW.to_vec(),
            action: ControlAction::SwipeDelegate(SwipeSide::Closed),
        },
    );

    ui.update(|app| allow(app, true));
    let (mut gesture, end, now) = pan(&ui, 0.68);
    let partial = gesture
        .end_scroll_gesture(ui.scene(), ui.layout(), end, now)
        .control
        .unwrap();
    assert_eq!(
        partial.action,
        ControlAction::SwipeDelegate(SwipeSide::Right)
    );
    send(&mut ui, partial);
    send(
        &mut ui,
        ControlInput {
            path: ROW.to_vec(),
            action: ControlAction::SwipeDelegate(SwipeSide::Closed),
        },
    );

    let (mut gesture, mut end, now) = pan(&ui, 0.06);
    let bounds = ui.layout_at(ROW).unwrap().bounds;
    end.x = bounds.x + bounds.width * 0.68;
    let back_inside = gesture
        .end_scroll_gesture(ui.scene(), ui.layout(), end, now)
        .control
        .unwrap();
    assert_eq!(
        back_inside.action,
        ControlAction::SwipeDelegate(SwipeSide::Right)
    );

    let (mut gesture, end, now) = pan(&ui, 0.06);
    gesture.cancel_scroll_gesture();
    assert!(
        gesture
            .end_scroll_gesture(ui.scene(), ui.layout(), end, now)
            .control
            .is_none()
    );

    let (mut gesture, end, now) = pan(&ui, 0.06);
    let full = gesture
        .end_scroll_gesture(ui.scene(), ui.layout(), end, now)
        .control
        .unwrap();
    assert_eq!(
        full.action,
        ControlAction::FullSwipe {
            side: SwipeSide::Right,
            from: SwipeSide::Closed
        }
    );
    let snapshot = ui.scene().clone();
    ui.update(|app| {
        allow(app, false);
        assert!(!app.control_at(&snapshot, &full.path, full.action));
        allow(app, true);
    });

    let (mut gesture, end, now) = pan(&ui, 0.06);
    ui.update(reorder);
    assert!(
        gesture
            .end_scroll_gesture(ui.scene(), ui.layout(), end, now)
            .control
            .is_none()
    );

    let (mut gesture, end, now) = pan(&ui, 0.06);
    let full = gesture
        .end_scroll_gesture(ui.scene(), ui.layout(), end, now)
        .control
        .unwrap();
    send(&mut ui, full);
    let row = ui.scene().at_path(ROW).unwrap();
    assert_eq!(row.swipe_side(), SwipeSide::Closed);
    assert!(
        row.at_path(&[1, 0])
            .unwrap()
            .text("text")
            .unwrap()
            .contains("Archived")
    );
}

#[test]
fn full_swipe_executes_on_release_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let messages = || vec!["Inbox".into(), "Next".into()];
    let replacement = || vec!["Replacement".into(), "Inbox".into()];
    let mut generated = SwipeDemo::new();
    generated.set_messages(messages());
    exercise(generated, SwipeDemo::set_full_swipe_enabled, |app| {
        app.set_messages(replacement())
    });

    let module = load_mlir_file("examples/delegates/delegates.mlir")?;
    let interpreted = module.create("SwipeDemo")?;
    interpreted.set("messages", HostValue::StringList(messages()))?;
    exercise(
        interpreted,
        |app, allow| {
            app.set("full-swipe-enabled", HostValue::Bool(allow))
                .unwrap()
        },
        |app| {
            app.set("messages", HostValue::StringList(replacement()))
                .unwrap()
        },
    );
    Ok(())
}
