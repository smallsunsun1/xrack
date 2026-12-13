use ironwood_ui::Ironwood;
use xrack_interpreter::Program;
use xrack_runtime::{Component, KeyEvent, Value};
use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};

fn gesture<C: Component>(
    driver: &mut UiDriver<C>,
    button: ContactButton,
    start: [f32; 2],
    end: [f32; 2],
) -> Result<(), String> {
    for (phase, at) in [
        (ContactPhase::Down, start),
        (ContactPhase::Move, end),
        (ContactPhase::Up, end),
    ] {
        driver.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Mouse,
            contact: 1,
            button,
            phase,
            at,
        })?;
    }
    Ok(())
}

// Guard the shape of the generated crate instead of timing a shared CI worker.
// This fixture has thousands of channels. They must not turn into individual
// fallible calls or be duplicated as escaped literals in Rust source.
#[test]
fn animated_scene_uses_one_decoder_and_a_compile_time_pack() -> std::io::Result<()> {
    let rust = std::fs::read_to_string("examples/ironwood/ironwood_ui.rs")?;
    let pack = std::fs::metadata("examples/ironwood/ironwood_ui.rs.bin")?;
    assert!(pack.len() > 10_000_000);
    assert!(rust.len() as u64 * 4 < pack.len());
    assert_eq!(rust.matches("include_bytes !").count(), 1);
    assert_eq!(rust.matches("MeshAnimationTrack :: from_packed").count(), 1);
    assert!(rust.matches("__xr_decode_clip (").count() > 5);
    Ok(())
}

#[test]
fn interpreter_and_generated_orders_match() -> Result<(), Box<dyn std::error::Error>> {
    const PATH: &str = "examples/ironwood/ironwood.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("ironwood.xr"), PATH, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let live = program.create("Ironwood")?;
    let size = Size::new(1280., 720.);
    let mut a = UiDriver::headless(Ironwood::new(), size);
    let mut b = UiDriver::headless(live.clone(), size);
    for (button, code) in [
        (ContactButton::Primary, "select"),
        (ContactButton::Secondary, "order"),
    ] {
        gesture(&mut a, button, [320., 290.], [580., 440.])?;
        gesture(&mut b, button, [320., 290.], [580., 440.])?;
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
        assert_eq!(a.component().get_target_x(), 580.);
        assert_eq!(live.get("target-x")?, Value::Float(580.));
        assert_eq!(live.get("target-y")?, Value::Float(440.));
        assert!(!a.component().get_selecting());
        assert_eq!(live.get("selecting")?, Value::Bool(false));
    }
    for code in [
        "1", "2", "w", "b", "q", "a", "s", "p", "z", "f", "e", "d", "u", "x", "m", "t",
    ] {
        a.click(&format!("key-{code}"));
        b.click(&format!("key-{code}"));
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
    }
    let event = KeyEvent {
        key: "t".into(),
        ..Default::default()
    };
    a.dispatch_focus_key(&event, true);
    b.dispatch_focus_key(&event, true);
    assert_eq!(a.component().get_last_order(), "t");
    assert_eq!(live.get("last-order")?, Value::String("t".into()));
    let group = KeyEvent {
        key: "3".into(),
        modifiers: xrack_runtime::KeyModifiers {
            control: true,
            ..Default::default()
        },
        ..Default::default()
    };
    a.dispatch_focus_key(&group, true);
    b.dispatch_focus_key(&group, true);
    assert_eq!(a.component().get_last_order(), "save3");
    assert_eq!(live.get("last-order")?, Value::String("save3".into()));
    for (button, order) in [
        (ContactButton::Primary, "map"),
        (ContactButton::Secondary, "map-order"),
    ] {
        gesture(&mut a, button, [133., 633.], [133., 633.])?;
        gesture(&mut b, button, [133., 633.], [133., 633.])?;
        assert_eq!(a.component().get_last_order(), order);
        assert_eq!(live.get("last-order")?, Value::String(order.into()));
        assert_eq!(a.component().get_target_x(), 0.);
        assert_eq!(live.get("target-y")?, Value::Float(0.));
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn mounted_host_follows_a_right_click_and_stops() -> Result<(), String> {
    let (app, _session) = ironwood_game::launch(false);
    let mut ui = UiDriver::headless(app, Size::new(1280., 720.));
    gesture(
        &mut ui,
        ContactButton::Secondary,
        [1030., 395.],
        [1030., 395.],
    )?;
    assert!(ui.component().get_hint().starts_with("移动"));
    let start = ui
        .component()
        .get_figures()
        .iter()
        .find(|u| u.kind == 11)
        .unwrap()
        .x;
    for _ in 0..6 {
        ui.advance_frame(std::time::Duration::from_millis(50));
    }
    let moved = ui
        .component()
        .get_figures()
        .iter()
        .find(|u| u.kind == 11)
        .unwrap()
        .x;
    assert!(moved > start);
    ui.click("key-s");
    ui.advance_frame(std::time::Duration::from_millis(100));
    assert_eq!(
        ui.component()
            .get_figures()
            .iter()
            .find(|u| u.kind == 11)
            .unwrap()
            .x,
        moved
    );
    Ok(())
}
