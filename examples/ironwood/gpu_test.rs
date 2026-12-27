fn card(
    driver: &mut xrack_testing::UiDriver<ironwood_ui::Ironwood>,
    index: u8,
) -> Result<(), String> {
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep};
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Primary,
            phase,
            at: [
                951. + 89. * f32::from(index % 4),
                583. + 49. * f32::from(index / 4),
            ],
        })?;
    }
    Ok(())
}

use std::time::Instant;
use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};

#[test]
fn resident_triangle_path_keeps_the_battle_pixels_and_preloads_hidden_units()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_renderer_wgpu::gpu_world::TrianglePath;
    let (mut game, _session) = ironwood_game::launch(false);
    game.set_playing(false);
    let weak = game.as_weak();
    let mut scene = PreviewScene::new(Box::new(game));
    scene.set_simulation_paused(true);
    let make = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut direct = make()?;
    direct.set_triangle_path(TrianglePath::Hardware);
    let expected = scene.render(&mut direct)?.to_vec();
    let mut candidate = make()?;
    candidate.set_triangle_path(TrianglePath::Hybrid);
    let actual = scene.render(&mut candidate)?.to_vec();
    assert!(
        candidate.scene_draw_stats().gpu_triangle_batches > 0,
        "ordinary mesh did not use the shared path"
    );
    assert!(candidate.scene_draw_stats().gpu_triangle_source_bytes_saved > 0);
    assert!(candidate.scene_draw_stats().preloaded_meshes > 0);
    assert_eq!(
        candidate.scene_draw_stats().color_instances,
        direct.scene_draw_stats().color_instances
    );
    let mut game = weak.upgrade().ok_or("window released")?;
    game.set_glow(1.3);
    scene.render(&mut candidate)?;
    assert!(candidate.scene_draw_stats().gpu_triangle_reuses > 0);
    let tested = candidate.scene_draw_stats().gpu_triangle_tests;
    game.set_uhd(true);
    scene.advance_at(&mut candidate, Instant::now());
    scene.draw_prepared_scaled(&mut candidate, 3.)?;
    assert!(candidate.scene_draw_stats().gpu_triangle_tests > tested);
    assert!(
        expected == actual,
        "GPU triangle visibility changed the battle"
    );
    Ok(())
}

#[test]
fn shaded_bundles_track_battle_poses_shadow_ao_and_cuts() -> Result<(), Box<dyn std::error::Error>>
{
    use std::time::Duration;
    use xrack_testing::{Size, UiDriver};
    let (game, _session) = ironwood_game::play(false, None, Some(33471), None)?;
    let mut driver = UiDriver::headless(game, Size::new(1280., 720.));
    let make = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut gpu = make()?;
    let mut observed = make()?;
    // Command-level inspection bypasses bundle replay.
    observed.set_viewport_statistics_enabled(true);
    let mut moving = false;
    let mut prev = None;
    for i in 0..19 {
        if i == 11 {
            driver.click("hero-select");
            driver.click("hero-select");
        }
        driver.advance_frame(Duration::from_millis(16));
        // Nonzero from the first frame to exercise slot 4 even before the
        // first simulation tick. Drop and rebind it across a camera cut.
        driver.update(|ui| ui.set_world_time(if i == 10 { 0. } else { 0.05 * (i + 1) as f64 }));
        let capture = |renderer: &mut Renderer| {
            renderer.snapshot_prepared(
                driver.scene(),
                driver.layout().clone(),
                1280,
                720,
                1.,
                driver.input(),
            )
        };
        let pixels = capture(&mut gpu)?.rgba;
        let reference = capture(&mut observed)?.rgba;
        assert!(pixels == reference, "replay changed frame {i}");
        moving |= prev.as_ref().is_some_and(|previous| previous != &pixels);
        prev = Some(pixels);
    }
    let stats = gpu.scene_draw_stats();
    assert!(moving && stats.occlusion_evaluations > 1 && gpu.scene_shadow_passes() > 1);
    if gpu
        .device
        .features()
        .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
        && std::env::var_os("XRACK_SHADED_BUNDLES").is_none_or(|v| v != "0")
    {
        assert!(
            stats.animated_bundle_hits > 0,
            "no animated replay in {} candidates",
            stats.shaded_bundle_candidates
        );
        assert!(
            stats.shaded_bundle_candidates >= 18,
            "Lost candidates on a live instance stream"
        );
        assert!(stats.bundled_shaded_draws > stats.animated_bundle_hits);
    }
    Ok(())
}

