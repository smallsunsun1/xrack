use consumer_aot::HapticConsumer;
use xrack_platform_winit::{Desktop, HapticFeedback};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = HapticConsumer::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak
        .upgrade()
        .ok_or("the feedback component was released")?;
    ui.on_feedback(move |code| {
        if let Some(feedback) = u32::try_from(code).ok().and_then(HapticFeedback::from_code)
            && let Some(mut ui) = weak.upgrade()
        {
            let status = match window.perform_haptic_feedback(feedback) {
                Ok(()) => format!("Feedback queued: {code}"),
                Err(error) => error,
            };
            ui.set_feedback_status(status);
        }
    });
    Ok(())
}
