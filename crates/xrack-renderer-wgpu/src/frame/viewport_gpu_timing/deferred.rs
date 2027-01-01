//! Transcribe owned commands while a detachable viewport is being built.
//! Each independently recorded pass owns the preceding native encoder.
//! Copies and other raw commands keep their exact position in the submission.
use crate::rdg::{PassId, PassKind};
use std::{
    cell::{Cell, RefCell},
    num::NonZeroU32,
    ops::Range,
};
use wgpu::{
    BindGroup, Buffer, BufferSlice, CommandEncoder, ComputePass, Device, RenderPass, TextureView,
};
use xrack_runtime::scene3d::forward_view::Pass;

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static PHASE: Cell<Option<Stage>> = const { Cell::new(None) };
}

struct Session {
    // A synchronous scope key only. This address is never dereferenced.
    encoder: usize,
    device: Device,
    enabled: bool,
    packets: Vec<Packet>,
    block: Option<usize>,
    last_cut: usize,
    #[cfg(not(target_family = "wasm"))]
    queue: bool,
    #[cfg(not(target_family = "wasm"))]
    allocator: Option<crate::rdg::ViewAllocator>,
}

#[must_use]
pub(crate) struct Scope {
    prior: Option<Session>,
    phase: Option<Stage>,
}

impl Scope {
    pub(crate) fn start(
        device: &Device,
        encoder: &mut CommandEncoder,
        enabled: bool,
        prior_commands: bool,
    ) -> Option<Self> {
        if !enabled && !prior_commands {
            return None;
        }
        let prior = SESSION.replace(Some(Session {
            encoder: std::ptr::from_ref(encoder).addr(),
            device: device.clone(),
            enabled,
            packets: Vec::new(),
            block: None,
            last_cut: 0,
            #[cfg(not(target_family = "wasm"))]
            queue: false,
            #[cfg(not(target_family = "wasm"))]
            allocator: None,
        }));
        Some(Self {
            prior,
            phase: PHASE.take(),
        })
    }
    pub(crate) fn take(self) -> Vec<Packet> {
        SESSION.take().map_or_else(Vec::new, |s| s.packets)
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn configure(&self, queue: bool, allocator: Option<crate::rdg::ViewAllocator>) {
        SESSION.with_borrow_mut(|current| {
            if let Some(s) = current.as_mut().filter(|s| s.enabled) {
                s.queue = queue;
                s.allocator = allocator;
            }
        })
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn allocator(enc: &CommandEncoder) -> Option<crate::rdg::ViewAllocator> {
    SESSION.with_borrow(|current| {
        current
            .as_ref()
            .filter(|s| s.encoder == std::ptr::from_ref(enc).addr())
            .and_then(|s| s.allocator.clone())
    })
}

/// Seal the encoder at the ownership change, even when all work on
/// both sides uses the same consecutive recording block.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn activate(
    enc: &mut CommandEncoder,
    item: crate::rdg::Activation,
) -> Result<(), String> {
    SESSION.with_borrow_mut(|current| {
        let session = current
            .as_mut()
            .filter(|s| s.allocator.is_some() && s.encoder == std::ptr::from_ref(enc).addr())
            .ok_or("viewport activation lost its recording scope")?;
        let next = session.device.create_command_encoder(&Default::default());
        let before = std::mem::replace(enc, next);
        session.packets.push(Packet {
            phase: Stage {
                name: "heap activation",
                kind: PassKind::Custom,
                rest: &[],
                region: None,
                movable: false,
                resident: None,
                producer: None,
            },
            command: Command::Heap(before.finish(), Some(Box::new(item))),
        });
        session.last_cut = session.packets.len();
        Ok(())
    })
}

impl Drop for Scope {
    fn drop(&mut self) {
        SESSION.set(self.prior.take());
        PHASE.set(self.phase);
    }
}

/// Only use inside a region whose commands all use the recording wrappers.
/// Untyped encoders, query resolution and callbacks end a run. An explicit
/// block permits sharing an encoder. Moving a command also requires a
/// complete, typed schedule and validated packet bindings.
#[must_use]
pub(crate) struct Block {
    encoder: usize,
    prior: Option<usize>,
}

pub(crate) fn consecutive(enc: &CommandEncoder) -> Option<Block> {
    SESSION.with_borrow_mut(|session| {
        let s = session
            .as_mut()
            .filter(|s| s.enabled && s.encoder == std::ptr::from_ref(enc).addr())?;
        Some(Block {
            encoder: s.encoder,
            prior: s.block.replace(s.block.unwrap_or(s.packets.len())),
        })
    })
}
impl Drop for Block {
    fn drop(&mut self) {
        SESSION.with_borrow_mut(|session| {
            if let Some(s) = session.as_mut().filter(|s| s.encoder == self.encoder) {
                s.block = self.prior;
            }
        });
    }
}

pub(crate) fn cut(enc: &CommandEncoder) {
    SESSION.with_borrow_mut(|session| {
        if let Some(s) = session
            .as_mut()
            .filter(|s| s.encoder == std::ptr::from_ref(enc).addr())
        {
            s.last_cut = s.packets.len();
        }
    })
}

#[must_use]
pub(crate) struct Phase(Option<Stage>);

#[derive(Clone, Copy)]
pub(crate) struct Stage {
    pub(crate) name: &'static str,
    pub(crate) kind: PassKind,
    pub(crate) rest: &'static [PassKind],
    // Only contiguous regions with all commands accounted for may move.
    pub(crate) region: Option<[usize; 2]>,
    pub(crate) movable: bool,
    pub(crate) resident: Option<[usize; 2]>,
    pub(crate) producer: Option<Producer>,
}

/// Only internal operations with a closed set of writable resources can
/// participate in the forward permutation. A matching debug label alone
/// must never grant movement to a pass or an extension.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) enum Producer {
    Depth,
    Evaluate,
    Filter,
    Soften,
    Shadow,
    TriangleClear,
    Triangles,
    MaskClear,
    Clusters,
    MaskCopy,
    Forward,
}

impl Producer {
    pub(crate) fn keys(self) -> (PassKind, &'static [PassKind]) {
        use PassKind::*;
        match self {
            Self::Depth => (View(Pass::Depth), &[]),
            Self::Evaluate => (View(Pass::Evaluate), &[]),
            Self::Filter => (View(Pass::Evaluate), &[View(Pass::Soften)]),
            Self::Soften => (View(Pass::Soften), &[]),
            Self::Shadow => (View(Pass::Shadow), &[]),
            Self::TriangleClear => (ClearTriangleMasks, &[]),
            Self::Triangles => (
                View(Pass::Classify),
                &[View(Pass::Prefix), View(Pass::Emit)],
            ),
            Self::MaskClear => (ClearClusterMasks, &[]),
            Self::Clusters => (View(Pass::Clusters), &[]),
            Self::MaskCopy => (CopyClusterMasks, &[]),
            Self::Forward => (View(Pass::Forward), &[]),
        }
    }
    pub(crate) fn enter(self) -> Phase {
        let (kind, rest) = self.keys();
        let scope = group(kind, rest);
        if let Some(mut stage) = PHASE.get()
            && stage.resident.is_none()
        {
            stage.producer = Some(self);
            PHASE.set(Some(stage));
        }
        scope
    }
}

/// Unclassified commands cannot bind even if their label matches a pass.
pub(crate) fn phase(name: &'static str) -> Phase {
    stage(name, PassKind::Custom, &[], None, false)
}
pub(crate) fn group(kind: PassKind, rest: &'static [PassKind]) -> Phase {
    stage(kind.label(), kind, rest, None, false)
}
pub(crate) fn screen(name: &'static str, id: PassId, region: Option<[usize; 2]>) -> Phase {
    stage(name, PassKind::Screen(id), &[], region, region.is_some())
}
pub(crate) fn filter(kind: PassKind, index: usize, count: usize) -> Phase {
    debug_assert!(kind.is_filter());
    stage(kind.label(), kind, &[], Some([index, count]), false)
}
fn stage(
    name: &'static str,
    kind: PassKind,
    rest: &'static [PassKind],
    region: Option<[usize; 2]>,
    movable: bool,
) -> Phase {
    if let Some(current) = PHASE.get()
        && current.resident.is_some()
    {
        return Phase(Some(current));
    }
    Phase(PHASE.replace(Some(Stage {
        name,
        kind,
        rest,
        region,
        movable,
        resident: None,
        producer: None,
    })))
}
/// The resident region is the first block linked by the forward planner.
/// Use its physical command positions, including merged dispatches.
pub(crate) fn resident(start: usize, count: usize) -> Phase {
    Phase(PHASE.replace(Some(Stage {
        name: "GpuWorld",
        kind: PassKind::Resident,
        rest: &[],
        region: None,
        movable: false,
        resident: Some([start, count]),
        producer: None,
    })))
}

pub(crate) fn clear(encoder: &mut CommandEncoder, buffer: &Buffer) {
    if let Some(stage) = phase_for(encoder) {
        drop(Commit::new(
            encoder,
            stage,
            Operation::Clear(buffer.clone()),
        ));
    } else {
        encoder.clear_buffer(buffer, 0, None);
    }
}

/// A geometry batch has one logical clear, even when several meshes
/// contribute masks. Its writes stay together across worker cuts.
pub(crate) fn clear_batch<'a>(
    encoder: &mut CommandEncoder,
    buffers: impl Iterator<Item = &'a Buffer>,
) {
    if let Some(stage) = phase_for(encoder) {
        drop(Commit::new(
            encoder,
            stage,
            Operation::Clears(buffers.cloned().collect()),
        ));
    } else {
        for b in buffers {
            encoder.clear_buffer(b, 0, None);
        }
    }
}
#[cfg(not(target_family = "wasm"))]
pub(crate) fn wants_bindings() -> bool {
    SESSION.with_borrow(|current| current.as_ref().is_some_and(|s| s.queue))
}

