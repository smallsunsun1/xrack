//! Replay the inventory example with its real field editors and delegates.
//! Compare the same model edits and final pixels across builds. The timer
//! ends at Metal/Vulkan completion and excludes presentation to a window.
use super::frame_benchmark_support::{SCALE, milliseconds, offscreen_target, percentiles};
use records_ui::{RecordTableDemo, StockRow};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};
use xrack_layout::{EditAction, EditSource, Interaction, Size};
use xrack_renderer_wgpu::{RenderDevice, Renderer};
use xrack_runtime::{Component, FocusRequests, Orientation};

const WARMUP: usize = 30;
const FRAMES: usize = 180;
const ROWS: usize = 10_000;
const CYCLE: usize = 6;

#[test]
#[ignore = "manual full-frame inventory application benchmark"]
fn scroll_and_edit_inventory() -> Result<(), Box<dyn std::error::Error>> {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    let viewport = Size::new(760., 330.);
    let target = offscreen_target(&renderer, viewport, "Inventory");
    let mut input = Interaction::default();
    let requests = FocusRequests::default();
    let _scope = requests.enter();
    let mut prepare = Vec::with_capacity(FRAMES);
    let mut frame = Vec::with_capacity(FRAMES);
    let mut submit = Vec::with_capacity(FRAMES);
    let mut wait = Vec::with_capacity(FRAMES);
    let start = Instant::now();
    let mut app = RecordTableDemo::new();
    app.set_editing_tools(true);
    app.set_pinned(1);
    app.set_records(
        (0..ROWS)
            .map(|row| StockRow {
                name: format!("Device {row:05}"),
                owner: format!("Team {row}"),
                units: (row % 100) as i64,
                available: row % 3 != 0,
                load: (row % 20) as f64 / 20.,
            })
            .collect(),
    );
    let model = app.model_records();
    let (mut scene, mut layout) =
        renderer.prepare_scene(&app, app.render_shared(), viewport, &input);
    let draw = |renderer: &mut Renderer,
                scene: &xrack_runtime::Node,
                layout: &xrack_layout::LayoutNode,
                input: &Interaction| {
        renderer.draw_with_layout(scene, layout, &target, SCALE as f32, input)
    };
    draw(&mut renderer, &scene, &layout, &input)?;
    complete(&renderer)?;
    let first = milliseconds(start.elapsed());
    let mut commits = 0;
    let mut max_rows = 0;
    let mut edited_frames = 0;
    for step in 0..WARMUP + FRAMES {
        let index = step / CYCLE + 2;
        let begin = Instant::now();
        if step % CYCLE == 0 {
            app.invoke_start_edit(index as i64, 1);
            input.apply_focus_requests(&scene, &layout, requests.drain());
            assert!(input.edit_text(
                &mut app,
                &scene,
                EditAction::ReplaceAll("Owner draft"),
                EditSource::Atomic,
                begin
            ));
        }
        let mut row = model.row(index).ok_or("missing stock row")?;
        row.units = 200 + step as i64;
        assert!(model.set_row(index, row));
        assert!(input.accessibility_scroll_to(
            &layout,
            &[0, 1],
            Orientation::Vertical,
            6. * (step + 1) as f32
        ));
        if step % CYCLE == CYCLE - 1 {
            assert!(input.commit_table_edit(&mut app, &scene));
            commits += 1;
        }
        (scene, layout) = renderer.prepare_scene(&app, app.render_shared(), viewport, &input);
        input.reconcile(&scene, &layout);
        let prepared = Instant::now();
        draw(&mut renderer, &scene, &layout, &input)?;
        let submitted = Instant::now();
        complete(&renderer)?;
        let completed = Instant::now();
        if step >= WARMUP {
            prepare.push(milliseconds(prepared - begin));
            submit.push(milliseconds(submitted - prepared));
            wait.push(milliseconds(completed - submitted));
            frame.push(milliseconds(completed - begin));
        }
        let table = scene.find("stock").ok_or("missing inventory table")?;
        max_rows = max_rows.max(table.children.len());
        let row = model.row(index).ok_or("missing edited row")?;
        assert_eq!(row.units, 200 + step as i64);
        if step % CYCLE == CYCLE - 1 {
            assert_eq!(row.owner, "Owner draft");
        } else {
            let focus = input.focused.as_ref().ok_or("editor lost focus")?;
            assert_eq!(focus.row_key, model.row_key(index));
            assert!(input.table_cell_editing(&focus.path));
            assert_eq!(
                input.editor_value(scene.at_path(&focus.path).ok_or("unmounted editor")?),
                "Owner draft"
            );
            edited_frames += 1;
        }
    }
    assert_eq!(commits * CYCLE, WARMUP + FRAMES);
    assert_eq!(edited_frames + commits, WARMUP + FRAMES);
    assert!(max_rows <= 20);
    let snapshot = renderer.snapshot_prepared(
        &scene,
        layout,
        target.width(),
        target.height(),
        SCALE as f32,
        &input,
    )?;
    let mut hash = DefaultHasher::new();
    snapshot.rgba.hash(&mut hash);
    let info = renderer.adapter.get_info();
    println!(
        "{}",
        serde_json::json!({
            "mode":"inventory","adapter":info.name,"backend":format!("{:?}",info.backend),
            "frames":FRAMES,"warmup":WARMUP,"rows":ROWS,"max_rows":max_rows,
            "commits":commits,"edited_frames":edited_frames,"pixels":hash.finish(),
            "first_ms":first, "prepare_ms":percentiles(prepare), "submit_ms":percentiles(submit),
            "wait_ms":percentiles(wait),"total_ms":percentiles(frame)
        })
    );
    Ok(())
}

fn complete(renderer: &Renderer) -> Result<(), wgpu::PollError> {
    renderer.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(10)),
    })?;
    Ok(())
}
