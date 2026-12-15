use xrack::ui::{Button, State, Window, app, px};

fn main() -> Result<(), String> {
    let count = State::new(0);
    app(move || {
        Window::new()
            .title("XRack • Rust")
            .width(px(320))
            .height(px(180))
            .child(
                Button::new()
                    .x(px(40))
                    .y(px(62))
                    .width(px(240))
                    .height(px(56))
                    .text(count.map(|n| format!("Count {n}")))
                    .on_clicked(count.action(|n| *n += 1)),
            )
    })
    .run()
}
