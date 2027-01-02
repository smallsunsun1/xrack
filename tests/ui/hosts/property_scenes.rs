//! The only varying input here is the execution backend. Hold on to earlier
//! frames while moving geometry, editing a choice and changing text and paint.
use std::rc::Rc;
use xrack::ui::{App, Button, ComboBox, Label, Rectangle, State, Window, app, px};
use xrack::{Color, Component, ControlAction, Node};

fn native() -> App {
    let shifted = State::new(false);
    let index = State::new(0_i64);
    let draft = State::new(String::from("red"));
    let trace = State::new(String::from("Ready"));
    app(move || {
        let shift = shifted.clone();
        Window::new()
            .width(px(320))
            .height(px(160))
            .background(Color(0xf2f4f8ff))
            .child(
                Rectangle::new()
                    .id("swatch")
                    .x(shifted.map(|v| px(if *v { 48 } else { 8 })))
                    .y(px(8))
                    .width(px(32))
                    .height(px(24))
                    .background(shifted.map(|v| Color(if *v { 0x1264caff } else { 0xca4612ff })))
                    .opacity(0.75),
            )
            .child(
                Label::new()
                    .id("caption")
                    .x(px(104))
                    .y(px(8))
                    .width(px(160))
                    .height(px(24))
                    .text(&trace)
                    .color(shifted.map(|v| Color(if *v { 0x1545acff } else { 0x121822ff }))),
            )
            .child(
                ComboBox::new()
                    .id("choice")
                    .x(px(8))
                    .y(px(48))
                    .width(px(176))
                    .height(px(36))
                    .model(vec!["red".into(), "blue".into()])
                    .link_current_index(&index)
                    .editable(true)
                    .link_edit_text(&draft)
                    .on_selected(trace.handler(|s, text: String| s.push_str(&text))),
            )
            .child(
                Button::new()
                    .id("move-swatch")
                    .x(px(8))
                    .y(px(104))
                    .width(px(120))
                    .height(px(36))
                    .text("Move")
                    .on_clicked(move || shift.set(!shift.get())),
            )
    })
}

fn collect(ui: &mut dyn Component) -> [Rc<Node>; 4] {
    let first = ui.render_shared();
    assert!(ui.dispatch_at(&first, &[3], "clicked"));
    let moved = ui.render_shared();
    assert!(ui.control_at(&moved, &[2], ControlAction::Select(1)));
    let selected = ui.render_shared();
    assert!(ui.dispatch_at(&selected, &[3], "clicked"));
    [first, moved, selected, ui.render_shared()]
}

pub fn snapshots() -> [[Rc<Node>; 4]; 3] {
    let doc = xrack_compiler::parse(include_str!("behavior.xr"))
        .unwrap_or_else(|e| panic!("failed to parse behavior.xr: {e:?}"));
    let ir = xrack_compiler::lower(&doc, "behavior.xr")
        .unwrap_or_else(|e| panic!("failed to lower behavior.xr: {e:?}"));
    let mut interpreted = xrack_interpreter::Program::from_module(&ir)
        .and_then(|program| program.create("PropertyScene"))
        .unwrap_or_else(|e| panic!("failed to create PropertyScene: {e:?}"));
    [
        collect(&mut host_behavior_ui::PropertyScene::new()),
        collect(&mut interpreted),
        collect(&mut native()),
    ]
}