#[test]
fn scaled_particles_and_marks_preserve_isolated_opacity() -> Result<(), Box<dyn std::error::Error>>
{
    use ironwood_ui::{Effect, Mark};
    use xrack_testing::{Size, UiDriver};
    let (mut game, _scope) = ironwood_game::play(false, None, Some(33471), None)?;
    let (x, z) = (game.get_pan_x(), game.get_pan_z());
    // Overlap particles with different phase, size and tint. The letterbox
    // has a uniform 1.35 scale and an integral device-space translation.
    game.set_sparks(
        (0..24)
            .map(|i| Effect {
                x: x + f64::from(i) * 0.053,
                z: z + f64::from(i % 3) * 0.018,
                altitude: 0.65,
                kind: i64::from(i % 2),
                radius: if i % 2 == 0 { 3.2 } else { 2.2 },
                phase: 0.1 + f64::from(i) * 0.03,
            })
            .collect(),
    );
    game.set_marks(vec![Mark {
        x,
        z,
        heal: false,
        text: "-37".into(),
        phase: 0.3,
    }]);
    let driver = UiDriver::headless(game, Size::new(1728., 1084.));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let draw = |gpu: &mut Renderer| {
        gpu.snapshot_prepared(
            driver.scene(),
            driver.layout().clone(),
            1728,
            1084,
            1.,
            driver.input(),
        )
    };
    gpu.set_opacity_atlas_enabled(false);
    let reference = draw(&mut gpu)?.rgba;
    gpu.set_opacity_atlas_enabled(true);
    draw(&mut gpu)?;
    let before = gpu.opacity_atlas_stats();
    let actual = draw(&mut gpu)?.rgba;
    let after = gpu.opacity_atlas_stats();
    assert!(after.groups - before.groups >= 24);
    if std::env::var_os("XRACK_PARTICLE_BATCH").is_none_or(|v| v != "0") {
        assert!(after.instanced_tiles - before.instanced_tiles >= 24);
        assert!((1..=2).contains(&(after.instance_draws - before.instance_draws)));
    }
    assert_eq!(after.submissions - before.submissions, 1);
    let max = actual
        .iter()
        .zip(&reference)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or_default();
    assert!(max <= 1, "scaled opacity changed a channel by {max}");
    Ok(())
}

