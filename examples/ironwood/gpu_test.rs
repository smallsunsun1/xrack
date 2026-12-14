use std::time::Instant;
use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};

#[test]
fn dynamic_last_light_and_uhd_scene() -> Result<(), Box<dyn std::error::Error>> {
    let (mut ui, _session) = ironwood_game::launch(false);
    ui.set_playing(false);
    ui.set_glow(0.);
    let weak = ui.as_weak();
    let mut scene = PreviewScene::new(Box::new(ui));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    scene.set_simulation_paused(true);
    let before = scene.render(&mut gpu)?.to_vec();
    let mut app = weak.upgrade().ok_or("window released")?;
    app.set_glow(6.);
    let after = scene.render(&mut gpu)?.to_vec();
    if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{path}/native.png"), &after)?;
    }
    let initial = xrack_assets::decode_png(&before)?;
    let lit = xrack_assets::decode_png(&after)?;
    // Orthographic projection of the point light's bounding sphere. Camera
    // height and pitch match the stage, so the test also covers zoom and pan.
    let scale = 45. * app.get_zoom();
    let cx = 640. + (-15.3 - app.get_pan_x()) * scale;
    let cy = 360. + ((2.2 - app.get_pan_z()) * 15. / 17. - 1.2 * 8. / 17.) * scale;
    let mut changed = 0;
    for (index, (a, b)) in initial
        .rgba
        .chunks_exact(4)
        .zip(lit.rgba.chunks_exact(4))
        .enumerate()
    {
        if a != b {
            let (x, y) = (index % 1280, index / 1280);
            assert!(
                (x as f64 + 0.5 - cx).hypot(y as f64 + 0.5 - cy) <= 4.0 * scale + 2.0,
                "unexpected light leak at {x}, {y}"
            );
            changed += 1;
        }
    }
    assert!(
        changed > 1000,
        "the 22nd light did not illuminate the western keep"
    );
    app.set_glow(1.1);
    app.set_uhd(true);
    scene.advance_at(&mut gpu, Instant::now());
    let frame = scene.draw_prepared_scaled(&mut gpu, 3.)?;
    assert_eq!(xrack_assets::decode_png(frame)?.size, [3840, 2160]);
    if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{path}/ironwood.png"), frame)?;
    }
    Ok(())
}

#[test]
fn orders_from_the_minimap_reveal_combat_and_spell_effects()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};
    let (game, _session) = ironwood_game::launch(false);
    let weak = game.as_weak();
    let mut driver = UiDriver::headless(game, Size::new(1280., 720.));
    assert!(!driver.component().get_figures().iter().any(|f| f.enemy));
    driver.click("key-1");
    driver.click("key-a");
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Secondary,
            phase,
            at: [194., 623.],
        })?;
    }
    assert_eq!(driver.component().get_last_order(), "map-order");
    let tick = std::time::Duration::from_millis(50);
    for _ in 0..133 {
        driver.advance_frame(tick);
    }
    let figures = driver.component().get_figures();
    let hero = figures.iter().find(|u| u.kind == 11).ok_or("no hero")?;
    assert!(hero.x > 0.);
    assert!(figures.iter().any(|f| f.enemy));
    driver.click("hero-select");
    driver.click("key-z");
    driver.click("key-e");
    let x = 640.
        + (hero.x - driver.component().get_pan_x() + 0.65) * 45. * driver.component().get_zoom();
    let y = 360.
        + (hero.z - driver.component().get_pan_z())
            * driver.component().get_ground_px()
            * driver.component().get_zoom();
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Primary,
            phase,
            at: [x as f32, y as f32],
        })?;
    }
    for _ in 0..5 {
        driver.advance_frame(tick);
    }
    assert!(
        driver
            .component()
            .get_effects()
            .iter()
            .any(|fx| fx.kind == 2)
    );
    let mut view = weak.upgrade().ok_or("missing mounted skirmish")?;
    view.set_playing(false);
    let mut scene = PreviewScene::new(Box::new(view));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let frame = scene.render(&mut gpu)?;
    assert_eq!(xrack_assets::decode_png(frame)?.size, [1280, 720]);
    if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{path}/skirmish.png"), frame)?;
    }
    Ok(())
}

