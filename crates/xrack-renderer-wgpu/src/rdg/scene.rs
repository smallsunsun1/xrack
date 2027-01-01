//! Match the compiler order to owned viewport commands. A native encoder
//! prefix never moves across a pass boundary, including on serial fallback.
use super::{
    Plan, PreparedSubmission,
    window::{SceneSlot, WindowJob},
    workers,
};
use crate::viewport_gpu_timing::deferred::Packet;
use std::time::Instant;
use xrack_painter::renderer::timing;

pub(super) struct Order {
    count: usize,
    swaps: Vec<(usize, usize)>,
    links: Vec<(usize, usize)>,
    regions: Vec<Option<usize>>,
    costs: workers::Costs,
}

fn permutation(
    count: usize,
    slots: &[SceneSlot],
    ordered: &[SceneSlot],
    links: &mut [(usize, usize)],
) -> Result<Vec<(usize, usize)>, String> {
    if slots.len() != ordered.len()
        || slots.windows(2).any(|s| s[0].index >= s[1].index)
        || slots.last().is_some_and(|s| s.index >= count)
        || links.iter().any(|&(packet, _)| packet >= count)
    {
        return Err("invalid scene packet map".into());
    }
    // A region starts at its first packet and cannot cross even one pinned
    // command. Reject an incomplete declaration before trying to move it.
    for (i, slot) in slots.iter().enumerate() {
        if slot.index != slot.region
            && (i == 0
                || slots[i - 1].region != slot.region
                || slots[i - 1].index + 1 != slot.index)
        {
            return Err("incomplete scene packet region".into());
        }
    }
    if slots == ordered {
        return Ok(Vec::new());
    }
    // Map original packet numbers to current positions. One permutation
    // moves both the encoder bodies and all logical IDs of merged commands.
    let mut positions = vec![usize::MAX; count];
    let mut current = slots.to_vec();
    for (i, slot) in slots.iter().enumerate() {
        positions[slot.index] = i;
    }
    let mut swaps = Vec::new();
    for (i, &wanted) in ordered.iter().enumerate() {
        if slots[i].region != wanted.region {
            return Err("draw crossed a native command boundary".into());
        }
        let j = positions.get(wanted.index).copied().unwrap_or(usize::MAX);
        if j < i || current.get(j) != Some(&wanted) {
            return Err("missing or duplicated scene command".into());
        }
        if i == j {
            continue;
        }
        swaps.push((slots[i].index, slots[j].index));
        positions[current[i].index] = j;
        positions[wanted.index] = i;
        current.swap(i, j);
    }
    for (packet, _) in links {
        if let Some(target) = slots.get(positions[*packet]) {
            *packet = target.index;
        }
    }
    Ok(swaps)
}

impl Order {
    pub(super) fn new(
        plan: &Plan,
        jobs: &[WindowJob],
        count: usize,
        mut links: Vec<(usize, usize)>,
    ) -> Result<Option<Self>, String> {
        if jobs.is_empty() && count == 0 {
            return Ok(None);
        }
        let mut declared = jobs.iter().filter_map(|j| j.scene).collect::<Vec<_>>();
        let mut ordered = plan
            .passes
            .iter()
            .filter_map(|p| {
                let i = jobs.binary_search_by_key(&p.index, |j| j.pass).ok()?;
                jobs[i].scene
            })
            .collect::<Vec<_>>();
        // The graph retains a node per dispatch. A physical command can
        // own several adjacent nodes, but is always submitted exactly once.
        declared.dedup();
        ordered.dedup();
        let swaps = permutation(count, &declared, &ordered, &mut links)?;
        let mut regions = vec![None; count];
        for slot in declared {
            regions[slot.index] = Some(slot.region);
        }
        Ok(Some(Self {
            links,
            regions,
            count,
            swaps,
            costs: workers::Costs::new(count),
        }))
    }
}

struct Batch {
    start: usize,
    work: Vec<Packet>,
    output: Vec<wgpu::CommandBuffer>,
    cuts: Vec<(usize, usize)>,
}
impl PreparedSubmission {
    pub(crate) fn record_scene(&mut self, mut packets: Vec<Packet>) -> Vec<wgpu::CommandBuffer> {
        let mut execution = std::mem::take(&mut self.execution);
        execution.claim(&mut packets);
        let result = self.encode_scene(packets, &mut execution);
        self.execution = execution;
        result
    }

