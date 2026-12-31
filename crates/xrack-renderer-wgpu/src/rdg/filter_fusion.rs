//! Lower XRG's cut points to one managed dispatch per compatible interval.
//! Boundaries are legal only after row forwarding and live-use analysis.
//! An arbitrary stencil can start a run. Every successor must consume its
//! own coordinate exactly once, so the prefix is never evaluated twice.
use super::{pixels::Layout, *};
use std::{fmt::Write, sync::Arc};
use wgpu::naga as n;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) struct Source {
    text: Arc<str>,
    cost: (usize, usize),
    point: bool,
}
impl Source {
    pub(super) fn role(&self) -> xrg_plans::graph::frame::Filter {
        use xrg_plans::graph::frame::Filter;
        if self.point {
            Filter::Point
        } else {
            Filter::Stencil
        }
    }
    // Reuse the same Naga module that supplied the dispatch's bindings.
    pub fn inspect(module: &n::Module, source: &str) -> Option<Arc<Self>> {
        if source.contains("xrack_")
            || source.matches("filter_pixel").count() != 1
            || !source.trim_start().starts_with("fn ")
            || !source.trim_end().ends_with('}')
        {
            return None;
        }
        // Naga has already validated the standalone shader. Restrict this
        // lowering to a single pure function plus the generated image loader.
        if module
            .functions
            .iter()
            .filter(|(_, f)| f.name.as_deref() != Some("xrack_unorm8"))
            .count()
            != 2
            || module.entry_points.len() != 1
            || !module.overrides.is_empty()
            || module.global_variables.len() != 2
            || module.constants.len() != 2
        {
            return None;
        }
        let (loader, _) = module
            .functions
            .iter()
            .find(|(_, f)| f.name.as_deref() == Some("load_pixel"))?;
        let (_, f) = module
            .functions
            .iter()
            .find(|(_, f)| f.name.as_deref() == Some("filter_pixel"))?;
        if !f.local_variables.is_empty()
            || f.expressions
                .iter()
                .any(|(_, e)| matches!(e, n::Expression::GlobalVariable(_)))
        {
            return None;
        }
        let mut calls = 0;
        let mut direct = true;
        for stmt in f.body.iter() {
            match stmt {
                n::Statement::Call {
                    function,
                    arguments,
                    ..
                } if *function == loader => {
                    let [at] = arguments.as_slice() else {
                        return None;
                    };
                    calls += 1;
                    direct &= matches!(f.expressions[*at],
                        n::Expression::As {expr,kind:n::ScalarKind::Sint,convert:Some(4)}
                            if matches!(f.expressions[expr], n::Expression::FunctionArgument(0)));
                }
                n::Statement::Emit(_) | n::Statement::Return { .. } => {}
                _ => return None,
            }
        }
        (calls != 0).then(|| {
            Arc::new(Self {
                text: source.into(),
                cost: (f.expressions.len(), calls),
                point: direct && calls == 1 && source.matches("load_pixel").count() == 1,
            })
        })
    }
}

struct Filter {
    index: usize,
    source: Arc<Source>,
    input: Use,
    output: Resource,
    src: Layout,
    dst: Layout,
}

impl Filter {
    fn inspect(graph: &FrameGraph, i: usize) -> Option<Self> {
        let task = graph.tasks.get(i)?;
        let Program::Compute {
            filter: Some(source),
            ..
        } = task.program.as_ref()?
        else {
            return None;
        };
        let Program::ReadImage(src) = graph.tasks.get(i.checked_sub(1)?)?.program.as_ref()? else {
            return None;
        };
        let Program::WriteImage(dst) = graph.tasks.get(i + 1)?.program.as_ref()? else {
            return None;
        };
        let [output, input] = task.uses.as_slice() else {
            return None;
        };
        if src.size != dst.size
            || !task.dependencies.is_empty()
            || task.keep
            || input.access != Access::StorageRead
            || output.access != Access::StorageWrite
        {
            return None;
        }
        Some(Self {
            index: i,
            source: source.clone(),
            input: input.clone(),
            output: output.resource,
            src: *src,
            dst: *dst,
        })
    }

    fn follows(&self, first: &Self, plan: &Plan, pos: usize) -> bool {
        self.source.point
            && self.src == first.dst
            && self.input.resource == first.output
            && plan.lifetime(first.output).is_some_and(|l| {
                !l.imported
                    && !l.exported
                    && plan.passes[l.first].index == first.index
                    && l.last == pos
            })
    }
}

