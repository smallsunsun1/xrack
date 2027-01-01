use lifecycle_ui::ApplicationLifecycleConsumer;
use xrack_interpreter::{ReloadableInstance, load_mlir_file};
use xrack_runtime::{ApplicationState, Component, ComponentExt};
use xrack_testing::{Size, UiDriver};

#[test]
fn stopping_an_active_watch_is_one_shot_and_survives_another_activation()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::Value;

    fn exercise(component: impl Component, calls: &Cell<u32>) {
        let mut ui = UiDriver::headless(component, Size::new(390.0, 740.0));
        assert_eq!(
            ui.node("watch-count").text("text"),
            Some("Power watch: 2 started, 1 stopped")
        );
        assert_eq!(
            ui.node("watch-state").text("text"),
            Some("Power policy: Saving")
        );
        ui.click("stop");
        ui.update(|page| page.publish_application_state(ApplicationState::Background, true));
        ui.update(|page| page.publish_application_state(ApplicationState::Active, true));
        assert_eq!(ui.node("watch-state").text("text"), Some("Power watch off"));
        assert!(ui.try_click("stop").is_err());
        assert_eq!(calls.replace(0), 1);
    }

    let calls = Rc::new(Cell::new(0));
    let mut page = ApplicationLifecycleConsumer::new();
    page.set_watch_starts(2);
    page.set_watch_stops(1);
    page.set_power_status("Saving".into());
    let counter = calls.clone();
    page.on_stop_watching(move || counter.set(counter.get() + 1));
    exercise(page, &calls);

    let program = load_mlir_file("examples/mobile-lifecycle/lifecycle.mlir")?;
    let page = program.create("ApplicationLifecycleConsumer")?;
    page.set("watch-starts", Value::Int(2))?;
    page.set("watch-stops", Value::Int(1))?;
    page.set("power-status", Value::String("Saving".into()))?;
    let counter = calls.clone();
    page.on(
        "stop-watching",
        Rc::new(move |_| {
            counter.set(counter.get() + 1);
            Ok(None)
        }),
    )?;
    exercise(page, &calls);
    Ok(())
}

fn verify<C: Component>(mut page: C) {
    page.publish_application_state(ApplicationState::Active, false);
    let mut ui = UiDriver::headless(page, Size::new(390.0, 540.0));
    assert_eq!(ui.node("scene-state").text("text"), Some("Scene: Active"));

    ui.update(|page| page.publish_application_state(ApplicationState::Inactive, true));
    assert_eq!(ui.node("scene-state").text("text"), Some("Scene: Inactive"));
    assert_eq!(
        ui.node("scene-inactive").text("text"),
        Some("Scene observed inactive")
    );
    ui.update(|page| page.publish_application_state(ApplicationState::Active, true));
    assert_eq!(
        ui.node("scene-refreshes").text("text"),
        Some("Page refreshes: 0")
    );

    ui.update(|page| page.publish_application_state(ApplicationState::Background, true));
    assert_eq!(
        ui.node("scene-state").text("text"),
        Some("Scene: Background")
    );
    ui.update(|page| page.publish_application_state(ApplicationState::Active, true));
    ui.update(|page| page.publish_application_state(ApplicationState::Active, true));
    assert_eq!(ui.node("scene-state").text("text"), Some("Scene: Active"));
    assert_eq!(
        ui.node("scene-refreshes").text("text"),
        Some("Page refreshes: 1")
    );
}

#[test]
fn foreground_refresh_uses_the_same_lifecycle_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    verify(ApplicationLifecycleConsumer::new());
    let program = load_mlir_file("examples/mobile-lifecycle/lifecycle.mlir")?;
    verify(program.create("ApplicationLifecycleConsumer")?);
    Ok(())
}

#[test]
fn reloading_seeds_lifecycle_without_replaying_transition() -> Result<(), Box<dyn std::error::Error>>
{
    let program = load_mlir_file("examples/mobile-lifecycle/lifecycle.mlir")?;
    let mut page = ReloadableInstance::new(program.create("ApplicationLifecycleConsumer")?);
    page.publish_application_state(ApplicationState::Inactive, false);
    page.reload(&program)?;
    let ui = UiDriver::headless(page, Size::new(390.0, 540.0));
    assert_eq!(ui.node("scene-state").text("text"), Some("Scene: Inactive"));
    assert_eq!(
        ui.node("scene-inactive").text("text"),
        Some("Scene waiting for inactive")
    );
    Ok(())
}