    fn encode_scene(
        &self,
        mut packets: Vec<Packet>,
        execution: &mut super::scene_queue::Execution,
    ) -> Vec<wgpu::CommandBuffer> {
        if packets.is_empty() {
            return Vec::new();
        }
        let Some(plan) = self
            .window_order()
            .and_then(|w| w.scene.as_ref())
            .filter(|s| s.count == packets.len())
        else {
            return packets.into_iter().map(Packet::finish).collect();
        };
        for &(a, b) in &plan.swaps {
            let (left, right) = packets.split_at_mut(b);
            left[a].swap_body(&mut right[0]);
        }
        if let Some(graph) = self.planned() {
            execution.prepare(graph, &plan.regions, &plan.links, &mut packets);
        }
        let width = match std::env::var("XRACK_RDG_PARALLEL").as_deref() {
            Ok("0") => 1,
            Ok("1") => 2,
            _ if super::adaptive() => 0,
            _ => 1,
        };
        let start = Instant::now();
        let schedule = plan.costs.schedule(width);
        let trace = workers::Timeline::new(start, packets.len());
        let labels = if trace.is_some() {
            let graph = self.planned();
            packets
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    if p.phase.resident.is_some()
                        && let Some((_, id)) = plan.links.iter().find(|(j, _)| *j == i)
                        && let Some(t) =
                            graph.and_then(|g| g.passes.iter().find(|t| t.index == *id))
                    {
                        t.name.as_str()
                    } else {
                        p.phase.name
                    }
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut iter = packets.into_iter();
        let mut batches = schedule
            .ranges
            .iter()
            .map(|r| Batch {
                start: r.start,
                work: iter.by_ref().take(r.len()).collect(),
                output: Vec::with_capacity(r.len()),
                cuts: Vec::new(),
            })
            .collect::<Vec<_>>();
        debug_assert_eq!(iter.len(), 0);
        let encode = |batch: &mut Batch| {
            let mut work = batch.work.drain(..).enumerate().peekable();
            let mut encoder = None;
            while let Some((i, p)) = work.next() {
                let index = batch.start + i;
                let _time = trace.as_ref().map(|t| t.begin(index));
                let clock = Instant::now();
                let join = work.peek().is_some_and(|(_, next)| next.follows());
                let fork = p.fork();
                batch.output.extend(p.append(&mut encoder, join));
                if fork {
                    batch.cuts.push((index, batch.output.len()));
                }
                plan.costs.observe(index, clock.elapsed().as_nanos() as u64);
            }
        };
        if batches.len() > 1
            && let Some(pool) = workers::pool()
            && let Some((first, rest)) = batches.split_first_mut()
        {
            let snapshot = timing::snapshot();
            pool.in_place_scope(|scope| {
                for next in rest {
                    let time = snapshot.clone();
                    let draw = &encode;
                    scope.spawn(move |_| {
                        let _scope = time.enter();
                        draw(next);
                    });
                }
                encode(first);
            });
        } else {
            for batch in &mut batches {
                encode(batch);
            }
        }
        plan.costs
            .finish(&schedule, start.elapsed().as_nanos() as u64);
        if let Some(trace) = trace
            && let Some(graph) = self.planned()
        {
            trace
                .bind(graph, |i| {
                    plan.links
                        .iter()
                        .filter_map(|&(slot, pass)| (i == slot).then_some(pass))
                        .collect()
                })
                .report("recording", "window scene", |i| [i, i + 1], &labels);
            super::event(
                || serde_json::json!({"type":"scene_recording","plan_key":graph.trace_key(),"commands":plan.count,"buffers":batches.iter().map(|b|b.output.len()).sum::<usize>(),"swaps":plan.swaps,"batches":batches.len()}),
            );
        }
        let mut commands = Vec::new();
        for batch in batches {
            for (index, offset) in batch.cuts {
                execution.cut(index, commands.len() + offset);
            }
            commands.extend(batch.output);
        }
        commands
    }
}

#[test]
fn rdg_scene_commands_require_complete_region_local_permutations() -> Result<(), String> {
    let slot = |index| SceneSlot {
        index,
        region: if index < 6 { 1 } else { 6 },
    };
    let jobs = [1, 2, 3, 6, 7].map(slot);
    let ordered = [2, 3, 1, 7, 6].map(slot);
    let mut links = [(1, 10), (1, 11), (2, 20), (4, 40), (7, 70)];
    let moves = permutation(8, &jobs, &ordered, &mut links)?;
    assert_eq!(links, [(3, 10), (3, 11), (1, 20), (4, 40), (6, 70)]);
    let mut indices = [0, 1, 2, 3, 4, 5, 6, 7];
    for (a, b) in moves {
        indices.swap(a, b)
    }
    assert_eq!(indices, [0, 2, 3, 1, 4, 5, 7, 6]);
    for bad in [[6, 2, 3, 1, 7], [1, 2, 2, 6, 7], [1, 2, 4, 6, 7]] {
        assert!(permutation(8, &jobs, &bad.map(slot), &mut []).is_err());
    }
    assert!(permutation(7, &jobs, &ordered, &mut []).is_err());
    assert!(permutation(8, &jobs, &ordered[..4], &mut []).is_err());
    assert!(permutation(8, &jobs, &jobs, &mut [(8, 0)]).is_err());
    let gap = [slot(1), slot(3)];
    assert!(permutation(8, &gap, &gap, &mut []).is_err());
    Ok(())
}

#[test]
fn rdg_scene_reversed_regions_keep_every_pass_on_its_packet() -> Result<(), String> {
    const COUNT: usize = 4096;
    let slots: Vec<_> = (0..COUNT)
        .map(|index| SceneSlot {
            index,
            region: index / 128 * 128,
        })
        .collect();
    let ordered: Vec<_> = slots
        .chunks_exact(128)
        .flat_map(|group| group.iter().rev().copied())
        .collect();
    let mut links: Vec<_> = (0..COUNT)
        .flat_map(|i| [(i, 2 * i), (i, 2 * i + 1)])
        .collect();
    let mut physical: Vec<_> = (0..COUNT).collect();
    for (a, b) in permutation(COUNT, &slots, &ordered, &mut links)? {
        assert_eq!(a / 128, b / 128);
        physical.swap(a, b);
    }
    for (slot, pass) in links {
        assert_eq!(physical[slot], pass / 2);
        assert_eq!(physical[slot], ordered[slot].index);
    }
    Ok(())
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires a GPU"]
fn rdg_scene_executes_compiler_permutation_before_an_external_encoder_cut() -> Result<(), String> {
    use super::*;
    use crate::viewport_gpu_timing::{self as timing, deferred};
    if !deferred::available() {
        return Ok(());
    }
    let r = tests::renderer()?;
    let d = &r.device;
    let texture = || {
        d.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 16,
                height: 8,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    };
    let a = texture();
    let b = texture();
    let copied = texture();
    let mut g = FrameGraph::default();
    let temporary = g.resource("independent output", Kind::attachment(&a), true);
    let result = g.resource("image", Kind::attachment(&b), true);
    g.pass(
        "independent",
        Pipe::Graphics,
        [temporary.all(Access::Color)],
        true,
    );
    g.pass("branch", Pipe::Graphics, [result.all(Access::Color)], true);
    g.pass(
        "consumer",
        Pipe::Graphics,
        [result.all(Access::ColorLoad)],
        true,
    );
    let ids = [g.screen_pass(0), g.screen_pass(1), g.screen_pass(2)];
    let mut prefix = FrozenScene::new(g, result, 3, None);
    let encoder = || d.create_command_encoder(&Default::default());
    let mut enc = encoder();
    let scope =
        deferred::Scope::start(d, &mut enc, true, false).ok_or("missing recording scope")?;
    for (i, (name, target, color)) in [
        ("independent", &a, Some(wgpu::Color::GREEN)),
        ("branch", &b, Some(wgpu::Color::BLUE)),
        ("consumer", &b, None),
    ]
    .into_iter()
    .enumerate()
    {
        let _phase = deferred::screen(name, ids[i], Some([i, 3]));
        let view = target.create_view(&Default::default());
        let _draw = timing::render_pass(
            &mut enc,
            &wgpu::RenderPassDescriptor {
                label: Some("deliberately identical debug label"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: color.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
    }
    // Simulate a foreign reconstruction barrier. The copy must observe the
    // original branch, even when record workers finish in reverse order.
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    {
        let before = std::mem::replace(&mut enc, encoder()).finish();
        let mut native = encoder();
        native.copy_texture_to_texture(b.as_image_copy(), copied.as_image_copy(), b.size());
        assert!(deferred::native_prefix(&enc, [before, native.finish()]).is_none());
    }
    #[cfg(not(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    )))]
    enc.copy_texture_to_texture(b.as_image_copy(), copied.as_image_copy(), b.size());
    let packets = scope.take();
    prefix.bind_packets(0, &packets);
    let views = [crate::frame::composition::RecordedDisplay {
        direct: true,
        packet: None,
        output: b.clone(),
        inputs: vec![],
        producer: Some(prefix),
    }];
    let shape = WindowShape::describe(&b, None, &views, &[], [None; 3], [None; 2], None)
        .ok_or("missing scene")?
        .with_packets(packets.len());
    let mut cache = Submissions::default();
    let ((prepared, commands), trace) = capture(|| {
        let mut prepared = cache.prepare(
            &[(Stage::Scene, true), (Stage::Canvas, true)],
            Attachments {
                canvas: Some(Kind::attachment(&b)),
                ..Default::default()
            },
            true,
            Some(shape),
        );
        let commands = prepared.record_scene(packets);
        (prepared, commands)
    });
    let plan = prepared.planned().ok_or("unplanned scene")?;
    let labels = plan
        .passes
        .iter()
        .filter(|p| p.name.starts_with("view 1/"))
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        ["view 1/branch", "view 1/independent", "view 1/consumer"]
    );
    let recorded = trace
        .events
        .iter()
        .find(|v| v["mode"] == "window scene")
        .ok_or("no recording")?;
    for (i, label) in ["branch", "independent", "consumer"]
        .into_iter()
        .enumerate()
    {
        let v = &recorded["spans"][i];
        assert_eq!(v["name"], label);
        let p = plan
            .passes
            .iter()
            .find(|p| p.name == labels[i])
            .ok_or("missing pass")?;
        assert_eq!(v["tasks"], serde_json::json!([p.index]));
    }
    r.queue.submit(commands.into_iter().chain([enc.finish()]));
    for (image, color) in [(&a, [0, 255, 0, 255]), (&copied, [0, 0, 255, 255])] {
        let pixels = crate::PixelReadback::begin(d, &r.queue, image)
            .wait(d)
            .map_err(|e| e.to_string())?;
        assert!(pixels.chunks_exact(4).all(|p| p == color));
    }
    trace.save_test("scene-permutation")?;
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_scene_raw_callback_ends_a_contiguous_recording_block() -> Result<(), String> {
    use crate::viewport_gpu_timing::{self as timing, deferred};
    let renderer = super::tests::renderer()?;
    let d = &renderer.device;
    let create = || {
        d.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 8,
                height: 8,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
    };
    let target = create();
    let saved = create();
    let view = target.create_view(&Default::default());
    let mut enc = d.create_command_encoder(&Default::default());
    let scope = deferred::Scope::start(d, &mut enc, true, false).ok_or("missing capture")?;
    let block = deferred::consecutive(&enc);
    for (i, color) in [
        wgpu::Color::BLACK,
        wgpu::Color::RED,
        wgpu::Color::BLUE,
        wgpu::Color::GREEN,
    ]
    .into_iter()
    .enumerate()
    {
        let _tag = deferred::phase("screen");
        let pass = timing::render_pass(
            &mut enc,
            &wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        if i == 2 {
            drop(pass.untracked());
            enc.copy_texture_to_texture(
                target.as_image_copy(),
                saved.as_image_copy(),
                target.size(),
            );
        } else {
            drop(pass);
        }
    }
    drop(block);
    let packets = scope.take();
    assert_eq!(
        packets.iter().map(Packet::follows).collect::<Vec<_>>(),
        [false, true, false]
    );
    let mut stream = None;
    let mut commands = Vec::new();
    for (i, p) in packets.into_iter().enumerate() {
        commands.extend(p.append(&mut stream, i == 0));
    }
    assert_eq!(commands.len(), 2);
    renderer
        .queue
        .submit(commands.into_iter().chain([enc.finish()]));
    for (image, expected) in [(&target, [0, 255, 0, 255]), (&saved, [0, 0, 255, 255])] {
        let data = crate::PixelReadback::begin(d, &renderer.queue, image)
            .wait(d)
            .map_err(|e| e.to_string())?;
        assert!(data.chunks_exact(4).all(|p| p == expected));
    }
    Ok(())
}
