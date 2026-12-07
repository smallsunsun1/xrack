use localized_aot::LocalizedConsumer;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let mut ui = LocalizedConsumer::new_with_locale(desktop.locale_context()?);
    let english = desktop.clone();
    ui.on_use_english(move || {
        if let Err(error) = english.set_locale("en-US") {
            eprintln!("{error}");
        }
    });
    let system = desktop.clone();
    ui.on_follow_system(move || {
        if let Err(error) = system.follow_system_locale() {
            eprintln!("{error}");
        }
    });
    desktop.open(ui)?;
    Ok(())
}