#[test]
fn ordinary_scene_depth_prepass_reuses_hiz_with_msaa() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_renderer_wgpu::gpu_world::TrianglePath;
    use xrack_testing::{Size, UiDriver};
    let (game, _session) = ironwood_game::play(false, None, Some(33471), None)?;
    let driver = UiDriver::headless(game, Size::new(1280., 720.));
    let mut root = driver.scene().clone();
    let mut pending = vec![&mut root];
    let mut found = false;
    while let Some(node) = pending.pop() {
        if node.element_id() == Some("stage") || node.properties.get("shadow-map-size").is_some() {
            node.properties.insert("depth-prepass", true.into());
            found = true;
        }
        pending.extend(node.children.iter_mut());
    }
    assert!(found);
    let make = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut reference = make()?;
    reference.set_triangle_path(TrianglePath::Hardware);
    let mut candidate = make()?;
    candidate.set_triangle_path(TrianglePath::Hybrid);
    let draw = |r: &mut Renderer| {
        r.snapshot_prepared(
            &root,
            driver.layout().clone(),
            1280,
            720,
            1.,
            driver.input(),
        )
    };
    let expected = draw(&mut reference)?.rgba;
    let actual = draw(&mut candidate)?.rgba;
    assert!(expected == actual, "Hi-Z occluded a visible MSAA sample");
    let stats = candidate.scene_draw_stats();
    if std::env::var_os("XRACK_SCENE_HIZ").is_none_or(|v| v != "0")
        && std::env::var("XRACK_XRG_CULL").as_deref() != Ok("hybrid")
    {
        assert!(stats.scene_depth_pyramids > 0 && stats.gpu_triangle_depth_tests > 0);
    }
    Ok(())
}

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
    card(&mut driver, 7)?;
    card(&mut driver, 0)?;
    driver.click("key-1");
    card(&mut driver, 3)?;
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
    driver.click("hero-select");
    driver.click("key-z");
    card(&mut driver, 8)?;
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
    let lit = xrack_assets::decode_png(frame)?;
    let mut app = weak.upgrade().ok_or("missing spell scene")?;
    let emitters = app.get_spell_emitters();
    assert_eq!(emitters.len(), 2);
    assert!(app.get_has_river() && app.get_river_mesh().is_loaded());
    let frozen = xrack_assets::decode_png(scene.render(&mut gpu)?)?;
    assert!(lit.rgba == frozen.rgba, "Paused spell changed on redraw");
    app.set_spell_emitters(vec![]);
    let no_particles = xrack_assets::decode_png(scene.render(&mut gpu)?)?;
    let changed = lit
        .rgba
        .chunks_exact(4)
        .zip(no_particles.rgba.chunks_exact(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 10))
        .count();
    assert!(
        changed > 48,
        "GPU particles contributed only {changed} pixels"
    );
    let time = app.get_world_time();
    app.set_world_time(time + 0.25);
    let flowed = xrack_assets::decode_png(scene.render(&mut gpu)?)?;
    // This crossing is visible above and below the central deck.
    let water_changes = no_particles
        .rgba
        .chunks_exact(4)
        .zip(flowed.rgba.chunks_exact(4))
        .enumerate()
        .filter(|(i, (a, b))| {
            (300..540).contains(&(i % 1280))
                && (375..445).contains(&(i / 1280))
                && a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 8)
        })
        .count();
    assert!(
        water_changes > 200,
        "River animation affected only {water_changes} pixels"
    );
    app.set_world_time(time);
    app.set_spell_emitters(emitters);
    let models = app.get_surges();
    assert!(!models.is_empty() && models.iter().all(|m| m.model.is_loaded()));
    app.set_surges(Vec::new());
    let flat = xrack_assets::decode_png(scene.render(&mut gpu)?)?;
    let changed = lit
        .rgba
        .chunks_exact(4)
        .zip(flat.rgba.chunks_exact(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 12))
        .count();
    assert!(
        changed > 100,
        "Spell geometry contributed only {changed} pixels"
    );
    app.set_surges(models);
    app.set_uhd(true);
    scene.advance_at(&mut gpu, Instant::now());
    let full = scene.draw_prepared_scaled(&mut gpu, 3.)?;
    assert_eq!(xrack_assets::decode_png(full)?.size, [3840, 2160]);
    if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{path}/starfall-4K.png"), full)?;
    }
    app.set_uhd(false);
    drop(scene);
    driver.update(|app| app.set_playing(true));
    for _ in 0..90 {
        driver.advance_frame(tick);
        if !driver.component().get_alarm().is_empty() {
            break;
        }
    }
    assert!(!driver.component().get_alarm().is_empty());
    let selection = driver.component().get_selection();
    driver.click("alert-jump");
    assert_eq!(driver.component().get_selection(), selection);
    assert!(
        driver
            .component()
            .get_hint()
            .contains("Attack site located")
    );
    if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
        let mut scene = PreviewScene::new(Box::new(weak.upgrade().ok_or("no game")?));
        scene.set_simulation_paused(true);
        std::fs::write(format!("{path}/alert.png"), scene.render(&mut gpu)?)?;
    }
    let mut melee = false;
    let mut ranged = false;
    for _ in 0..160 {
        let effects = driver.component().get_trails();
        let blade = effects.iter().any(|t| t.kind == 0 && t.landed);
        let flying = effects.iter().any(|t| t.kind != 0 && !t.landed);
        if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
            for (name, needed) in [
                ("strike", blade && !melee),
                ("projectile", flying && !ranged),
            ] {
                if needed {
                    let mut shot =
                        PreviewScene::new(Box::new(weak.upgrade().ok_or("missing battle")?));
                    shot.set_simulation_paused(true);
                    std::fs::write(format!("{dir}/{name}.png"), shot.render(&mut gpu)?)?;
                }
            }
        }
        melee |= blade;
        ranged |= flying;
        if melee && ranged {
            break;
        }
        driver.advance_frame(tick);
    }
    assert!(
        melee && ranged,
        "melee impact {melee}, ranged trail {ranged}"
    );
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
    assert!(driver.component().get_expedition().contains("1/8"));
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
    card(&mut driver, 3)?;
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
    card(&mut driver, 5)?;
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
            at: [801., 589.],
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

