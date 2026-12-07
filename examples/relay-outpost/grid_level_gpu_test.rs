use std::time::Duration;

use grid_defense_ui::GridDefense;
use xrack_interpreter::Program;
use xrack_layout::Interaction;
use xrack_renderer_wgpu::Renderer;
use xrack_runtime::{Component, Value};

#[test]
fn an_edited_wall_changes_the_same_2d_and_3d_pixels_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    const WIDTH: usize = 768;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = GridDefense::new();
    let classic = aot.invoke_current_map();
    assert!(aot.invoke_apply_map(classic.clone()));
    let map = classic.replacen("S . . . . . . G", "S . . . . # . G", 1);
    assert_ne!(map, classic);

    let mut draw = |component: &dyn Component| {
        renderer
            .snapshot_at(
                &component.render_shared(),
                WIDTH as u32,
                530,
                1.0,
                &Interaction::default(),
                Duration::ZERO,
            )
            .map(|frame| frame.rgba)
    };
    let original = draw(&aot)?;
    assert!(aot.invoke_apply_map(map.clone()));
    let authored = draw(&aot)?;

    let ui = "examples/relay-outpost/grid-defense.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("grid-defense.xr"), ui, Default::default())?;
    let live = Program::from_module(&preview.module)?.create("GridDefense")?;
    assert_eq!(
        live.invoke("apply-map", &[Value::String(map)])?,
        Some(true.into())
    );
    let interpreted = draw(&live)?;

    for (left, top, right, bottom) in [(24, 86, 374, 328), (390, 86, 744, 328)] {
        let mut changed = 0;
        for y in top..bottom {
            let row = (y * WIDTH + left) * 4..(y * WIDTH + right) * 4;
            assert_eq!(&authored[row.clone()], &interpreted[row.clone()]);
            changed += original[row.clone()]
                .chunks_exact(4)
                .zip(authored[row].chunks_exact(4))
                .filter(|(before, after)| before != after)
                .count();
        }
        assert!(
            changed > 100,
            "the edited wall did not change the viewport at x={left}"
        );
    }
    Ok(())
}