/// A local split/merge probe would seal the very pair the queue controller
/// needs to compare. Defer that probe only for a real shadow in this block.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn pending_shadow(encoder: &CommandEncoder) -> bool {
    SESSION.with_borrow(|current| {
        let Some(s) = current
            .as_ref()
            .filter(|s| s.queue && s.encoder == std::ptr::from_ref(encoder).addr())
        else {
            return false;
        };
        s.block.is_some_and(|first| {
            s.packets[first.max(s.last_cut)..]
                .iter()
                .any(|p| p.producer() == Some(Producer::Shadow))
        })
    })
}

pub(crate) fn copy(
    encoder: &mut CommandEncoder,
    from: &Buffer,
    to: &Buffer,
    offset: u64,
    bytes: u64,
) {
    if let Some(stage) = phase_for(encoder) {
        drop(Commit::new(
            encoder,
            stage,
            Operation::Copy(from.clone(), to.clone(), offset, bytes),
        ));
    } else {
        encoder.copy_buffer_to_buffer(from, 0, to, offset, bytes);
    }
}
impl Drop for Phase {
    fn drop(&mut self) {
        PHASE.set(self.0);
    }
}

fn phase_for(encoder: &CommandEncoder) -> Option<Stage> {
    let phase = PHASE.get()?;
    SESSION.with_borrow(|current| {
        current
            .as_ref()
            .filter(|s| s.enabled && s.encoder == std::ptr::from_ref(encoder).addr())
            .map(|_| phase)
    })
}