#[test]
fn army_route_and_council_are_visible_in_the_mounted_battle()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};
    let (game, _session) = ironwood_game::launch(false);
    let weak = game.as_weak();
    let mut ui = UiDriver::headless(game, Size::new(1280., 720.));
    card(&mut ui, 6)?;
    assert!(ui.component().get_council());
    ui.click("buy-red");
    assert_eq!(ui.component().get_gold(), 185);
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        ui.dispatch_pointer_event(PointerStep {
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Secondary,
            phase,
            at: [566., 328.],
        })?;
    }
    assert!(!ui.component().get_guides().is_empty());
    for _ in 0..48 {
        ui.advance_frame(std::time::Duration::from_millis(50));
    }
    assert!(ui.component().get_market());
    for action in ["buy-fang", "buy-lens", "combine"] {
        ui.click(action);
    }
    assert_eq!(ui.component().get_gold(), 0);
    assert_eq!(ui.component().get_pack()[0].icon, 4);
    assert!(ui.component().get_detail().contains("37"));
    let mut view = weak.upgrade().ok_or("lost council window")?;
    view.set_playing(false);
    let mut scene = PreviewScene::new(Box::new(view));
    scene.set_simulation_paused(true);
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let frame = scene.render(&mut gpu)?;
    assert_eq!(xrack_assets::decode_png(frame)?.size, [1280, 720]);
    if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{path}/council.png"), frame)?;
    }
    Ok(())
}

#[test]
fn night_and_daylight_use_the_match_clock() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{Size, UiDriver};
    let (game, _session) = ironwood_game::configured(
        false,
        None,
        Some(614),
        None,
        ironwood_game::Arena::Ford,
        ironwood_game::Bot::Passive,
    )?;
    let weak = game.as_weak();
    let mut driver = UiDriver::headless(game, Size::new(1280., 720.));
    assert_eq!(driver.component().get_season(), "day");
    driver.click("key-audio");
    for _ in 0..1630 {
        driver.advance_frame(std::time::Duration::from_millis(50));
    }
    assert_eq!(driver.component().get_season(), "night");
    assert_eq!(driver.component().get_darkness(), 1.);
    let mut night = weak.upgrade().ok_or("missing night view")?;
    night.set_playing(false);
    let mut scene = PreviewScene::new(Box::new(night));
    scene.set_simulation_paused(true);
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let frame = scene.render(&mut gpu)?.to_vec();
    if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{path}/night.png"), &frame)?;
    }
    let mut same_scene = weak.upgrade().ok_or("lost lighting view")?;
    same_scene.set_darkness(0.);
    let lit = scene.render(&mut gpu)?;
    let brightness = |bytes: &[u8]| -> Result<u64, Box<dyn std::error::Error>> {
        Ok(xrack_assets::decode_png(bytes)?
            .rgba
            .chunks_exact(4)
            .skip(160 * 1280)
            .take(295 * 1280)
            .map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2]))
            .sum())
    };
    assert!(brightness(&frame)? < brightness(lit)?);
    Ok(())
}