// Read the *packed bits* of an intermediate exactly as a later dispatch
// would. Some drivers simplify unpack(pack(v)) and quantizeToF16 can flush
// subnormals. Every finite binary16 subnormal is normal in binary32.
const HALF_PAIR: &str = r#"
fn xrack_half_pair(word: u32) -> vec2f {
    let bits = vec2u(word & 65535u, word >> 16u);
    let sign = (bits & vec2u(32768u)) << vec2u(16u);
    let exponent = (bits >> vec2u(10u)) & vec2u(31u);
    let mantissa = bits & vec2u(1023u);
    let bias = select(exponent + vec2u(112u), vec2u(255u), exponent == vec2u(31u));
    let normal = (bias << vec2u(23u)) | (mantissa << vec2u(13u));
    let tiny = bitcast<vec2u>(vec2f(mantissa) * (1.0 / 16777216.0));
    return bitcast<vec2f>(sign | select(normal, tiny, exponent == vec2u(0u)));
}
"#;

// Only rename the two proved, uniquely occurring identifiers. Every other
// identifier is local to its original function. Re-reflect the result before
// publishing any resource or program change.
fn compose(group: &[Filter]) -> Option<String> {
    let mut code = String::new();
    if group.iter().skip(1).any(|f| {
        matches!(
            f.src.format,
            wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rg16Float
        )
    }) {
        code.push_str(HALF_PAIR);
    }
    for (i, f) in group.iter().enumerate() {
        let mut source = f.source.text.to_string();
        if i != 0 {
            let value = f.src.round_trip().ok()?;
            writeln!(code, "fn xrack_load_{i}(p:vec2i)->vec4f{{let value=xrack_stage_{}(vec2u(p));return {value};}}", i-1).ok()?;
            source = source.replacen("load_pixel", &format!("xrack_load_{i}"), 1);
        }
        if i + 1 != group.len() {
            source = source.replacen("filter_pixel", &format!("xrack_stage_{i}"), 1);
        }
        writeln!(code, "{source}").ok()?;
    }
    let wgsl = group.first()?.src.kernel(group.last()?.dst, &code).ok()?;
    let shader = ShaderInterface::wgsl(&wgsl).ok()?;
    let main = shader.entry("main").ok()?;
    let [write, read] = main.bindings.as_slice() else {
        return None;
    };
    (write.group == 0
        && write.binding == 0
        && write.access == Some(Access::StorageWrite)
        && read.group == 0
        && read.binding == 1
        && read.access == Some(Access::StorageRead))
    .then_some(wgsl)
}

struct Kernel {
    range: Range<usize>,
    program: Arc<str>,
}

struct Entry {
    key: Vec<(Layout, Layout, Arc<Source>)>,
    lanes: u64,
    kernels: Arc<[Kernel]>,
}

// Cache code, never resource IDs or bind groups. A fresh live-use proof and
// a fresh slot assignment are required on every registration. Compare the
// complete shader text and descriptor chain, including the pressure budget.
fn compile(run: &[Filter], lanes: u64) -> Result<(Arc<[Kernel]>, bool), String> {
    use std::{cell::RefCell, collections::VecDeque};
    thread_local! {
        static CACHE: RefCell<VecDeque<Entry>> = const { RefCell::new(VecDeque::new()) };
    }
    let stages = || run.iter().map(|f| (f.src, f.dst, f.source.clone()));
    if let Some(kernels) = CACHE.with_borrow(|cache| {
        cache
            .iter()
            .find(|entry| entry.lanes == lanes && entry.key.iter().cloned().eq(stages()))
            .map(|e| e.kernels.clone())
    }) {
        return Ok((kernels, true));
    }
    let costs = run.iter().map(|f| Some(f.source.cost)).collect::<Vec<_>>();
    let (widths, _) = xrg_plans::graph::images::fusion_widths(&costs, true, lanes)?;
    let mut kernels = Vec::new();
    let mut start = 0;
    while start < run.len() {
        let end = start + widths[start];
        if end > start + 1
            && let Some(program) = compose(&run[start..end])
        {
            kernels.push(Kernel {
                range: start..end,
                program: program.into(),
            });
        }
        start = end;
    }
    let kernels: Arc<[Kernel]> = kernels.into();
    let bytes = run.iter().map(|f| f.source.text.len()).sum::<usize>()
        + kernels.iter().map(|k| k.program.len()).sum::<usize>();
    if run.len() <= 64 && bytes <= 128 * 1024 {
        CACHE.with_borrow_mut(|cache| {
            cache.truncate(7);
            cache.push_front(Entry {
                key: stages().collect(),
                lanes,
                kernels: kernels.clone(),
            });
        });
    }
    Ok((kernels, false))
}