pub(crate) fn accepts(encoder: &CommandEncoder) -> bool {
    phase_for(encoder).is_some()
}

pub(crate) fn split(index: usize, count: usize) -> Option<Phase> {
    let current = PHASE.get()?;
    if count == 2 && current.producer == Some(Producer::Filter) {
        Some(
            if index == 0 {
                Producer::Evaluate
            } else {
                Producer::Soften
            }
            .enter(),
        )
    } else {
        None
    }
}

#[cfg(test)]
thread_local! {static INLINE: Cell<bool> = const { Cell::new(false) };}
#[cfg(test)]
pub(crate) fn inline<T>(work: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            INLINE.set(self.0)
        }
    }
    let _guard = Restore(INLINE.replace(true));
    work()
}

pub(crate) fn active(encoder: &CommandEncoder) -> bool {
    SESSION.with_borrow(|current| {
        current
            .as_ref()
            .is_some_and(|s| s.enabled && s.encoder == std::ptr::from_ref(encoder).addr())
    })
}

pub(crate) fn queue_enabled(encoder: &CommandEncoder) -> bool {
    #[cfg(not(target_family = "wasm"))]
    {
        SESSION.with_borrow(|current| {
            current
                .as_ref()
                .is_some_and(|s| s.queue && s.encoder == std::ptr::from_ref(encoder).addr())
        })
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = encoder;
        false
    }
}

pub(crate) fn available() -> bool {
    #[cfg(test)]
    if INLINE.get() {
        return false;
    }
    !cfg!(target_family = "wasm")
        && crate::rdg::adaptive()
        && std::env::var("XRACK_RDG_SCENE").as_deref() != Ok("0")
}

pub(crate) struct Packet {
    pub(crate) phase: Stage,
    command: Command,
}

enum Head {
    Fixed(CommandEncoder),
    Continue(Device),
}
impl Head {
    fn encoder(self, prior: Option<CommandEncoder>) -> CommandEncoder {
        match self {
            Self::Fixed(e) => {
                debug_assert!(prior.is_none());
                e
            }
            Self::Continue(d) => {
                prior.unwrap_or_else(|| d.create_command_encoder(&Default::default()))
            }
        }
    }
}
enum Command {
    Pass(Head, Operation),
    Native(wgpu::CommandBuffer),
    #[cfg(not(target_family = "wasm"))]
    Heap(wgpu::CommandBuffer, Option<Box<crate::rdg::Activation>>),
}

/// A native reconstruction splits the primary encoder at the call site.
/// Keep both sides after any earlier deferred work in this submission.
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "windows")
))]
pub(crate) fn native_prefix(
    encoder: &CommandEncoder,
    pair: [wgpu::CommandBuffer; 2],
) -> Option<Box<[wgpu::CommandBuffer; 2]>> {
    SESSION.with_borrow_mut(|slot| {
        let Some(s) = slot
            .as_mut()
            .filter(|s| s.encoder == std::ptr::from_ref(encoder).addr())
        else {
            return Some(Box::new(pair));
        };
        for (name, cmd) in ["pre-reconstruction", "native reconstruction"]
            .into_iter()
            .zip(pair)
        {
            s.packets.push(Packet {
                phase: Stage {
                    name,
                    kind: PassKind::Custom,
                    rest: &[],
                    region: None,
                    movable: false,
                    resident: None,
                    producer: None,
                },
                command: Command::Native(cmd),
            });
        }
        s.last_cut = s.packets.len();
        None
    })
}

enum Operation {
    Raster(Raster),
    Compute(Kernel),
    Clear(Buffer),
    Clears(Vec<Buffer>),
    Copy(Buffer, Buffer, u64, u64),
    Display(crate::scene3d::DisplayDraw),
    #[cfg(not(target_family = "wasm"))]
    Boundary {
        fork: bool,
        stamp: Option<(wgpu::QuerySet, u32)>,
    },
}

