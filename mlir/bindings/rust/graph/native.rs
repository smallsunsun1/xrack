use super::*;
use crate::xrg_ffi::{xrackXrgCompile, xrackXrgCreate, xrackXrgDestroy};
use std::{
    ffi::{CStr, c_void},
    ptr::NonNull,
};
use xrack_mlir::builder::Session;

struct Compiler {
    context: Session,
    passes: NonNull<c_void>,
}
impl Compiler {
    fn new() -> Result<Self, String> {
        let context = Session::new();
        // SAFETY: the PassManagers borrow this thread's MLIR context, and
        // register both dialects before any generated operation is created.
        let passes = NonNull::new(unsafe { xrackXrgCreate(context.as_raw()) })
            .ok_or("cannot initialize XRG pass managers")?;
        Ok(Self { context, passes })
    }
}

impl Drop for Compiler {
    fn drop(&mut self) {
        // SAFETY: one owned pipeline, destroyed before its context.
        unsafe { xrackXrgDestroy(self.passes.as_ptr()) }
    }
}

thread_local! {
    static COMPILER:Result<Compiler,String>=Compiler::new();
}

pub(super) fn with_session<R>(f: impl FnOnce(&Session) -> Result<R, String>) -> Result<R, String> {
    COMPILER.with(|c| f(&c.as_ref().map_err(Clone::clone)?.context))
}

pub(super) fn compile(
    g: &RenderGraph,
    dump: bool,
    t: &mut Timing,
) -> Result<ExecutionPlan, String> {
    let start = Instant::now();
    COMPILER.with(|c| {
        let c = c.as_ref().map_err(Clone::clone)?;
        t.setup_ns = start.elapsed().as_nanos() as u64;
        compile_in(c, g, dump, t)
    })
}

fn compile_in(
    c: &Compiler,
    g: &RenderGraph,
    dump: bool,
    t: &mut Timing,
) -> Result<ExecutionPlan, String> {
    let start = Instant::now();
    let mut module = c.context.build(|block| {
        let ops = crate::xrg_ops::Builder(block);
        let mut tokens = Vec::with_capacity(g.nodes.len());
        let mut deps = Vec::new();
        for (index, node) in g.nodes.iter().enumerate() {
            let (kind, parameter) = match node.op {
                Op::Task | Op::Raster => match node.role {
                    view::Role::Other => (0, 0),
                    view::Role::Atlas(n, single) => (if single { 9 } else { 6 }, n.into()),
                    view::Role::Clusters(n) => (7, n.into()),
                    view::Role::Forward => (8, 0),
                },
                Op::Filter => (5, 0),
                Op::DepthInterval => (5, 1),
                Op::Grid(n) => (1, u32::from(n)),
                Op::Inject => (2, 0),
                Op::Bounce(i) => (3, i),
                Op::Accumulate => (4, 0),
            };
            deps.clear();
            deps.extend(node.inputs.iter().map(|id| tokens[id.index()]));
            let id = u32::try_from(index).map_err(|_| "too many render tasks")?;
            tokens.push(ops.task(
                &deps,
                id,
                u32::from(node.op == Op::Raster),
                kind,
                parameter,
                node.weight,
                &node.label,
            )?);
        }
        deps.clear();
        deps.extend(g.outputs.iter().map(|id| tokens[id.index()]));
        ops.outputs(&deps)
    })?;
    let capacity = g
        .nodes
        .len()
        .checked_mul(2)
        .ok_or("graph capacity overflow")?;
    let mut order = vec![0u32; capacity];
    let mut code = vec![0u8; capacity];
    let mut slots = vec![0u8; capacity];
    let mut filters = g
        .nodes
        .iter()
        .any(|n| matches!(n.op, Op::Filter | Op::DepthInterval))
        .then(|| vec![0u8; capacity]);
    t.build_ops_ns = start.elapsed().as_nanos() as u64;
    // SAFETY: the pipeline and module share a context, no Rust SSA values
    // outlive the build closure, and each writable buffer has capacity elements.
    let raw = unsafe {
        xrackXrgCompile(
            c.passes.as_ptr(),
            module.as_raw_mut(),
            order.as_mut_ptr(),
            code.as_mut_ptr(),
            slots.as_mut_ptr(),
            filters
                .as_mut()
                .map_or(std::ptr::null_mut(), Vec::as_mut_ptr),
            capacity,
            i32::from(dump),
        )
    };
    let start = Instant::now();
    t.verify_ns = raw.verify_ns;
    t.optimize_ns = raw.optimize_ns;
    t.export_ns = raw.export_ns;
    // SAFETY: Strings are NUL-terminated and borrowed from this thread until
    // the next call. Copy before any other native invocation.
    unsafe {
        if !raw.error.is_null() {
            return Err(CStr::from_ptr(raw.error).to_string_lossy().into_owned());
        }
        if !raw.dump.is_null() {
            t.dump = CStr::from_ptr(raw.dump).to_string_lossy().into_owned();
        }
    }
    if raw.tasks > g.nodes.len() || raw.bytes > capacity || raw.slots > capacity {
        return Err("invalid native lengths".into());
    }
    let mut ids = Vec::with_capacity(raw.tasks);
    let mut seen = vec![false; g.nodes.len()];
    let mut raster = false;
    for id in order[..raw.tasks].iter().copied().map(Id) {
        let node = g
            .nodes
            .get(id.index())
            .ok_or("unknown task ID returned by MLIR")?;
        if seen[id.index()]
            || node.inputs.iter().any(|i| !seen[i.index()])
            || (raster && node.op != Op::Raster)
        {
            return Err(format!("invalid schedule at {}", node.label));
        }
        seen[id.index()] = true;
        raster = node.op == Op::Raster;
        ids.push(id);
    }
    if g.outputs.iter().any(|i| !seen[i.index()]) {
        return Err("MLIR dropped an output".into());
    }
    let mut layout = Vec::new();
    let mut commands = Vec::new();
    if let Some(shape) = g.region(&ids)? {
        commands = shape.decode(&code[..raw.bytes])?;
        let width = shape.bounces as usize - 1;
        if raw.slots != width * shape.mask.count_ones() as usize {
            return Err("incomplete live scratch allocation".into());
        }
        layout.extend(slots[..width].iter().copied().map(usize::from));
        if width > 0
            && (slots[..raw.slots]
                .chunks_exact(width)
                .any(|v| v != &slots[..width])
                || layout.iter().any(|&i| i >= width.min(2))
                || layout.windows(2).any(|p| p[0] == p[1]))
        {
            return Err("incompatible scratch lifetimes".into());
        }
    } else if raw.bytes != 0 || raw.slots != 0 {
        return Err("unexpected native light region".into());
    }
    let mut runs = Vec::new();
    if let Some(bytes) = filters {
        for (start, &value) in bytes[..raw.tasks].iter().enumerate() {
            if value != 0 {
                runs.push(FilterRun {
                    start,
                    depth: (value & !8) as usize,
                    keep_first: value & 8 != 0,
                });
            }
        }
        validate_runs(g, &ids, &runs)?;
    }
    let receiver_taps = u8::try_from(raw.receiver_taps).map_err(|_| "invalid PCF sample count")?;
    let single_shadow = match raw.single_shadow {
        0 => false,
        1 => true,
        _ => return Err("invalid single shadow flag".into()),
    };
    validate_receiver(g, &ids, receiver_taps, single_shadow)?;
    t.decode_ns = start.elapsed().as_nanos() as u64;
    Ok(ExecutionPlan {
        order: ids,
        receiver_taps,
        single_shadow,
        filters: runs,
        commands,
        slots: layout,
    })
}

