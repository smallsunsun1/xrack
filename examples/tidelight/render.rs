//! Check sequential renders against the live playhead with a persistent renderer.
use super::*;
use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};

fn distance(before: &[u8], after: &[u8]) -> usize {
    assert_eq!(before.len(), after.len());
    before
        .chunks_exact(4)
        .zip(after.chunks_exact(4))
        .filter(|(a, b)| {
            a[..3]
                .iter()
                .zip(&b[..3])
                .any(|(&x, &y)| x.abs_diff(y) > 20)
        })
        .count()
}

#[test]
fn retained_window_renders_scrubbing_costumes_pause_and_live_simulation() -> Result<()> {
    let mut h = Harbor::load()?;
    h.quiet = true;
    let player = h.player.clone();
    let stage = h.stage.clone();
    let host = mount(h, "en-US", false)?;
    let weak = host.ui.as_weak();
    let mut scene = PreviewScene::new(Box::new(host.ui));
    let mut ui = weak.upgrade().ok_or("Lost Tidelight host")?;
    let mut device = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .map_err(|e| e.to_string())?;
    let mut frame = || -> Result<Vec<u8>> {
        let snap = scene.snapshot_at_scale(&mut device, 1)?;
        assert_eq!(snap.rgba.len(), 1280 * 720 * 4);
        assert_eq!(player.simulated(), player.target());
        Ok(snap.rgba.to_vec())
    };
    let title = frame()?;
    ui.invoke_command("guide".into());
    let first = frame()?;
    assert!(distance(&title, &first) > 160_000);
    assert!(stage.borrow().stats.bone_matrices > 0);
    assert!(stage.borrow().stats.draws > 10);
    ui.invoke_command("outfit".into());
    let changed = frame()?;
    assert!(distance(&first, &changed) > 420);
    assert!(player.backend().is_some());
    assert_eq!(player.target(), 0);
    for _ in 0..12 {
        ui.emit_tick(0., false, false, false);
        frame()?;
    }
    assert_eq!(player.target(), 12);
    ui.invoke_command("pause".into());
    let paused = frame()?;
    assert_eq!(ui.get_mode(), Mode::Paused as i64);
    for _ in 0..4 {
        ui.invoke_update();
    }
    let held = frame()?;
    assert_eq!(player.target(), 12);
    assert_eq!(distance(&paused, &held), 0);
    ui.invoke_command("accept".into());
    ui.invoke_command("stats".into());
    let mut previous = changed;
    for chapter in 0..3 {
        assert_eq!(ui.get_chapter(), chapter);
        for i in 0..820 {
            if ui.get_mode() != Mode::Active as i64 {
                break;
            }
            ui.invoke_update();
            if i % 55 == 0 {
                let live = frame()?;
                assert!(distance(&previous, &live) > 300);
                previous = live;
                assert!(ui.get_error_text().is_empty(), "{}", ui.get_error_text());
            }
        }
        assert!(ui.get_level_gold() >= ui.get_quota());
        assert!(ui.get_level_gold() <= ui.get_available());
        if chapter < 2 {
            assert_eq!(ui.get_mode(), Mode::Clear as i64);
            frame()?;
            ui.invoke_command("accept".into());
            frame()?;
            assert_eq!(player.simulated(), 0);
        }
    }
    assert_eq!(ui.get_mode(), Mode::Won as i64);
    assert_eq!(ui.get_lifetime_gold(), 48);
    assert_eq!(ui.get_medals(), 3);
    assert!(ui.get_error_text().is_empty(), "{}", ui.get_error_text());
    assert!(distance(&title, &frame()?) > 250_000);
    ui.invoke_command("menu".into());
    frame()?;
    assert_eq!(player.simulated(), 0);
    Ok(())
}

#[test]
fn bridge_rehearsal_matches_live_and_baked_on_screen_after_scrubbing() -> Result<()> {
    use xrack::game::stage2d::Scene;
    let source = assets::Source::locate()?;
    let recipe = Scene::decode(&source.read("bridge.xrstage")?)?;
    let mut production =
        effects::stage2d::Production::open(recipe, fx::DeviceTier::Desktop, move |key| {
            source.read(key)
        })?;
    production.seek(64)?;
    let host = rehearsal::mount_stage(production, "zh-CN", std::path::Path::new("."), false, true)?;
    let weak = host.ui.as_weak();
    let mut view = PreviewScene::new(Box::new(host.ui));
    let mut ui = weak.upgrade().ok_or("No rehearsal UI")?;
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .map_err(|e| e.to_string())?;
    let mut frame =
        || -> Result<Vec<u8>> { Ok(view.snapshot_at_scale(&mut gpu, 1)?.rgba.to_vec()) };
    let reference = frame()?;
    ui.emit_intent("take".into());
    assert!(ui.get_baked_stage());
    for _ in 0..40 {
        ui.emit_intent("forward".into());
    }
    assert!(distance(&reference, &frame()?) > 1300);
    for _ in 0..40 {
        ui.emit_intent("back".into());
    }
    assert_eq!(ui.get_stage_tick(), 64);
    assert_eq!(distance(&reference, &frame()?), 0);
    ui.emit_intent("take".into());
    assert_eq!(distance(&reference, &frame()?), 0);
    assert!(ui.get_error_text().is_empty());
    Ok(())
}

#[test]
fn campaign_tiers_select_the_actual_device_backend_and_change_presentation() -> Result<()> {
    let source = assets::Source::locate()?;
    let mut device = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .map_err(|e| e.to_string())?;
    let mut images = vec![];
    for tier in fx::DeviceTier::ALL {
        let mut game = Harbor::open(&source, tier)?;
        game.enter(0, false)?;
        control(&mut game, 75)?;
        let player = game.player.clone();
        let host = mount(game, "en-US", false)?;
        assert_eq!(host.ui.get_fx_tier(), tier.label());
        let mut view = PreviewScene::new(Box::new(host.ui));
        images.push(view.snapshot_at_scale(&mut device, 1)?.rgba.to_vec());
        let backend = player.backend().ok_or("No live player after submission")?;
        if tier == fx::DeviceTier::MobileCpu {
            assert_eq!(backend, effects::Backend::Host);
        } else {
            assert!(matches!(
                backend,
                effects::Backend::Compute | effects::Backend::Host
            ));
        }
    }
    assert_ne!(images[0], images[1]);
    assert_ne!(images[1], images[2]);
    Ok(())
}
