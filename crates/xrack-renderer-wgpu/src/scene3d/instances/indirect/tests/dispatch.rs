use super::*;
use crate::{
    FeatureResources, RenderFeatureGraph, RenderFeaturePlugin, SceneExtensionRender,
    register_render_plugin,
};

struct Test(wgpu::Buffer);
impl RenderFeaturePlugin for Test {
    fn declare(&self, g: &mut RenderFeatureGraph) -> std::result::Result<(), String> {
        let seed = "@group(0) @binding(0) var<storage,read_write> dst:array<u32>; @compute @workgroup_size(64) fn run(@builtin(local_invocation_index) i:u32){dst[i]=i+2u;}";
        let update = "@group(0) @binding(0) var<storage,read> src:array<u32>; @group(0) @binding(1) var<storage,read_write> dst:array<u32>; @compute @workgroup_size(64) fn run(@builtin(local_invocation_index) i:u32){dst[i]=src[i]*3u;}";
        for name in ["head", "mid", "tail", "unused"] {
            g.storage_slice(name, 256)?;
        }
        g.dispatch_wgsl("unused", seed, "run", &[(0, "unused")], [1; 3], 1)?;
        g.dispatch_wgsl("seed", seed, "run", &[(0, "head")], [1; 3], 1)?;
        g.dispatch_wgsl(
            "multiply",
            update,
            "run",
            &[(0, "head"), (1, "mid")],
            [1; 3],
            1,
        )?;
        g.dispatch_wgsl(
            "again",
            update,
            "run",
            &[(0, "mid"), (1, "tail")],
            [1; 3],
            1,
        )?;
        g.scratch_limit(512);
        g.color("read", &["tail"], false)
    }
    fn execute(
        &self,
        _: &str,
        ctx: &mut SceneExtensionRender<'_>,
        resources: FeatureResources<'_>,
    ) -> std::result::Result<(), String> {
        assert_eq!(resources.scratch_bytes(), 512);
        let result = resources.storage_binding("tail")?;
        ctx.encoder
            .copy_buffer_to_buffer(result.buffer, 0, &self.0, 0, 256);
        Ok(())
    }
}

#[test]
#[ignore = "requires an adapter"]
fn render_feature_declared_dispatch_owns_bindings_culls_and_splits_aliases() -> Result<()> {
    let mut renderer = setup()?;
    let read = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let _registered = register_render_plugin("test/managed-prepare", Test(read.clone()))?;
    let mut root = scene(16, false);
    root.children_mut()[0].write_inputs([
        ("cache-rendering", xrack_runtime::PropertyValue::Bool(false)),
        (
            "render-extensions",
            xrack_runtime::PropertyValue::StringList(std::rc::Rc::new(vec![
                "test/managed-prepare".into(),
            ])),
        ),
    ]);
    for _ in 0..2 {
        let (image, report) =
            crate::rdg::capture(|| renderer.snapshot(&root, 640, 360, 1., &Interaction::default()));
        image?;
        assert!(report.issues.is_empty(), "{:?}", report.issues);
        let (_, frame) = report
            .graphs
            .iter()
            .find(|(s, _)| s == "frame attachments")
            .ok_or("missing frame capture")?;
        let tail = frame
            .passes
            .iter()
            .find(|p| p.name == "again")
            .ok_or("missing tail dispatch")?;
        let predecessor = if crate::rdg::adaptive() {
            "seed"
        } else {
            "multiply"
        };
        let first = frame
            .passes
            .iter()
            .find(|p| p.name == predecessor)
            .ok_or("missing producer")?;
        assert!(tail.dependencies.contains(&first.index));
        let batches = report
            .events
            .iter()
            .filter(|e| {
                e["type"] == "batch"
                    && e["passes"].as_array().is_some_and(|v| {
                        v.iter()
                            .any(|i| i == "seed" || i == "multiply" || i == "again")
                    })
            })
            .collect::<Vec<_>>();
        assert_eq!(batches.len(), if crate::rdg::adaptive() { 2 } else { 3 });
        assert_eq!(
            batches[0]["logical"],
            if crate::rdg::adaptive() { 2 } else { 1 }
        );
        assert!(batches.iter().all(|e| {
            !e["passes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "unused")
        }));
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |v| {
            let _ = tx.send(v);
        });
        renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        for (i, bytes) in read
            .slice(..)
            .get_mapped_range()?
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            assert_eq!(u32::from_le_bytes(*bytes), 9 * (i as u32 + 2));
        }
        read.unmap();
    }
    Ok(())
}

#[test]
#[ignore = "requires an adapter with ray tracing and temporal sampling"]
fn render_feature_ray_history_is_local_to_live_inputs() -> Result<()> {
    struct Source;
    impl crate::SceneRenderExtension for Source {}
    let selected = crate::register_scene_extension("test/live-input", Source)?;
    let unrelated = crate::register_scene_extension("test/other-view", Source)?;
    let mut r = setup()?;
    let mut root = scene(32, false);
    root.children_mut()[0].write_inputs([
        (
            "render-extensions",
            xrack_runtime::PropertyValue::StringList(std::rc::Rc::new(vec![
                "test/live-input".into(),
            ])),
        ),
        ("cache-rendering", xrack_runtime::PropertyValue::Bool(false)),
        ("multisampling", xrack_runtime::PropertyValue::Bool(false)),
        ("ray-tracing", xrack_runtime::PropertyValue::Bool(true)),
    ]);
    let input = Interaction::default();
    let mut first = None;
    for (i, expected) in [false, true, true, false, true, false, true, false]
        .into_iter()
        .enumerate()
    {
        match i {
            2 => unrelated.invalidate(),
            3 => selected.invalidate(),
            5 => {
                root.children_mut()[0].write_input("render-extension-revision", 7_i64);
            }
            7 => {
                r.trim_render_caches();
                assert_eq!(r.scene3d.ray_working_bytes(), (0, 0));
            }
            _ => {}
        }
        let before = r.scene_draw_stats();
        let image = r.snapshot(&root, 640, 360, 1., &input)?;
        let after = r.scene_draw_stats();
        assert_eq!(
            after.ray_frames - before.ray_frames,
            1,
            "no explicit ray frame {i}"
        );
        assert_eq!(
            after.ray_history_frames > before.ray_history_frames,
            expected,
            "history on frame {i}"
        );
        if i == 0 {
            first = Some(image.rgba);
        } else if !expected {
            let delta = first
                .as_ref()
                .unwrap()
                .iter()
                .zip(&image.rgba)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert_eq!(
                delta, 0,
                "fresh history produced different pixels on frame {i}"
            );
        }
    }
    Ok(())
}