#[test]
fn scout_from_the_tactical_map_lights_the_north_bridge() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};
    let (game, _session) = ironwood_game::launch(false);
    let weak = game.as_weak();
    let mut driver = UiDriver::headless(game, Size::new(1280., 720.));
    driver.click("key-n");
    assert!(!driver.component().get_sites()[0].known);
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Secondary,
            phase,
            at: [105., 592.],
        })?;
    }
    for _ in 0..180 {
        driver.advance_frame(std::time::Duration::from_millis(50));
    }
    assert!(driver.component().get_sites()[0].claimed);
    assert!(driver.component().get_expedition().contains("1/4"));
    let mut view = weak.upgrade().ok_or("missing mounted scout")?;
    view.set_playing(false);
    let mut scene = PreviewScene::new(Box::new(view));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let frame = scene.render(&mut gpu)?;
    assert_eq!(xrack_assets::decode_png(frame)?.size, [1280, 720]);
    if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{path}/explore.png"), frame)?;
    }
    Ok(())
}

#[test]
fn raid_a_hill_pick_up_the_chest_and_put_the_relic_back() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};
    let (game, _session) = ironwood_game::launch(false);
    let weak = game.as_weak();
    let mut driver = UiDriver::headless(game, Size::new(1280., 720.));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut draw = |name: &str| -> Result<(), Box<dyn std::error::Error>> {
        let mut scene = PreviewScene::new(Box::new(weak.upgrade().ok_or("lost view")?));
        scene.set_simulation_paused(true);
        let frame = scene.render(&mut gpu)?;
        assert_eq!(xrack_assets::decode_png(frame)?.size, [1280, 720]);
        if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::write(format!("{path}/{name}.png"), frame)?;
            if name == "treasure" {
                let mut view = weak.upgrade().ok_or("lost loot view")?;
                view.set_uhd(true);
                scene.advance_at(&mut gpu, Instant::now());
                let uhd = scene.draw_prepared_scaled(&mut gpu, 3.)?;
                assert_eq!(xrack_assets::decode_png(uhd)?.size, [3840, 2160]);
                std::fs::write(format!("{path}/treasure-4K.png"), uhd)?;
                view.set_uhd(false);
            }
        }
        Ok(())
    };
    driver.click("key-z");
    driver.click("key-c");
    driver.click("key-a");
    let mut click = |at, button| -> Result<(), String> {
        for phase in [ContactPhase::Down, ContactPhase::Up] {
            driver.dispatch_pointer_event(PointerStep {
                contact: 1,
                device: PointerDevice::Mouse,
                button,
                phase,
                at,
            })?;
        }
        Ok(())
    };
    // A tactical map order uses world coordinates even on a zoomed hillside.
    click([79., 599.], ContactButton::Secondary)?;
    let delta = std::time::Duration::from_millis(50);
    for _ in 0..82 {
        driver.advance_frame(delta);
    }
    assert!(
        driver
            .component()
            .get_figures()
            .iter()
            .any(|f| f.kind >= 14 && f.altitude > 0.)
    );
    draw("hunt")?;
    for _ in 0..210 {
        driver.advance_frame(delta);
    }
    assert!(
        driver.component().get_camps()[0].cleared,
        "{}",
        driver.component().get_hint()
    );
    assert!(!driver.component().get_treasures().is_empty());
    draw("treasure")?;
    driver.click("key-g");
    for _ in 0..50 {
        driver.advance_frame(delta);
    }
    let first = driver.component().get_pack()[0].icon;
    assert!(first >= 0);
    draw("equipped")?;
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Secondary,
            phase,
            at: [38., 145.],
        })?;
    }
    assert_eq!(driver.component().get_last_order(), "drop");
    assert_eq!(driver.component().get_pack()[0].icon, -1);
    let drop = driver
        .component()
        .get_treasures()
        .pop()
        .ok_or("missing drop")?;
    let view = driver.component();
    let x = 640. + (drop.x - view.get_pan_x()) * 45. * view.get_zoom();
    let y = 383.
        + ((drop.z - view.get_pan_z()) * view.get_ground_px()
            - drop.altitude * view.get_height_px())
            * view.get_zoom();
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Primary,
            phase,
            at: [x as f32, y as f32],
        })?;
    }
    assert_eq!(driver.component().get_last_order(), "take");
    for _ in 0..5 {
        driver.advance_frame(delta);
    }
    assert_eq!(driver.component().get_pack()[0].icon, first);
    Ok(())
}