// A compiler may omit a candidate or choose a shorter prefix. Verify only
// the ranges it actually exports against the original dependency contracts.
fn validate_runs(g: &RenderGraph, ids: &[Id], runs: &[FilterRun]) -> Result<(), String> {
    let mut uses = vec![0usize; g.nodes.len()];
    for dep in ids
        .iter()
        .flat_map(|id| &g.nodes[id.index()].inputs)
        .chain(&g.outputs)
    {
        uses[dep.index()] += 1;
    }
    for run in runs {
        let end = run
            .start
            .checked_add(run.depth)
            .ok_or("invalid filter length")?;
        let chain = ids
            .get(run.start..end)
            .ok_or("filter chain out of bounds")?;
        let head = *chain.first().ok_or("empty filter chain")?;
        let op = g.nodes[head.index()].op;
        if run.depth < 2
            || !matches!(op, Op::Filter | Op::DepthInterval)
            || (op == Op::DepthInterval && run.depth > 4)
            || (!run.keep_first && uses[head.index()] != 1)
        {
            return Err("filter drops a retained input".into());
        }
        for (offset, edge) in chain.windows(2).enumerate() {
            let next = &g.nodes[edge[1].index()];
            if next.op != op
                || next.inputs != [edge[0]]
                || (offset > 0 && op == Op::Filter && uses[edge[0].index()] != 1)
            {
                return Err("invalid filter dataflow".into());
            }
        }
    }
    Ok(())
}

// Check the proof against the actual input roles. Only MLIR selects a
// specialization. Texture and light bindings are certified again at draw time.
fn validate_receiver(g: &RenderGraph, ids: &[Id], taps: u8, single: bool) -> Result<(), String> {
    use view::Role;
    if taps == 0 {
        return if single {
            Err("missing receiver sample count".into())
        } else {
            Ok(())
        };
    }
    let mut receivers = ids
        .iter()
        .map(|id| &g.nodes[id.index()])
        .filter(|n| n.role == Role::Forward);
    let node = receivers.next().ok_or("missing receiver")?;
    let (mut atlas, mut clusters) = (false, false);
    for &input in &node.inputs {
        match g.nodes[input.index()].role {
            Role::Atlas(n, one) if !atlas && n == taps && (!single || one) => atlas = true,
            Role::Clusters(_) if !clusters => clusters = true,
            Role::Other => continue,
            _ => return Err("incompatible receiver inputs".into()),
        }
        if single
            && (g.outputs.contains(&input)
                || ids
                    .iter()
                    .filter(|i| g.nodes[i.index()].inputs.contains(&input))
                    .count()
                    != 1)
        {
            return Err("shared shadow input".into());
        }
    }
    if !atlas || !clusters || receivers.next().is_some() {
        return Err("unproven shadow or cluster layout".into());
    }
    Ok(())
}