#[test]
fn context_cards_build_a_hall_unlock_the_second_hero_and_cast_a_ward()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};
    let (game, _session) = ironwood_game::play(false, None, Some(614), None)?;
    let weak = game.as_weak();
    let mut ui = UiDriver::headless(game, Size::new(1280., 720.));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut capture = |name: &str| -> Result<(), Box<dyn std::error::Error>> {
        let mut scene = PreviewScene::new(Box::new(weak.upgrade().ok_or("lost battle")?));
        scene.set_simulation_paused(true);
        let frame = scene.render(&mut renderer)?;
        assert_eq!(xrack_assets::decode_png(frame)?.size, [1280, 720]);
        if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::write(format!("{path}/{name}.png"), frame)?;
            if matches!(name, "oracle" | "squad") {
                let mut view = weak.upgrade().ok_or("missing high-resolution view")?;
                view.set_uhd(true);
                scene.advance_at(&mut renderer, Instant::now());
                let uhd = scene.draw_prepared_scaled(&mut renderer, 3.)?;
                assert_eq!(xrack_assets::decode_png(uhd)?.size, [3840, 2160]);
                std::fs::write(format!("{path}/{name}-4K.png"), uhd)?;
                view.set_uhd(false);
            }
        }
        Ok(())
    };
    let pointer = |ui: &mut UiDriver<ironwood_ui::Ironwood>, button, at| -> Result<(), String> {
        for phase in [ContactPhase::Down, ContactPhase::Up] {
            ui.dispatch_pointer_event(PointerStep {
                contact: 1,
                device: PointerDevice::Mouse,
                button,
                phase,
                at,
            })?;
        }
        Ok(())
    };
    let advance = |ui: &mut UiDriver<ironwood_ui::Ironwood>, ticks| {
        for _ in 0..ticks {
            ui.advance_frame(std::time::Duration::from_millis(50));
        }
    };
    let names = |ui: &UiDriver<ironwood_ui::Ironwood>| {
        ui.component()
            .get_commands()
            .into_iter()
            .map(|c| c.title)
            .collect::<Vec<_>>()
    };
    assert!(
        !names(&ui)
            .iter()
            .any(|s| matches!(s.as_str(), "Worker" | "Build" | "Barracks" | "Forge"))
    );
    card(&mut ui, 7)?;
    assert_eq!(ui.component().get_command_title(), "Skill points   1");
    capture("skills")?;
    card(&mut ui, 0)?;
    assert_eq!(ui.component().get_points(), 0);
    ui.click("key-2");
    assert!(!ui.component().get_hero_selected());
    assert!(names(&ui).contains(&"Build".into()));
    pointer(&mut ui, ContactButton::Secondary, [342., 296.])?;
    advance(&mut ui, 190);
    assert!(ui.component().get_gold() >= 205);
    card(&mut ui, 7)?;
    assert_eq!(ui.component().get_command_title(), "Build menu");
    capture("build")?;
    card(&mut ui, 0)?;
    pointer(&mut ui, ContactButton::Primary, [692., 429.])?;
    advance(&mut ui, 190);
    pointer(&mut ui, ContactButton::Primary, [692., 405.])?;
    assert_eq!(
        ui.component().get_portrait(),
        7,
        "{}",
        ui.component().get_hint()
    );
    assert!(names(&ui).contains(&"Tech".into()));
    capture("barracks")?;
    card(&mut ui, 4)?;
    capture("research")?;
    card(&mut ui, 4)?;
    advance(&mut ui, 125);
    assert!(
        ui.component().get_hint().contains("Runecraft"),
        "{}",
        ui.component().get_hint()
    );
    card(&mut ui, 11)?;
    card(&mut ui, 3)?;
    advance(&mut ui, 90);
    assert!(
        ui.component().get_has_companion(),
        "{}",
        ui.component().get_hint()
    );
    ui.click("companion-select");
    assert!(ui.component().get_frost());
    assert_eq!(ui.component().get_portrait(), 18);
    card(&mut ui, 7)?;
    card(&mut ui, 1)?;
    card(&mut ui, 9)?;
    advance(&mut ui, 3);
    assert!(
        ui.component()
            .get_figures()
            .iter()
            .any(|f| f.kind == 18 && f.warded)
    );
    assert_eq!(ui.component().get_energy(), 1.);
    assert!(ui.component().get_mana_two() < 0.7);
    assert!(ui.component().get_surges().len() >= 2);
    capture("oracle")?;
    advance(&mut ui, 15);
    assert!(!ui.component().get_effects().iter().any(|fx| fx.kind == 7));
    assert!(
        !ui.component().get_surges().is_empty(),
        "Ward retired with its cast burst"
    );
    capture("ward")?;
    ui.click("key-1");
    assert!(ui.component().get_mixed());
    let count = ui
        .component()
        .get_figures()
        .iter()
        .filter(|f| f.chosen)
        .count();
    pointer(&mut ui, ContactButton::Primary, [645., 630.])?;
    assert!(!ui.component().get_frost());
    assert_eq!(
        ui.component()
            .get_figures()
            .iter()
            .filter(|f| f.chosen)
            .count(),
        count
    );
    assert!(
        ui.component()
            .get_commands()
            .iter()
            .any(|c| c.title == "Starfall" && c.ready)
    );
    capture("squad")?;
    let member = ui.component().get_roster()[1].kind;
    pointer(&mut ui, ContactButton::Primary, [340., 603.])?;
    assert_eq!(ui.component().get_portrait(), member);
    assert!(ui.component().get_roster().is_empty());
    Ok(())
}