impl Operation {
    fn encode(self, enc: &mut CommandEncoder) {
        match self {
            Self::Raster(r) => {
                drop(r.open(enc));
            }
            Self::Compute(c) => c.encode(enc),
            Self::Clear(b) => enc.clear_buffer(&b, 0, None),
            Self::Clears(buffers) => {
                for b in buffers {
                    enc.clear_buffer(&b, 0, None);
                }
            }
            Self::Copy(from, to, offset, bytes) => {
                enc.copy_buffer_to_buffer(&from, 0, &to, offset, bytes)
            }
            Self::Display(d) => d.encode(enc),
            #[cfg(not(target_family = "wasm"))]
            Self::Boundary { stamp, .. } => {
                if let Some((set, index)) = stamp {
                    enc.write_timestamp(&set, index);
                }
            }
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn offer(
    encoder: &CommandEncoder,
    producer: Producer,
    build: impl FnOnce() -> crate::rdg::scene_queue::Request,
) {
    SESSION.with_borrow_mut(|current| {
        if let Some(s) = current.as_mut()
            && s.queue
            && s.encoder == std::ptr::from_ref(encoder).addr()
            && let Some(p) = s.packets.last_mut()
            && p.producer() == Some(producer)
            && let Command::Pass(_, Operation::Compute(kernel)) = &mut p.command
        {
            kernel.request = Some(Box::new(build()));
        }
    })
}

#[cfg(not(target_family = "wasm"))]
pub(crate) struct Body(Operation);
#[cfg(not(target_family = "wasm"))]
impl Body {
    pub(crate) fn record(self, encoder: &mut CommandEncoder) {
        self.0.encode(encoder);
    }
    /// Evaluation runs independently. The selected filter keeps its original
    /// pipeline, workgroup, bindings and live specialization.
    pub(crate) fn after_first_grid(&self) -> Result<Self, String> {
        let Operation::Compute(k) = &self.0 else {
            return Err("expected a compute body".into());
        };
        let end = k
            .commands
            .iter()
            .position(|op| matches!(op, Dispatch::Grid(_)))
            .ok_or("missing dispatch")?;
        Ok(Self(Operation::Compute(Kernel {
            label: k.label.clone(),
            commands: k.commands[end + 1..].to_vec(),
            stamp: None,
            request: None,
        })))
    }
    pub(crate) fn duplicate(&self) -> Self {
        Self(match &self.0 {
            Operation::Raster(r) => Operation::Raster(r.clone()),
            Operation::Clear(b) => Operation::Clear(b.clone()),
            Operation::Clears(b) => Operation::Clears(b.clone()),
            Operation::Copy(a, b, i, n) => Operation::Copy(a.clone(), b.clone(), *i, *n),
            _ => unreachable!("only closed graphics and transfer commands may be duplicated"),
        })
    }
}

#[cfg(not(target_family = "wasm"))]
impl Packet {
    pub(crate) fn request(&mut self) -> Option<Box<crate::rdg::scene_queue::Request>> {
        let Command::Pass(_, Operation::Compute(kernel)) = &mut self.command else {
            return None;
        };
        kernel.request.take()
    }
    pub(crate) fn placed(&self) -> &[crate::rdg::Resource] {
        match &self.command {
            Command::Heap(_, Some(v)) => v.resources(),
            _ => &[],
        }
    }
    pub(crate) fn activation(&self) -> Option<&crate::rdg::Activation> {
        match &self.command {
            Command::Heap(_, Some(v)) => Some(v),
            _ => None,
        }
    }
    pub(crate) fn take_activation(&mut self) -> Option<Box<crate::rdg::Activation>> {
        match &mut self.command {
            Command::Heap(_, slot) => slot.take(),
            _ => None,
        }
    }
    pub(crate) fn stamp(&self) -> Option<Stamp> {
        let Command::Pass(_, Operation::Compute(k)) = &self.command else {
            return None;
        };
        k.stamp.clone()
    }
    pub(crate) fn depth_target(&self) -> Option<(&wgpu::Texture, usize)> {
        let Command::Pass(_, Operation::Raster(r)) = &self.command else {
            return None;
        };
        let depth = r.depth.as_ref()?;
        if !matches!(depth.depth?.load, wgpu::LoadOp::Clear(_)) {
            return None;
        }
        Some((depth.view.texture(), r.commands.len()))
    }
    pub(crate) fn detach(&mut self, fork: bool, stamp: Option<(wgpu::QuerySet, u32)>) -> Body {
        let Command::Pass(_, body) = &mut self.command else {
            unreachable!("native cut was checked")
        };
        let mut op = std::mem::replace(body, Operation::Boundary { fork, stamp });
        if let Operation::Compute(k) = &mut op {
            k.stamp = None;
        }
        Body(op)
    }
    pub(crate) fn fork(&self) -> bool {
        matches!(
            self.command,
            Command::Heap(..) | Command::Pass(_, Operation::Boundary { fork: true, .. })
        )
    }
}
impl Packet {
    /// A split kernel, a raw pass or a multi-draw atlas needs a different
    /// command map. Do not infer its coverage from a shared stage name.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn producer(&self) -> Option<Producer> {
        let producer = self.phase.producer?;
        let Command::Pass(_, body) = &self.command else {
            return None;
        };
        let ok = match (producer, body) {
            (Producer::Depth | Producer::Shadow, Operation::Raster(pass)) => {
                pass.depth.is_some() && pass.colors.iter().all(Option::is_none)
            }
            (Producer::Forward, Operation::Raster(pass)) => pass.colors.iter().any(Option::is_some),
            (Producer::TriangleClear, Operation::Clears(v)) => !v.is_empty(),
            (Producer::MaskClear, Operation::Clear(_)) => true,
            (Producer::MaskCopy, Operation::Copy(..)) => true,
            (stage, Operation::Compute(k)) => {
                let n = k
                    .commands
                    .iter()
                    .filter(|op| matches!(op, Dispatch::Grid(_)))
                    .count();
                match stage {
                    Producer::Filter => n == 2,
                    Producer::Triangles => n > 0 && n.is_multiple_of(3),
                    Producer::Evaluate | Producer::Soften | Producer::Clusters => n == 1,
                    _ => false,
                }
            }
            _ => false,
        };
        ok.then_some(producer)
    }

    pub(crate) fn display(before: CommandEncoder, draw: crate::scene3d::DisplayDraw) -> Self {
        Self {
            phase: Stage {
                name: "display transform",
                kind: PassKind::DisplayTransform,
                rest: &[],
                region: None,
                movable: false,
                resident: None,
                producer: None,
            },
            command: Command::Pass(Head::Fixed(before), Operation::Display(draw)),
        }
    }
    /// The compiled permutation applies to draw bodies only. Native copies
    /// and the initial encoder stay at their original submission indices.
    pub(crate) fn swap_body(&mut self, rhs: &mut Self) {
        let (Command::Pass(_, a), Command::Pass(_, b)) = (&mut self.command, &mut rhs.command)
        else {
            unreachable!("native commands cannot appear in a movable region")
        };
        std::mem::swap(a, b);
        std::mem::swap(&mut self.phase, &mut rhs.phase);
    }
    pub(crate) fn follows(&self) -> bool {
        matches!(self.command, Command::Pass(Head::Continue(_), _))
    }
    pub(crate) fn append(
        self,
        current: &mut Option<CommandEncoder>,
        join: bool,
    ) -> Option<wgpu::CommandBuffer> {
        #[cfg(not(target_family = "wasm"))]
        let join = join && !self.fork();
        match self.command {
            #[cfg(not(target_family = "wasm"))]
            Command::Heap(buffer, marker) => {
                assert!(
                    marker.is_none() && current.is_none(),
                    "missing viewport ownership cut"
                );
                Some(buffer)
            }
            Command::Native(buffer) => {
                debug_assert!(current.is_none());
                Some(buffer)
            }
            Command::Pass(head, operation) => {
                let mut encoder = head.encoder(current.take());
                operation.encode(&mut encoder);
                if join {
                    *current = Some(encoder);
                    None
                } else {
                    Some(encoder.finish())
                }
            }
        }
    }
    pub(crate) fn finish(self) -> wgpu::CommandBuffer {
        match self.command {
            #[cfg(not(target_family = "wasm"))]
            Command::Heap(buffer, marker) => {
                assert!(marker.is_none(), "unclaimed viewport activation");
                buffer
            }
            Command::Native(buffer) => buffer,
            Command::Pass(head, operation) => {
                let mut before = head.encoder(None);
                operation.encode(&mut before);
                before.finish()
            }
        }
    }
}

// Borrow the original encoder for the same lifetime as a normal wgpu pass.
// A raw escape replays the prefix once into that encoder and leaves it open.
struct Pending<'a, T> {
    encoder: &'a mut CommandEncoder,
    stage: Stage,
    body: T,
}
struct Commit<'a, T: Into<Operation>>(Option<Box<Pending<'a, T>>>);
impl<'a, T: Into<Operation>> Commit<'a, T> {
    fn new(encoder: &'a mut CommandEncoder, stage: Stage, body: T) -> Self {
        Self(Some(Box::new(Pending {
            encoder,
            stage,
            body,
        })))
    }
    fn body(&mut self) -> &mut T {
        let Some(v) = &mut self.0 else {
            unreachable!("pass already opened")
        };
        &mut v.body
    }
    fn extract(&mut self) -> Pending<'a, T> {
        let Some(p) = self.0.take() else {
            unreachable!("pass already opened")
        };
        *p
    }
}
impl<T: Into<Operation>> Drop for Commit<'_, T> {
    fn drop(&mut self) {
        let Some(p) = self.0.take() else { return };
        let Pending {
            encoder,
            stage,
            body,
        } = *p;
        let op = body.into();
        let id = std::ptr::from_ref(encoder).addr();
        SESSION.with_borrow_mut(|slot| {
            let Some(s) = slot.as_mut().filter(|s| s.encoder == id) else {
                op.encode(encoder);
                return;
            };
            let series = stage.region.is_some_and(|[i, n]| {
                i > 0
                    && s.packets
                        .last()
                        .is_some_and(|p| p.phase.region == Some([i - 1, n]))
            });
            if s.last_cut < s.packets.len()
                && (series || s.block.is_some_and(|first| first < s.packets.len()))
            {
                s.packets.push(Packet {
                    phase: stage,
                    command: Command::Pass(Head::Continue(s.device.clone()), op),
                });
                return;
            }
            let next = s
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("XRack viewport continuation"),
                });
            let before = std::mem::replace(encoder, next);
            s.packets.push(Packet {
                phase: stage,
                command: Command::Pass(Head::Fixed(before), op),
            });
        });
    }
}

