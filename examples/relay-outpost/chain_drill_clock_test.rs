use chain_drill_ui::ChainDrill;
use std::time::{Duration, Instant};
use xrack_interpreter::{HostValue, Program};
use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};

#[test]
fn stepping_a_paused_chain_preserves_each_attack_tick_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let path = "examples/relay-outpost/chain-drill.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("chain-drill.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let live = program.create("ChainDrill")?;
    let mut native = ChainDrill::new();
    let mut scenes = [
        PreviewScene::new(Box::new(native.as_weak().upgrade().unwrap())),
        PreviewScene::new(Box::new(live.clone())),
    ];
    for scene in &mut scenes {
        scene.set_simulation_paused(true);
        scene.advance(&mut renderer);
    }
    // Start a clock while paused, just as the preview would from a click.
    for input in ["light", "heavy"] {
        assert!(native.invoke_request(input.into()));
        assert_eq!(
            live.invoke("request", &[HostValue::String(input.into())])?,
            Some(true.into())
        );
    }
    let now = Instant::now();
    for scene in &mut scenes {
        scene.advance_at(&mut renderer, now);
        assert_eq!(scene.game_clocks().collect::<Vec<_>>(), [(0, 30, 1.0)]);
    }
    for tick in 1..=13 {
        let redraw = now + Duration::from_secs(tick);
        for scene in &mut scenes {
            scene.advance_at(&mut renderer, redraw);
            assert_eq!(scene.game_clocks().next().unwrap().0, tick as i64 - 1);
            let duration = scene.next_game_step().ok_or("missing active game clock")?;
            scene.step_simulation(duration);
            scene.advance_at(&mut renderer, redraw);
            scene.advance_at(&mut renderer, redraw + Duration::from_millis(120));
            assert_eq!(scene.game_clocks().next().unwrap().0, tick as i64);
        }
        for (name, expected) in [
            ("age", native.get_age().into()),
            ("move", native.get_move().into()),
            ("phase", native.get_phase().into()),
            ("queued", native.get_queued().into()),
            ("hits", native.get_hits().into()),
            ("hull", native.get_hull().into()),
        ] {
            assert_eq!(live.get(name)?, expected, "{name} at tick {tick}");
        }
        if tick == 4 {
            assert_eq!(native.get_hits(), 1);
            assert_eq!(native.get_queued(), "heavy");
        }
        if tick == 8 {
            assert_eq!(native.get_move(), "surge");
            assert_eq!(native.get_age(), 0);
        }
    }
    assert_eq!(native.get_hits(), 2);
    assert_eq!(native.get_hull(), 8);
    for scene in &mut scenes {
        assert!(!scene.draw_prepared(&mut renderer)?.is_empty());
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}