impl FrameGraph {
    pub(super) fn fuse_filters(&mut self, lanes: u64) -> Result<usize, String> {
        let (plan, schedule) = self.frame_proposal(false, None, false)?;
        let mut previous = vec![None; self.tasks.len()];
        for issue in schedule.order {
            previous[issue.task] = issue.previous;
        }
        let mut pinned = BTreeSet::new();
        for pass in &plan.passes {
            pinned.extend(self.tasks[pass.index].dependencies.iter().copied());
        }
        // Recheck the compiler's SSA edges against the exact row layouts.
        // Independent chains may be interleaved in declaration order.
        let mut runs: Vec<Vec<Filter>> = Vec::new();
        let mut tails = vec![None::<usize>; self.tasks.len()];
        for (pos, pass) in plan.passes.iter().enumerate() {
            if pinned.contains(&pass.index) {
                continue;
            }
            let Some(filter) = Filter::inspect(self, pass.index) else {
                continue;
            };
            let slot = previous[pass.index]
                .and_then(|id| tails[id].take())
                .filter(|&i| {
                    runs[i]
                        .last()
                        .is_some_and(|prior| filter.follows(prior, &plan, pos))
                })
                .unwrap_or_else(|| {
                    runs.push(Vec::new());
                    runs.len() - 1
                });
            tails[pass.index] = Some(slot);
            runs[slot].push(filter);
        }
        let mut removed = 0;
        for run in runs.iter().filter(|v| v.len() > 1) {
            let (programs, cached) = compile(run, lanes)?;
            for kernel in programs.iter() {
                let group = &run[kernel.range.clone()];
                let count = group.len();
                let tail = group[count - 1].index;
                let task = &mut self.tasks[tail];
                let Some(Program::Compute { wgsl, filter, .. }) = &mut task.program else {
                    return Err("missing filter program".into());
                };
                *filter = None;
                *wgsl = kernel.program.clone();
                task.uses[1] = group[0].input.clone();
                removed += count - 1;
                event(|| {
                    serde_json::json!({"type":"fusion","name":"XRG image filters",
                    "before":count,"after":1,"tail":tail,"cached":cached,
                    "interleaved":group.windows(2).any(|w|w[1].index!=w[0].index+3),
                    "stages":group.iter().map(|f| f.index).collect::<Vec<_>>(),
                    "row_bytes":group[..count - 1].iter().map(|f|f.dst.bytes()).sum::<u64>()})
                });
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::TextureFormat as T;
    const GRADE: &str = "fn filter_pixel(p:vec2u)->vec4f { let a=load_pixel(vec2i(p));return vec4f(a.r+0.007,a.gba); }";
    const OFFSET: &str =
        "fn filter_pixel(p:vec2u)->vec4f {return load_pixel(vec2i(p)+vec2i(1,0));}";

    fn pair(format: T, first: &str, next: &str) -> Result<(FrameGraph, Resource), String> {
        let mut g = FrameGraph::default();
        let kind = |format| Kind::Image {
            size: [19, 13],
            format,
            mips: 1,
            layers: 1,
        };
        let input = g.resource("source", kind(T::Rgba8Unorm), true);
        let middle = g.resource("temporary", kind(format), false);
        let out = g.resource("result", kind(T::Rgba8Unorm), true);
        g.image_filter("first", input.plane(0, 0), middle.plane(0, 0), first)?;
        g.image_filter("second", middle.plane(0, 0), out.plane(0, 0), next)?;
        Ok((g, middle))
    }

    fn interleaved(barrier: bool) -> Result<(FrameGraph, [usize; 2]), String> {
        let mut g = FrameGraph::default();
        let kind = Kind::Image {
            size: [19, 13],
            format: T::Rgba8Unorm,
            mips: 1,
            layers: 1,
        };
        let source = g.resource("uploaded image", kind, false);
        g.upload_image(
            "seed",
            source.plane(0, 0),
            (0..19 * 13)
                .flat_map(|n: u32| n.wrapping_mul(0x15df82cd).to_ne_bytes())
                .collect::<Vec<_>>(),
        )?;
        let a = g.resource("raw A", kind, false);
        let b = g.resource("raw B", kind, false);
        let x = g.resource("out A", kind, false);
        let y = g.resource("out B", kind, false);
        let link =
            |g: &mut FrameGraph, name: &str, input, output, body: &str| -> Result<(), String> {
                let mut child = FrameGraph::default();
                let from = child.resource("input", kind, true);
                let to = child.resource("output", kind, true);
                child.image_filter("process", from.plane(0, 0), to.plane(0, 0), body)?;
                g.link(name, &child, &[(from, input), (to, output)])?;
                Ok(())
            };
        link(&mut g, "prefilter", source, a, OFFSET)?;
        link(&mut g, "exposure", source, b, GRADE)?;
        if barrier {
            g.pass("visible event", Pipe::Graphics, [], true);
        }
        link(&mut g, "display A", a, x, GRADE)?;
        link(&mut g, "display B", b, y, GRADE)?;
        let reads = [
            g.read_image("A", x.plane(0, 0))?,
            g.read_image("B", y.plane(0, 0))?,
        ];
        Ok((g, reads))
    }

    #[test]
    fn rdg_filter_fusion_crosses_independent_features_only() -> Result<(), String> {
        for pinned in [false, true] {
            let (mut g, _) = interleaved(pinned)?;
            assert_eq!(g.apply_row_plan()?, 2);
            let ir = g.frame_ir(false, None)?;
            assert_eq!(
                ir.matches("xrg.inline_producer").count(),
                if pinned { 0 } else { 2 }
            );
            let (count, trace) = capture(|| g.fuse_filters(128));
            assert_eq!(count?, if pinned { 0 } else { 2 });
            assert_eq!(
                trace
                    .events
                    .iter()
                    .filter(|e| e["type"] == "fusion" && e["interleaved"] == true)
                    .count(),
                if pinned { 0 } else { 2 }
            );
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a GPU"]
    fn rdg_interleaved_filter_fusion_preserves_both_outputs() -> Result<(), String> {
        let r = crate::rdg::tests::renderer()?;
        let (mut g, ids) = interleaved(false)?;
        g.apply_row_plan()?;
        let run = |g: &FrameGraph| -> Result<Downloads, String> {
            // Build directly from the declared version graph. Keep all
            // other lowering, queue and readback conditions identical.
            let plan = g.compile(false)?;
            let selection = super::super::overlap::automatic::choose(
                g,
                &plan,
                None,
                &g.kernels().collect::<Vec<_>>(),
                None,
                u64::MAX,
                0,
            )?;
            let mut exec = OverlapArena::prepare(
                r.compute.clone(),
                None,
                g,
                selection,
                GraphBudget::with_compute(0),
                None,
            )?;
            exec.submit_managed(QueuePolicy::Serial)?;
            exec.take_readback().ok_or("missing filter outputs")?.wait()
        };
        let prior = run(&g)?;
        let before = g.compile(false)?.allocated_bytes;
        assert_eq!(g.fuse_filters(128)?, 2);
        let after = g.compile(false)?.allocated_bytes;
        let next = run(&g)?;
        for i in ids {
            assert_eq!(prior[&i], next[&i]);
        }
        println!("interleaved filters before={before} after={after}");
        assert!(after <= before);
        Ok(())
    }

    #[test]
    fn rdg_filter_fusion_round_trips_formats_and_keeps_stencil_reads() -> Result<(), String> {
        for format in [
            T::Rgba8Unorm,
            T::Bgra8Unorm,
            T::Rgba16Float,
            T::Rg16Float,
            T::R32Float,
        ] {
            let (mut graph, _) = pair(format, OFFSET, GRADE)?;
            assert_eq!(graph.apply_row_plan()?, 1);
            assert_eq!(graph.compile(false)?.passes.len(), 4);
            let first = Filter::inspect(&graph, 1).ok_or("missing producer")?;
            let next = Filter::inspect(&graph, 4).ok_or("missing consumer")?;
            assert!(!first.source.point && next.source.point);
            assert_eq!(graph.fuse_filters(128)?, 1);
            let plan = graph.compile(false)?;
            assert_eq!(
                plan.passes.iter().map(|s| s.index).collect::<Vec<_>>(),
                [0, 4, 5]
            );
            let program = graph
                .kernels()
                .find(|k| k.pass == 4)
                .ok_or("missing kernel")?;
            assert!(program.wgsl.contains(&first.dst.round_trip()?));
            assert!(program.wgsl.contains("vec2i(1,0)"));
        }
        Ok(())
    }

    #[test]
    fn rdg_filter_fusion_cache_uses_programs_not_resource_ids() -> Result<(), String> {
        let build = |body, budget| -> Result<_, String> {
            let (mut graph, _) = pair(T::Bgra8Unorm, GRADE, body)?;
            graph.apply_row_plan()?;
            let a = Filter::inspect(&graph, 1).ok_or("missing filter")?;
            let b = Filter::inspect(&graph, 4).ok_or("missing consumer")?;
            let input = a.input.resource;
            let (program, hit) = compile(&[a, b], budget)?;
            Ok((program, hit, input))
        };
        let (first, _, original) = build(GRADE, 117)?;
        let (second, hit, next) = build(GRADE, 117)?;
        assert_ne!(original, next);
        assert!(hit && Arc::ptr_eq(&first, &second));
        assert!(!build(GRADE, 119)?.1);
        let changed = "fn filter_pixel(p:vec2u)->vec4f{return 1.-load_pixel(vec2i(p));}";
        let (different, hit, _) = build(changed, 117)?;
        assert!(!hit);
        assert_ne!(first[0].program, different[0].program);
        Ok(())
    }

    #[test]
    #[ignore = "requires an adapter and storage buffers"]
    fn rdg_filter_fusion_rejects_stale_explicit_producers() -> Result<(), String> {
        let renderer = crate::rdg::tests::renderer()?;
        let mut graph = FrameGraph::default();
        let kind = Kind::Image {
            size: [19, 13],
            format: T::Rgba8Unorm,
            mips: 1,
            layers: 1,
        };
        let src = graph.resource("source", kind, true).plane(0, 0);
        let mid = graph.resource("temporary", kind, false).plane(0, 0);
        let result = graph.resource("result", kind, false);
        let first = graph.image_filter("shift", src, mid, OFFSET)?;
        let last = graph.image_filter("grade", mid, result.plane(0, 0), GRADE)?;
        graph.pass("independent", Pipe::Graphics, [], true);
        graph.pass(
            "display",
            Pipe::Graphics,
            [result.all(Access::Sample)],
            true,
        );
        let tail = graph.kernels().last().ok_or("missing tail")?;
        let prepare = |g: &FrameGraph| TimedArena::new(&renderer.device, &renderer.queue, g, None);
        let lane = &renderer.compute;
        if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native {
            let timed = prepare(&graph)?;
            assert!(
                timed
                    .arena()
                    .plan()
                    .culled
                    .iter()
                    .any(|(id, _)| *id == first)
            );
            let error = timed.into_producers(lane, &[tail], 0).err();
            assert_eq!(
                error.as_deref(),
                Some("producer does not match compiled kernel")
            );
        }
        let mut explicit = graph.clone();
        explicit.depends_on(last, first)?;
        prepare(&explicit)?.into_producers(lane, &[tail], 0)?;
        let invalid = ProducerSpec {
            grid: Grid::Direct([1, 1, 1]),
            ..tail
        };
        let error = prepare(&explicit)?
            .into_producers(lane, &[invalid], 0)
            .err();
        assert_eq!(
            error.as_deref(),
            Some("producer does not match compiled kernel")
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires an adapter and storage buffers"]
    fn rdg_filter_fusion_preserves_intermediate_bits_on_gpu() -> Result<(), String> {
        let renderer = crate::rdg::tests::renderer()?;
        let d = &renderer.device;
        let q = &renderer.queue;
        let image = |format| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 19,
                    height: 13,
                    depth_or_array_layers: 1,
                },
                dimension: wgpu::TextureDimension::D2,
                format,
                mip_level_count: 1,
                sample_count: 1,
                usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let src = image(T::Rgba8Unorm);
        let dst = image(T::Rgba8Unorm);
        let data = (0..19 * 13)
            .flat_map(|n: u32| n.wrapping_mul(0x15df82cd).to_le_bytes())
            .collect::<Vec<_>>();
        q.write_texture(
            src.as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(19 * 4),
                rows_per_image: Some(13),
            },
            src.size(),
        );
        let map = "fn filter_pixel(p:vec2u)->vec4f{let a=load_pixel(vec2i(p));return vec4f(a.g*0.57,a.b*0.3+0.03,a.r*0.9,a.a);}";
        let read = "fn filter_pixel(p:vec2u)->vec4f{let a=load_pixel(vec2i(p));return vec4f(fract(a.r*117.),fract(a.g*31.),a.b,a.a);}";
        // Probe subnormal values near zero as well as mantissa loss in
        // bright HDR data. The next stage amplifies any rounding difference.
        let hdr = "fn filter_pixel(p:vec2u)->vec4f{let a=load_pixel(vec2i(p));return vec4f((a.r-0.5)*0.00013,(a.g-0.5)*0.0001,a.b*64000.+8.,a.a);}";
        let expand = "fn filter_pixel(p:vec2u)->vec4f{let a=load_pixel(vec2i(p));return vec4f(a.r*7000.+0.5,a.g*9500.+0.5,fract(a.b/4096.),a.a);}";
        // Input byte 175 reaches the half-way value 122.5 after scaling.
        // Rounding must agree even when the producer swizzles that channel.
        let swizzle = "fn filter_pixel(p:vec2u)->vec4f{let v=load_pixel(vec2i(p));return vec4f(1.-v.z,v.x,v.y,v.w);}";
        let scale = "fn filter_pixel(p:vec2u)->vec4f{let v=load_pixel(vec2i(p));return vec4f(v.r*0.5+0.05,v.g,v.b*0.7,v.a);}";
        for (format, map, read) in [
            (T::Rgba8Unorm, swizzle, scale),
            (T::Bgra8Unorm, swizzle, scale),
            (T::Rgba8Unorm, map, read),
            (T::Bgra8Unorm, map, read),
            (T::Rgba16Float, map, read),
            (T::Rg16Float, map, read),
            (T::R32Float, map, read),
            (T::Rgba16Float, hdr, expand),
            (T::Rg16Float, hdr, expand),
        ] {
            let mut reference = Vec::new();
            for fused in [false, true] {
                let (mut graph, mid) = pair(format, map, read)?;
                if !fused {
                    graph.dedicate(mid)?;
                }
                let mut exec = renderer.prepare_graph(&graph, GraphBudget::with_compute(0))?;
                let optimized =
                    fused && crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
                assert_eq!(
                    exec.arena().plan().passes.len(),
                    if optimized { 3 } else { 6 }
                );
                exec.import_texture(graph.resources.first().ok_or("no source")?.id, &src)?;
                exec.import_texture(graph.resources[2].id, &dst)?;
                // A missing final write must not inherit the previous arm's result.
                q.write_texture(
                    dst.as_image_copy(),
                    &vec![u8::from(fused); data.len()],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(19 * 4),
                        rows_per_image: Some(13),
                    },
                    dst.size(),
                );
                exec.submit(QueuePolicy::Serial, |_, _, _| {
                    Err("unexpected host operation".into())
                })?;
                let pixels = crate::PixelReadback::begin(d, q, &dst).wait(d)?;
                if !fused {
                    assert!(pixels.chunks_exact(4).any(|p| p != &pixels[..4]));
                    reference = pixels;
                } else {
                    let mismatches = pixels
                        .iter()
                        .zip(&reference)
                        .filter(|(a, b)| a != b)
                        .count();
                    let difference = pixels
                        .iter()
                        .zip(&reference)
                        .enumerate()
                        .find(|(_, (a, b))| a != b);
                    println!("filter {format:?} changed bytes={mismatches} first={difference:?}");
                    assert_eq!(
                        mismatches, 0,
                        "intermediate format changed pixels for {format:?}"
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn rdg_filter_fusion_honors_observable_intermediates_and_edges() -> Result<(), String> {
        let (g, mid) = pair(T::Rgba8Unorm, GRADE, GRADE)?;
        let mut pinned = g.clone();
        pinned.dedicate(mid)?;
        let mut retained = g.clone();
        retained.export(mid)?;
        let mut fanout = g.clone();
        fanout.pass("inspect", Pipe::Graphics, [mid.all(Access::Sample)], true);
        let mut ordered = g;
        ordered.depends_on(4, 1)?;
        let (stencil, _) = pair(T::Rgba8Unorm, GRADE, OFFSET)?;
        let (helper, _) = pair(
            T::Rgba8Unorm,
            GRADE,
            "fn alt(p:vec2u)->vec4f{return load_pixel(vec2i(p));} fn filter_pixel(p:vec2u)->vec4f{return alt(p);}",
        )?;
        for mut graph in [pinned, retained, fanout, ordered, stencil, helper] {
            graph.apply_row_plan()?;
            let before = graph.compile(false)?;
            assert_eq!(graph.fuse_filters(128)?, 0);
            assert_eq!(before.passes, graph.compile(false)?.passes);
        }
        Ok(())
    }
}