#[derive(Clone)]
struct Color {
    view: TextureView,
    slice: Option<u32>,
    resolve: Option<TextureView>,
    ops: wgpu::Operations<wgpu::Color>,
}
#[derive(Clone)]
struct Depth {
    view: TextureView,
    depth: Option<wgpu::Operations<f32>>,
    stencil: Option<wgpu::Operations<u32>>,
}
// Reserve the query on the originating viewport. The worker only writes
// its two assigned indices. All query resolves follow the scene stage.
type Stamp = (wgpu::QuerySet, Option<u32>, Option<u32>);
#[derive(Clone)]
struct Raster {
    stamp: Option<Stamp>,
    label: Option<String>,
    colors: Vec<Option<Color>>,
    depth: Option<Depth>,
    mask: Option<NonZeroU32>,
    commands: Vec<Draw>,
}
impl From<Raster> for Operation {
    fn from(v: Raster) -> Self {
        Self::Raster(v)
    }
}
type Slice = (Buffer, Range<u64>);
fn owned(slice: BufferSlice<'_>) -> Slice {
    (
        slice.buffer().clone(),
        slice.offset()..slice.offset() + slice.size(),
    )
}
#[derive(Clone)]
enum Draw {
    Pipeline(wgpu::RenderPipeline),
    Bind(u32, Option<BindGroup>, Vec<u32>),
    Vertex(u32, Option<Slice>),
    Index(Slice, wgpu::IndexFormat),
    Blend(wgpu::Color),
    Scissor([u32; 4]),
    Viewport([f32; 6]),
    Stencil(u32),
    Bundle(wgpu::RenderBundle),
    Linear(Range<u32>, Range<u32>),
    Indexed(Range<u32>, i32, Range<u32>),
    Indirect(Buffer, u64, bool),
    Multi(Buffer, u64, u32, bool),
}