#[test]
fn configure_a_mirrored_skirmish_before_the_clock_runs() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{Size, UiDriver};
    let (game, _scope) = ironwood_game::lobby(false);
    let weak = game.as_weak();
    let mut ui = UiDriver::headless(game, Size::new(1280., 720.));
    assert!(ui.component().get_setup());
    ui.click("map-forest");
    ui.click("bot-hard");
    ui.advance_frame(std::time::Duration::from_millis(100));
    assert_eq!(ui.component().get_world_time(), 0.);
    assert_eq!(ui.component().get_bot_choice(), 3);
    assert_eq!(ui.component().get_arena_choice(), 1);
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut capture = |name: &str| -> Result<(), Box<dyn std::error::Error>> {
        let mut scene = PreviewScene::new(Box::new(weak.upgrade().ok_or("lost setup")?));
        scene.set_simulation_paused(true);
        let frame = scene.render(&mut renderer)?;
        assert_eq!(xrack_assets::decode_png(frame)?.size, [1280, 720]);
        if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::write(format!("{path}/{name}.png"), frame)?;
        }
        Ok(())
    };
    ui.click("house-west");
    ui.click("house-east");
    ui.click("house-east");
    assert_eq!(ui.component().get_own_house(), "Wind Court");
    assert_eq!(ui.component().get_other_house(), "Molten Oath");
    capture("lobby")?;
    ui.click("map-forest");
    ui.click("start-match");
    assert!(!ui.component().get_setup());
    assert!(ui.component().get_raid().contains("Hard"));
    assert_eq!(ui.component().get_treasury(), "6 / 9");
    ui.advance_frame(std::time::Duration::from_millis(100));
    capture("forest")?;
    ui.click("key-contracts");
    assert!(ui.component().get_journal());
    assert!(ui.component().get_contracts().contains("Cart"));
    capture("missions")?;
    ui.click("key-contracts");
    ui.click("idle-worker");
    assert_eq!(ui.component().get_portrait(), 1);
    Ok(())
}

fn point_click(
    ui: &mut xrack_testing::UiDriver<ironwood_ui::Ironwood>,
    button: xrack_testing::ContactButton,
    at: [f32; 2],
) -> Result<(), String> {
    use xrack_testing::{ContactPhase, PointerDevice, PointerStep};
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        ui.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Mouse,
            contact: 1,
            button,
            phase,
            at,
        })?;
    }
    Ok(())
}
fn project(ui: &xrack_testing::UiDriver<ironwood_ui::Ironwood>, x: f64, z: f64) -> [f32; 2] {
    let v = ui.component();
    [
        (640. + (x - v.get_pan_x()) * 45. * v.get_zoom()) as f32,
        (360. + (z - v.get_pan_z()) * v.get_ground_px() * v.get_zoom()) as f32,
    ]
}

#[test]
fn trained_workers_leave_for_the_mine_and_slots_refund_the_right_cost()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{ContactButton, Size, UiDriver};
    let tape = std::env::temp_dir().join(format!("field-{}.iw", std::process::id()));
    let (app, scope) = ironwood_game::play(false, None, Some(18), Some(&tape))?;
    let mut ui = UiDriver::headless(app, Size::new(1280., 720.));
    let mine = project(&ui, -20.35, 0.);
    point_click(&mut ui, ContactButton::Primary, mine)?;
    assert_eq!(ui.component().get_selection(), "Gold mine");
    assert!(ui.component().get_commands().is_empty());
    ui.click("key-base");
    let mine = project(&ui, -20.35, 0.);
    point_click(&mut ui, ContactButton::Secondary, mine)?;
    assert!(ui.component().get_hint().contains("mine gold"));
    for _ in 0..3 {
        card(&mut ui, 0)?;
    }
    for _ in 0..38 {
        ui.advance_frame(std::time::Duration::from_millis(50));
    }
    let queue = ui.component().get_recruits();
    assert_eq!(queue.len(), 3);
    assert!(queue[0].ratio > 0.4);
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        let mut scene = PreviewScene::new(Box::new(
            ui.component().as_weak().upgrade().ok_or("no game")?,
        ));
        scene.set_simulation_paused(true);
        let mut gpu = pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        std::fs::write(format!("{dir}/field.png"), scene.render(&mut gpu)?)?;
    }
    point_click(&mut ui, ContactButton::Primary, [825., 608.])?;
    assert_eq!(ui.component().get_recruits().len(), 2);
    assert_eq!(ui.component().get_recruits()[0].ratio, queue[0].ratio);
    assert_eq!(ui.component().get_gold(), 135);
    assert!(ui.component().get_rally_x() > 0.);
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::copy(&tape, format!("{dir}/field.iw"))?;
    }
    for _ in 0..190 {
        ui.advance_frame(std::time::Duration::from_millis(50));
    }
    assert!(ui.component().get_gold() > 135);
    assert!(ui.component().get_recruits().is_empty());
    drop((ui, scope));
    std::fs::remove_file(&tape)?;
    Ok(())
}

