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
    assert_eq!(driver.component().get_season(), "白昼");
    driver.click("key-audio");
    for _ in 0..1630 {
        driver.advance_frame(std::time::Duration::from_millis(50));
    }
    assert_eq!(driver.component().get_season(), "夜幕");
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
            if name == "oracle" {
                let mut view = weak.upgrade().ok_or("missing high-resolution view")?;
                view.set_uhd(true);
                scene.advance_at(&mut renderer, Instant::now());
                let uhd = scene.draw_prepared_scaled(&mut renderer, 3.)?;
                assert_eq!(xrack_assets::decode_png(uhd)?.size, [3840, 2160]);
                std::fs::write(format!("{path}/oracle-4K.png"), uhd)?;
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
            .any(|s| matches!(s.as_str(), "工匠" | "建造" | "兵营" | "锻造"))
    );
    card(&mut ui, 7)?;
    assert_eq!(ui.component().get_command_title(), "技能点   1");
    capture("skills")?;
    card(&mut ui, 0)?;
    assert_eq!(ui.component().get_points(), 0);
    ui.click("key-2");
    assert!(!ui.component().get_hero_selected());
    assert!(names(&ui).contains(&"建造".into()));
    pointer(&mut ui, ContactButton::Secondary, [342., 296.])?;
    advance(&mut ui, 190);
    assert!(ui.component().get_gold() >= 205);
    card(&mut ui, 7)?;
    assert_eq!(ui.component().get_command_title(), "建造目录");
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
    assert!(names(&ui).contains(&"科技".into()));
    capture("barracks")?;
    card(&mut ui, 4)?;
    capture("research")?;
    card(&mut ui, 4)?;
    advance(&mut ui, 125);
    assert!(
        ui.component().get_hint().contains("符文学"),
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
    capture("oracle")?;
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
            .any(|c| c.title == "星落" && c.ready)
    );
    capture("squad")?;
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
    capture("lobby")?;
    ui.click("open-atelier");
    assert!(ui.component().get_editing());
    ui.click("atelier-grid");
    ui.click("atelier-tree");
    assert_eq!(ui.component().get_draft_tool(), 1);
    capture("workshop")?;
    ui.click("atelier-route");
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep};
    for (phase, at) in [
        (ContactPhase::Down, [355., 364.]),
        (ContactPhase::Move, [620., 364.]),
        (ContactPhase::Up, [620., 364.]),
    ] {
        ui.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Mouse,
            contact: 1,
            button: ContactButton::Primary,
            phase,
            at,
        })?;
    }
    assert!(
        ui.component().get_draft_detail().contains("路径长度"),
        "{}",
        ui.component().get_draft_note()
    );
    capture("workshop-route")?;
    let stroke = |ui: &mut UiDriver<ironwood_ui::Ironwood>, a, b| -> Result<(), String> {
        for (phase, at) in [
            (ContactPhase::Down, a),
            (ContactPhase::Move, b),
            (ContactPhase::Up, b),
        ] {
            ui.dispatch_pointer_event(PointerStep {
                device: PointerDevice::Mouse,
                contact: 1,
                button: ContactButton::Primary,
                phase,
                at,
            })?;
        }
        assert!(
            !ui.component().get_draft_error(),
            "{}",
            ui.component().get_draft_note()
        );
        Ok(())
    };
    ui.click("tab-terrain");
    ui.click("brush-raise");
    stroke(&mut ui, [330., 380.], [385., 363.])?;
    ui.click("brush-road");
    stroke(&mut ui, [271., 374.], [450., 373.])?;
    ui.click("brush-water");
    ui.click("radius-down");
    ui.click("radius-down");
    stroke(&mut ui, [435., 352.], [435., 379.])?;
    ui.click("brush-bridge");
    stroke(&mut ui, [410., 367.], [460., 367.])?;
    capture("terrain-editor")?;
    ui.click("tab-rules");
    ui.click("cd-dec");
    assert!(ui.component().get_studio_info().contains("8.0"));
    capture("skill-editor")?;
    ui.click("tab-assets");
    stroke(&mut ui, [1080., 149.], [361., 369.])?;
    capture("library")?;
    ui.click("tab-tree");
    capture("hierarchy")?;
    ui.click("atelier-play");
    assert!(ui.component().get_ground_mesh().is_loaded());
    capture("terrain-game")?;
    ui.click("key-r");
    ui.click("open-atelier");
    ui.click("atelier-back");
    assert!(!ui.component().get_editing());
    ui.click("map-forest");
    ui.click("start-match");
    assert!(!ui.component().get_setup());
    assert!(ui.component().get_raid().contains("困难"));
    assert_eq!(ui.component().get_treasury(), "6 / 9");
    ui.advance_frame(std::time::Duration::from_millis(100));
    capture("forest")?;
    ui.click("key-contracts");
    assert!(ui.component().get_journal());
    assert!(ui.component().get_contracts().contains("矿车"));
    capture("missions")?;
    ui.click("key-contracts");
    ui.click("idle-worker");
    assert_eq!(ui.component().get_portrait(), 1);
    Ok(())
}
