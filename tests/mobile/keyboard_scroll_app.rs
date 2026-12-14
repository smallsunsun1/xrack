use consumer_aot::{GeometryConsumer, KeyboardScrollConsumer};
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    if std::env::args().any(|arg| arg == "--geometry") {
        let mut component = GeometryConsumer::new();
        component.set_show_viewport_steps(true);
        let mut previous_height = None;
        let mut shrinks = 0;
        let mut grows = 0;
        desktop.open_with_viewport(component, move |component, size| {
            if let Some(previous) = previous_height {
                if size.height < previous - 0.5 {
                    shrinks += 1;
                    component.set_viewport_shrinks(shrinks);
                } else if size.height > previous + 0.5 {
                    grows += 1;
                    component.set_viewport_grows(grows);
                }
            }
            previous_height = Some(size.height);
        })?;
    } else {
        desktop.open(KeyboardScrollConsumer::new())?;
    }
    Ok(())
}