impl Raster {
    fn new(d: &wgpu::RenderPassDescriptor<'_>) -> Self {
        Self {
            label: d.label.map(str::to_owned),
            stamp: d.timestamp_writes.as_ref().map(|w| {
                (
                    w.query_set.clone(),
                    w.beginning_of_pass_write_index,
                    w.end_of_pass_write_index,
                )
            }),
            colors: d
                .color_attachments
                .iter()
                .map(|slot| {
                    slot.as_ref().map(|a| Color {
                        view: a.view.clone(),
                        slice: a.depth_slice,
                        resolve: a.resolve_target.cloned(),
                        ops: a.ops,
                    })
                })
                .collect(),
            depth: d.depth_stencil_attachment.as_ref().map(|a| Depth {
                view: a.view.clone(),
                depth: a.depth_ops,
                stencil: a.stencil_ops,
            }),
            mask: d.multiview_mask,
            commands: Vec::with_capacity(4),
        }
    }
    fn open(self, encoder: &mut CommandEncoder) -> RenderPass<'_> {
        let colors = self
            .colors
            .iter()
            .map(|slot| {
                slot.as_ref().map(|a| wgpu::RenderPassColorAttachment {
                    view: &a.view,
                    depth_slice: a.slice,
                    resolve_target: a.resolve.as_ref(),
                    ops: a.ops,
                })
            })
            .collect::<Vec<_>>();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: self.label.as_deref(),
            color_attachments: &colors,
            depth_stencil_attachment: self.depth.as_ref().map(|a| {
                wgpu::RenderPassDepthStencilAttachment {
                    view: &a.view,
                    depth_ops: a.depth,
                    stencil_ops: a.stencil,
                }
            }),
            multiview_mask: self.mask,
            timestamp_writes: self.stamp.as_ref().map(|(q, a, b)| {
                wgpu::RenderPassTimestampWrites {
                    query_set: q,
                    beginning_of_pass_write_index: *a,
                    end_of_pass_write_index: *b,
                }
            }),
            ..Default::default()
        });
        for command in self.commands {
            match command {
                Draw::Pipeline(p) => pass.set_pipeline(&p),
                Draw::Bind(i, b, offsets) => pass.set_bind_group(i, b.as_ref(), &offsets),
                Draw::Vertex(i, slice) => {
                    pass.set_vertex_buffer(i, slice.as_ref().map(|(b, r)| b.slice(r.clone())))
                }
                Draw::Index((b, r), fmt) => pass.set_index_buffer(b.slice(r), fmt),
                Draw::Blend(color) => pass.set_blend_constant(color),
                Draw::Scissor([x, y, w, h]) => pass.set_scissor_rect(x, y, w, h),
                Draw::Viewport([x, y, w, h, n, f]) => pass.set_viewport(x, y, w, h, n, f),
                Draw::Stencil(v) => pass.set_stencil_reference(v),
                Draw::Bundle(b) => pass.execute_bundles([&b]),
                Draw::Linear(v, i) => pass.draw(v, i),
                Draw::Indexed(r, base, i) => pass.draw_indexed(r, base, i),
                Draw::Multi(b, offset, count, true) => {
                    pass.multi_draw_indexed_indirect(&b, offset, count)
                }
                Draw::Multi(b, offset, count, false) => pass.multi_draw_indirect(&b, offset, count),
                Draw::Indirect(buffer, offset, false) => pass.draw_indirect(&buffer, offset),
                Draw::Indirect(buffer, offset, true) => pass.draw_indexed_indirect(&buffer, offset),
            }
        }
        pass
    }
}
enum RasterTarget<'a> {
    Immediate(RenderPass<'a>),
    Pending(Commit<'a, Raster>),
}
pub(super) struct Render<'a>(RasterTarget<'a>);
impl<'a> Render<'a> {
    pub fn new(enc: &'a mut CommandEncoder, d: &wgpu::RenderPassDescriptor<'_>) -> Self {
        if d.occlusion_query_set.is_none()
            && let Some(stage) = phase_for(enc)
        {
            return Self(RasterTarget::Pending(Commit::new(
                enc,
                stage,
                Raster::new(d),
            )));
        }
        cut(enc);
        Self(RasterTarget::Immediate(enc.begin_render_pass(d)))
    }
    pub fn raw(self) -> RenderPass<'a> {
        match self.0 {
            RasterTarget::Immediate(p) => p,
            RasterTarget::Pending(mut v) => {
                let p = v.extract();
                cut(p.encoder);
                p.body.open(p.encoder)
            }
        }
    }
    pub fn raw_mut(&mut self) -> &mut RenderPass<'a> {
        if let RasterTarget::Pending(v) = &mut self.0 {
            let p = v.extract();
            cut(p.encoder);
            self.0 = RasterTarget::Immediate(p.body.open(p.encoder));
        }
        let RasterTarget::Immediate(p) = &mut self.0 else {
            unreachable!("raw pass is open")
        };
        p
    }
    #[inline]
    fn apply(&mut self, native: impl FnOnce(&mut RenderPass<'a>), defer: impl FnOnce() -> Draw) {
        match &mut self.0 {
            RasterTarget::Immediate(p) => native(p),
            RasterTarget::Pending(v) => v.body().commands.push(defer()),
        }
    }
    pub fn execute(&mut self, b: &wgpu::RenderBundle) {
        self.apply(|p| p.execute_bundles([b]), || Draw::Bundle(b.clone()))
    }
    pub fn set_bind_group(&mut self, i: u32, group: Option<&BindGroup>, off: &[u32]) {
        self.apply(
            |p| p.set_bind_group(i, group, off),
            || Draw::Bind(i, group.cloned(), off.to_vec()),
        )
    }
    pub fn set_vertex_buffer(&mut self, i: u32, slice: Option<BufferSlice<'_>>) {
        self.apply(
            |p| p.set_vertex_buffer(i, slice),
            || Draw::Vertex(i, slice.map(owned)),
        )
    }
    pub fn set_index_buffer(&mut self, slice: BufferSlice<'_>, fmt: wgpu::IndexFormat) {
        self.apply(
            |p| p.set_index_buffer(slice, fmt),
            || Draw::Index(owned(slice), fmt),
        )
    }
    pub fn set_pipeline(&mut self, b: &wgpu::RenderPipeline) {
        self.apply(|p| p.set_pipeline(b), || Draw::Pipeline(b.clone()))
    }
    pub fn set_blend_constant(&mut self, c: wgpu::Color) {
        self.apply(|p| p.set_blend_constant(c), || Draw::Blend(c))
    }
    pub fn set_stencil_reference(&mut self, v: u32) {
        self.apply(|p| p.set_stencil_reference(v), || Draw::Stencil(v))
    }
    pub fn set_scissor_rect(&mut self, x: u32, y: u32, w: u32, h: u32) {
        self.apply(
            |p| p.set_scissor_rect(x, y, w, h),
            || Draw::Scissor([x, y, w, h]),
        )
    }
    pub fn set_viewport(&mut self, x: f32, y: f32, w: f32, h: f32, n: f32, f: f32) {
        self.apply(
            |p| p.set_viewport(x, y, w, h, n, f),
            || Draw::Viewport([x, y, w, h, n, f]),
        )
    }
    pub fn draw(&mut self, v: Range<u32>, i: Range<u32>) {
        match &mut self.0 {
            RasterTarget::Immediate(p) => p.draw(v, i),
            RasterTarget::Pending(p) => p.body().commands.push(Draw::Linear(v, i)),
        }
    }
    pub fn draw_indexed(&mut self, v: Range<u32>, base: i32, i: Range<u32>) {
        match &mut self.0 {
            RasterTarget::Immediate(p) => p.draw_indexed(v, base, i),
            RasterTarget::Pending(p) => p.body().commands.push(Draw::Indexed(v, base, i)),
        }
    }
    pub fn indirect_group(&mut self, b: &Buffer, offset: u64, count: u32, indexed: bool) {
        self.apply(
            |p| {
                if indexed {
                    p.multi_draw_indexed_indirect(b, offset, count)
                } else {
                    p.multi_draw_indirect(b, offset, count)
                }
            },
            || Draw::Multi(b.clone(), offset, count, indexed),
        )
    }
    pub fn indirect(&mut self, b: &Buffer, offset: u64, indexed: bool) {
        self.apply(
            |p| {
                if indexed {
                    p.draw_indexed_indirect(b, offset)
                } else {
                    p.draw_indirect(b, offset)
                }
            },
            || Draw::Indirect(b.clone(), offset, indexed),
        )
    }
}