#[test]
fn altar_recruits_a_third_hero_and_unlocks_the_tier_card() -> Result<(), Box<dyn std::error::Error>>
{
    use std::time::Duration;
    use xrack_testing::{ContactButton, Size, UiDriver};
    let target = std::env::temp_dir().join(format!("altar-{}.iw", std::process::id()));
    let (app, scope) = ironwood_game::play(false, None, Some(48), Some(&target))?;
    let weak = app.as_weak();
    let mut ui = UiDriver::headless(app, Size::new(1280., 720.));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut save = |name: &str| -> Result<(), Box<dyn std::error::Error>> {
        let mut scene = PreviewScene::new(Box::new(weak.upgrade().ok_or("no game")?));
        scene.set_simulation_paused(true);
        let pixels = scene.render(&mut gpu)?;
        if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::write(format!("{dir}/{name}.png"), pixels)?;
        }
        Ok(())
    };
    let step = |u: &mut UiDriver<ironwood_ui::Ironwood>, n| {
        for _ in 0..n {
            u.advance_frame(Duration::from_millis(50));
        }
    };
    ui.click("key-2");
    let mine = project(&ui, -20.35, 0.);
    point_click(&mut ui, ContactButton::Secondary, mine)?;
    step(&mut ui, 220);
    ui.click("key-2");
    card(&mut ui, 7)?;
    card(&mut ui, 3)?;
    let plot = project(&ui, -11.3, 4.2);
    point_click(&mut ui, ContactButton::Primary, plot)?;
    step(&mut ui, 165);
    assert_eq!(
        ui.component().get_altars().len(),
        1,
        "{}",
        ui.component().get_hint()
    );
    ui.click("key-2");
    let tree = project(&ui, -18.6, 4.2);
    point_click(&mut ui, ContactButton::Secondary, tree)?;
    ui.click("key-base");
    card(&mut ui, 1)?;
    step(&mut ui, 325);
    assert!(
        ui.component().get_stronghold().contains("Fortress"),
        "{}",
        ui.component().get_hint()
    );
    let plot = project(&ui, -11.3, 4.2);
    point_click(&mut ui, ContactButton::Primary, plot)?;
    assert_eq!(
        ui.component().get_portrait(),
        27,
        "{}",
        ui.component().get_hint()
    );
    save("altar")?;
    card(&mut ui, 0)?;
    step(&mut ui, 185);
    assert!(
        ui.component().get_has_ranger(),
        "{}",
        ui.component().get_hint()
    );
    ui.click("ranger-select");
    assert_eq!(ui.component().get_portrait(), 29);
    card(&mut ui, 7)?;
    card(&mut ui, 1)?;
    card(&mut ui, 11)?;
    card(&mut ui, 9)?;
    assert!(ui.component().get_conditions().contains("Fleetfoot"));
    save("ranger")?;
    drop(ui);
    drop(scope);
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::copy(&target, format!("{dir}/altar.iw"))?;
    }
    std::fs::remove_file(target)?;
    Ok(())
}

