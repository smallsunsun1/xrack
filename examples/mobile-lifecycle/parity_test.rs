use lifecycle_ui::ApplicationLifecycleConsumer;
use xrack_interpreter::{ReloadableInstance, load_mlir_file};
use xrack_runtime::{ApplicationState, Component};
use xrack_testing::{Size, UiDriver};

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
