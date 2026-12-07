use sound_ui::SoundDemo;
use std::fs;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let cache = desktop.application_cache_dir()?;
    fs::create_dir_all(&cache).map_err(|error| error.to_string())?;
    let click = cache.join("confirmation.wav");
    fs::write(&click, include_bytes!("click.wav")).map_err(|error| error.to_string())?;
    let mut ui = SoundDemo::new();
    ui.set_sound_source(
        click
            .to_str()
            .ok_or("The sound cache path must be UTF-8")?
            .to_owned(),
    );
    desktop.open(ui)?;
    Ok(())
}