#[test]
fn retained_battle_hud_replays_and_replaces_changed_commands()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{Size, UiDriver};
    let (game, _session) = ironwood_game::battle_replay(96)?;
    let mut driver = UiDriver::headless(game, Size::new(1280., 720.));
    let make = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut reference = make()?;
    reference.set_subtree_geometry_enabled(false);
    let mut retained = make()?;
    for tick in 0..4 {
        if tick != 1 {
            driver.advance_frame(std::time::Duration::from_millis(50));
        }
        let draw = |r: &mut Renderer| {
            r.snapshot_prepared(
                driver.scene(),
                driver.layout().clone(),
                1280,
                720,
                1.,
                driver.input(),
            )
        };
        let before = retained.display_batch_stats();
        let expected = draw(&mut reference)?.rgba;
        let actual = draw(&mut retained)?.rgba;
        assert!(expected == actual, "different HUD pixels at frame {tick}");
        let after = retained.display_batch_stats();
        if tick == 1 {
            assert!(after.replayed_fill_stacks > before.replayed_fill_stacks);
            assert_eq!(after.recorded_fill_stacks, before.recorded_fill_stacks);
        } else {
            assert!(
                after.recorded_fill_stacks > before.recorded_fill_stacks,
                "no new commands at {tick}"
            );
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn interpolated_battle_dispatches_motion_and_instanced_markers()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{Size, UiDriver};
    let (mut game, _session) = ironwood_game::battle_replay(96)?;
    game.set_benchmark_windowed(true);
    game.set_benchmark_ticks(i64::MAX);
    let mut driver = UiDriver::headless(game, Size::new(1280., 720.));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for _ in 0..5 {
        driver.advance_frame(std::time::Duration::from_millis(50));
    }
    for _ in 0..3 {
        for dt in [16_666_666, 16_666_667, 16_666_667] {
            driver.advance_frame(std::time::Duration::from_nanos(dt));
            gpu.snapshot_prepared(
                driver.scene(),
                driver.layout().clone(),
                1280,
                720,
                1.,
                driver.input(),
            )?;
        }
    }
    if gpu.device.adapter_info().backend == wgpu::Backend::Metal {
        let stats = gpu.scene_draw_stats();
        assert!(stats.motion_dispatches > 0 && stats.interpolated_position_words > 0);
        assert!(stats.motion_track_reuses > 0);
        assert!(stats.motion_binding_reuses > 0);
        assert!(stats.motion_allocations > 0);
        assert!(stats.motion_allocations < stats.motion_dispatches * 2);
        assert!(stats.motion_keyframe_bytes > 0 && stats.motion_packet_bytes > 0);
        if std::env::var_os("XRACK_ATLAS_QUADS").is_none_or(|v| v != "0") {
            assert!(gpu.gpu_marker_instances() > 0);
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn skeletal_pages_match_cpu_palettes_across_ticks_and_repeated_samples()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{Size, UiDriver};
    let (mut game, _session) = ironwood_game::battle_replay(96)?;
    game.set_benchmark_windowed(true);
    game.set_benchmark_ticks(i64::MAX);
    let mut driver = UiDriver::headless(game, Size::new(1280., 720.));
    let make = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut reference = make()?;
    reference.use_cpu_joint_palettes()?;
    let mut animated = make()?;
    for _ in 0..6 {
        driver.advance_frame(std::time::Duration::from_millis(50));
    }
    for frame in 0..10 {
        if frame != 1 {
            driver.advance_frame(std::time::Duration::from_nanos(
                [16_666_666, 16_666_667, 16_666_667][frame % 3],
            ));
        }
        let draw = |gpu: &mut Renderer| {
            gpu.snapshot_prepared(
                driver.scene(),
                driver.layout().clone(),
                1280,
                720,
                1.,
                driver.input(),
            )
        };
        let a = draw(&mut reference)?.rgba;
        let b = draw(&mut animated)?.rgba;
        assert_eq!(a.len(), b.len());
        // Cross-device f32 contraction can move isolated edge samples.
        let mut changed = 0;
        let mut large = 0;
        for (left, right) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
            if left != right {
                changed += 1;
                large += usize::from(left.iter().zip(right).any(|(x, y)| x.abs_diff(*y) > 8));
            }
        }
        assert!(
            changed <= 92 && large <= 9,
            "frame {frame}: {changed} changed pixels, {large} above 8"
        );
    }
    assert_eq!(reference.scene_draw_stats().skeleton_dispatches, 0);
    if animated.device.adapter_info().backend == wgpu::Backend::Metal {
        let stats = animated.scene_draw_stats();
        assert!(
            stats.skeleton_dispatches > 0 && stats.skeleton_palettes > stats.skeleton_dispatches
        );
        assert!(stats.skeleton_hits > 0 && stats.skeleton_bytes > 0);
        assert!(animated.use_cpu_joint_palettes().is_err());
    }
    Ok(())
}
