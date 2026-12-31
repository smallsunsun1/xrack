//! In-memory replay of managed programs. The snapshot owns declarations,
//! WGSL, binding descriptors and the upload values at capture time. Imports,
//! output handles, timing tickets, heaps and command buffers are never saved.
use super::*;

#[derive(Clone)]
pub struct GraphReplay {
    graph: FrameGraph,
    plan: Plan,
    offload: Vec<usize>,
    primary: Vec<usize>,
    budget: GraphBudget,
}

impl OverlapArena {
    /// Capture the next submission. Supply imports again at replay time.
    pub fn snapshot(&self) -> Result<GraphReplay, String> {
        let mut graph = self.arena.declarations();
        let plan = self.arena.plan();
        if plan
            .passes
            .iter()
            .any(|p| graph.tasks[p.index].program.is_none() || p.recorded)
        {
            return Err("replay requires fully registered, unrecorded commands".into());
        }
        self.io.capture_uploads(&mut graph)?;
        Ok(GraphReplay {
            graph,
            plan: plan.clone(),
            offload: self.compute_candidates().collect(),
            primary: self.primary_kernels().collect(),
            budget: self.budget,
        })
    }
}

impl GraphReplay {
    /// The original, lowered graph including all queue joins and slot cuts.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Execute exactly the saved task order and producer set. Serial replays
    /// run the same lowered shaders on the primary lane. A comparison that
    /// requests an unavailable second queue fails before recording.
    pub fn submit(
        &self,
        renderer: &crate::Renderer,
        inputs: &[ImageInput<'_>],
        policy: QueuePolicy,
    ) -> Result<GraphSubmission, String> {
        if policy == QueuePolicy::Auto {
            return Err("choose an explicit queue policy for deterministic replay".into());
        }
        let spec = |&id: &usize| -> Result<ProducerSpec<'_>, String> {
            let (wgsl, grid) = self
                .graph
                .tasks
                .get(id)
                .and_then(Task::kernel)
                .ok_or("missing replay program")?;
            Ok(ProducerSpec {
                pass: id,
                wgsl,
                grid,
            })
        };
        let choice = automatic::Selection {
            plan: self.plan.clone(),
            async_kernels: self.offload.iter().map(spec).collect::<Result<_, _>>()?,
            primary: self.primary.iter().map(spec).collect::<Result<_, _>>()?,
        };
        let mut budget = self.budget;
        if policy == QueuePolicy::Serial {
            budget.compute = 0;
        }
        let mut exec = OverlapArena::prepare(
            renderer.compute.clone(),
            None,
            &self.graph,
            choice,
            budget,
            Some(policy),
        )?;
        exec.bind_all(inputs)?;
        if policy != QueuePolicy::Serial && (!exec.available() || self.offload.is_empty()) {
            return Err(
                "replay requires an available independent queue and copyable inputs".into(),
            );
        }
        event(|| {
            serde_json::json!({"type":"replay","order":self.plan.passes.iter().map(|p|p.index).collect::<Vec<_>>(),
            "compute":self.offload,"policy":format!("{policy:?}"),"inputs":inputs.len()})
        });
        exec.submit_and_extract(policy)
    }

    /// Compare every captured readback, including row packing and padding
    /// removal. Return the first changed logical byte with its pass label.
    pub fn compare(&self, expected: &Downloads, actual: &Downloads) -> Result<(), String> {
        let mut downloads = 0;
        for p in &self.plan.passes {
            let Some(Program::Transfer(t)) = &self.graph.tasks[p.index].program else {
                continue;
            };
            let Some(size) = t.download_size() else {
                continue;
            };
            downloads += 1;
            let (Some(before), Some(after)) = (expected.get(&p.index), actual.get(&p.index)) else {
                return Err(format!("missing download {} ({})", p.index, p.name));
            };
            if before.len() as u64 != size || after.len() as u64 != size {
                return Err(format!(
                    "download {} ({}) requires {size} bytes, received {} and {}",
                    p.index,
                    p.name,
                    before.len(),
                    after.len()
                ));
            }
            if let Some(i) = before.iter().zip(after).position(|(a, b)| a != b) {
                return Err(format!(
                    "download {} ({}) differs at byte {i}, expected {} and got {}",
                    p.index, p.name, before[i], after[i]
                ));
            }
        }
        if downloads == 0 || expected.len() != downloads || actual.len() != downloads {
            return Err("expected the complete, nonempty replay download set".into());
        }
        Ok(())
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires a GPU"]
fn rdg_replay_keeps_captured_uploads_and_validates_every_output() -> Result<(), String> {
    let r = crate::rdg::tests::renderer()?;
    let mut g = FrameGraph::default();
    let b = Kind::Buffer { bytes: 256 };
    let source = g.resource("source", b, false);
    let out = g.resource("filtered", b, false);
    let target = g.resource(
        "draw",
        Kind::Image {
            size: [8, 8],
            mips: 1,
            layers: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
        false,
    );
    let upload = g.upload_buffer("values", source, 0, vec![0; 256])?;
    g.storage_kernel("resolve","@group(0) @binding(0) var<storage,read_write> output:array<u32>;
        @group(0) @binding(1) var<storage,read> input:array<u32>;
        @compute @workgroup_size(64) fn main(@builtin(global_invocation_id)i:vec3u){output[i.x]=input[i.x]+1u;}",&[out,source],[1;3])?;
    let colors = [ColorOutput {
        plane: target.plane(0, 0),
        clear: Some(wgpu::Color::BLACK),
        blend: None,
        resolve: None,
    }];
    let shader="@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position)vec4f{return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);}
    @fragment fn f()->@location(0) vec4f{return vec4f(1.);}";
    g.raster("independent", Raster::fullscreen(shader, "v", "f", &colors))?;
    let data = g.read_buffer("read generated", out, 0..256)?;
    let color = g.read_image("draw result", target.plane(0, 0))?;
    let mut exec = r.prepare_graph(&g, GraphBudget::default())?;
    exec.update_upload(upload, vec![7; 256])?;
    let snap = exec.snapshot()?;
    exec.update_upload(upload, vec![9; 256])?;
    exec.submit_managed(QueuePolicy::Serial)?;
    let changed = exec.take_readback().ok_or("no live output")?.wait()?;
    let run = |policy| -> Result<Downloads, String> {
        snap.submit(&r, &[], policy)?
            .readback
            .ok_or("no replay output")?
            .wait()
    };
    let reference = run(QueuePolicy::Serial)?;
    assert_eq!(reference[&data][0], 8);
    assert_eq!(changed[&data][0], 10);
    assert!(
        snap.compare(&reference, &changed)
            .unwrap_err()
            .contains("byte 0")
    );
    let mut truncated = reference.clone();
    truncated.get_mut(&color).unwrap().pop();
    assert!(snap.compare(&truncated, &truncated).is_err());
    assert!(snap.submit(&r, &[], QueuePolicy::Auto).is_err());
    if exec.independent() {
        snap.compare(&reference, &run(QueuePolicy::Overlap)?)?;
        snap.compare(&reference, &run(QueuePolicy::GraphicsFirst)?)?;
    }
    g.pass("opaque", Pipe::Graphics, [], true);
    assert!(
        r.prepare_graph(&g, GraphBudget::default())?
            .snapshot()
            .is_err()
    );
    Ok(())
}