struct Kernel {
    stamp: Option<Stamp>,
    label: Option<String>,
    commands: Vec<Dispatch>,
    #[cfg(not(target_family = "wasm"))]
    request: Option<Box<crate::rdg::scene_queue::Request>>,
}
impl From<Kernel> for Operation {
    fn from(v: Kernel) -> Self {
        Self::Compute(v)
    }
}
#[derive(Clone)]
enum Dispatch {
    Pipeline(wgpu::ComputePipeline),
    Bind(u32, Option<BindGroup>, Vec<u32>),
    Kernel(std::sync::Arc<crate::rdg::KernelGroup>),
    Grid([u32; 3]),
    Indirect(Buffer, u64),
}
impl Kernel {
    fn encode(self, encoder: &mut CommandEncoder) {
        let mut p = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: self.label.as_deref(),
            timestamp_writes: self.stamp.as_ref().map(|(q, a, b)| {
                wgpu::ComputePassTimestampWrites {
                    query_set: q,
                    beginning_of_pass_write_index: *a,
                    end_of_pass_write_index: *b,
                }
            }),
        });
        for cmd in self.commands {
            match cmd {
                Dispatch::Pipeline(pipeline) => p.set_pipeline(&pipeline),
                Dispatch::Kernel(group) => p.set_bind_group(0, group.bind(), &[]),
                Dispatch::Bind(index, b, offsets) => p.set_bind_group(index, b.as_ref(), &offsets),
                Dispatch::Grid([x, y, z]) => p.dispatch_workgroups(x, y, z),
                Dispatch::Indirect(b, offset) => p.dispatch_workgroups_indirect(&b, offset),
            }
        }
    }
}
enum ComputeTarget<'a> {
    Immediate(ComputePass<'a>),
    Pending(Commit<'a, Kernel>),
}
pub(super) struct Compute<'a>(ComputeTarget<'a>);
impl<'a> Compute<'a> {
    pub fn set_kernel_group(&mut self, group: std::sync::Arc<crate::rdg::KernelGroup>) {
        match &mut self.0 {
            ComputeTarget::Immediate(p) => p.set_bind_group(0, group.bind(), &[]),
            ComputeTarget::Pending(v) => v.body().commands.push(Dispatch::Kernel(group)),
        }
    }
    pub fn new(enc: &'a mut CommandEncoder, d: &wgpu::ComputePassDescriptor<'_>) -> Self {
        if let Some(stage) = phase_for(enc) {
            return Self(ComputeTarget::Pending(Commit::new(
                enc,
                stage,
                Kernel {
                    #[cfg(not(target_family = "wasm"))]
                    request: None,
                    stamp: d.timestamp_writes.as_ref().map(|w| {
                        (
                            w.query_set.clone(),
                            w.beginning_of_pass_write_index,
                            w.end_of_pass_write_index,
                        )
                    }),
                    label: d.label.map(str::to_owned),
                    commands: Vec::with_capacity(3),
                },
            )));
        }
        cut(enc);
        Self(ComputeTarget::Immediate(enc.begin_compute_pass(d)))
    }
    #[inline]
    fn apply(
        &mut self,
        native: impl FnOnce(&mut ComputePass<'a>),
        defer: impl FnOnce() -> Dispatch,
    ) {
        match &mut self.0 {
            ComputeTarget::Immediate(p) => native(p),
            ComputeTarget::Pending(v) => v.body().commands.push(defer()),
        }
    }
    pub fn set_bind_group(&mut self, i: u32, group: Option<&BindGroup>, off: &[u32]) {
        self.apply(
            |p| p.set_bind_group(i, group, off),
            || Dispatch::Bind(i, group.cloned(), off.to_vec()),
        )
    }
    pub fn set_pipeline(&mut self, b: &wgpu::ComputePipeline) {
        self.apply(|p| p.set_pipeline(b), || Dispatch::Pipeline(b.clone()))
    }
    pub fn dispatch_workgroups(&mut self, x: u32, y: u32, z: u32) {
        self.apply(
            |p| p.dispatch_workgroups(x, y, z),
            || Dispatch::Grid([x, y, z]),
        )
    }
    pub fn dispatch_workgroups_indirect(&mut self, b: &Buffer, offset: u64) {
        self.apply(
            |p| p.dispatch_workgroups_indirect(b, offset),
            || Dispatch::Indirect(b.clone(), offset),
        )
    }
}
