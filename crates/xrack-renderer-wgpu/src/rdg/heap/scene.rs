//! A two-epoch allocation for the ordinary viewport. The final opaque
//! composite retires the first set of images. Only private pyramid levels
//! that cannot escape the display handoff can replace them.
use super::*;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct ViewAllocator {
    pool: Pool,
    target: u64,
    previous: Vec<pool::Lease>,
}
impl ViewAllocator {
    pub(crate) fn new(
        lane: &ComputeLane,
        budget: GraphBudget,
        previous: Option<&Activation>,
    ) -> Option<Self> {
        let target = budget.transient.into_iter().chain(budget.total).min()?;
        if !adaptive()
            || !matches!(
                lane.device.adapter_info().backend,
                wgpu::Backend::Vulkan | wgpu::Backend::Dx12
            )
        {
            return None;
        }
        Some(Self {
            pool: lane.heaps.clone(),
            target,
            previous: previous
                .filter(|v| v.phase == 1)
                .map(|v| v.lease.reservations.clone())
                .unwrap_or_default(),
        })
    }

    pub(crate) fn plan(
        &self,
        d: &wgpu::Device,
        plan: &Plan,
        lighting_slots: usize,
        levels: &[Option<usize>],
        storage: bool,
    ) -> Result<Option<ViewImages>, String> {
        if plan.memory().primary() <= self.target || lighting_slots == 0 {
            return Ok(None);
        }
        let mut owners = vec![None; plan.slots.len()];
        let mut shared = BTreeSet::new();
        for r in plan.resources.iter().flatten() {
            if let Some(i) = r.slot {
                if r.exported || r.imported || owners[i].replace(r).is_some() {
                    shared.insert(i);
                }
            }
        }
        let mut slots = [Vec::new(), Vec::new()];
        let mut graph = FrameGraph::default();
        let mut source = Vec::new();
        for (slot, life) in owners.into_iter().enumerate() {
            let Some(life) = life else { continue };
            if shared.contains(&slot) || levels.first().copied().flatten() == Some(slot) {
                continue;
            }
            let Kind::Image {
                format,
                mips: 1,
                layers: 1,
                ..
            } = life.kind
            else {
                continue;
            };
            if !formats::supported(format) || format.is_depth_stencil_format() {
                continue;
            }
            let phase = if slot < lighting_slots {
                0
            } else if levels.contains(&Some(slot)) {
                1
            } else {
                continue;
            };
            let id = graph.resource(life.name.clone(), life.kind, false);
            slots[phase].push(id.all(Access::Color));
            source.push((id, slot, life));
        }
        if slots.iter().any(Vec::is_empty) {
            return Ok(None);
        }
        let mut boundary = [usize::MAX, 0];
        for (_, slot, r) in &source {
            if *slot < lighting_slots {
                boundary[1] = boundary[1].max(r.last)
            } else {
                boundary[0] = boundary[0].min(r.first)
            }
        }
        if boundary[1] >= boundary[0] {
            return Ok(None);
        }
        let [screen, bloom] = slots;
        graph.pass("screen scratch", Pipe::Graphics, screen, true);
        graph.pass("pyramid scratch", Pipe::Graphics, bloom, true);
        let layout = graph.compile(false)?;
        // Exact-descriptor reuse is already materialized by the display
        // planner. Never give one wrapped view two different owners here.
        if layout.slots.len() != source.len() {
            return Ok(None);
        }
        let mut candidates = Image::gather(&graph, &layout, d);
        let mut by_slot = BTreeMap::new();
        for &(id, original, life) in &source {
            let slot = layout
                .lifetime(id)
                .and_then(|l| l.slot)
                .ok_or("missing viewport allocation")?;
            by_slot.insert(slot, (original, life));
        }
        for image in &mut candidates {
            let original = by_slot[&image.slot].0;
            image.usage |= wgpu::TextureUsages::TEXTURE_BINDING;
            if image.first == 1 && storage && levels.iter().take(4).any(|s| *s == Some(original)) {
                image.usage |= wgpu::TextureUsages::STORAGE_BINDING;
            }
        }
        candidates.retain(|image| {
            image
                .format
                .guaranteed_format_features(d.features())
                .allowed_usages
                .contains(image.usage)
        });
        let pool = self.pool.view(&self.previous);
        let placed = activate(d, &layout, &candidates, None, &pool)?;
        let report = &placed.report;
        if report.switches.is_empty()
            || report.heap_bytes >= report.unaliased_bytes
            || report.total_bytes >= layout.allocated_bytes
        {
            return Ok(None);
        }
        if report
            .switches
            .iter()
            .any(|s| s.split() || s.last_use != 0 || s.acquire != 1)
        {
            return Err("unexpected viewport ownership sequence".into());
        }
        let mut views = BTreeMap::new();
        let mut ids = Vec::new();
        let mut payload = 0u64;
        let mut init = [0, 1].map(|_| {
            d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("XRack viewport heap activation"),
            })
        });
        for image in &report.slots {
            let Some(t) = placed.textures.get(&image.slot) else {
                return Err("unbound placed image".into());
            };
            let (slot, life) = by_slot[&image.slot];
            if image.first > 1 || image.first != image.last {
                return Err("overlapping viewport allocation".into());
            }
            // Start the new resource in a defined state on both APIs.
            // A tiled kernel can write only the active edge of a level.
            prime(&mut init[image.first], t, 0);
            ids.push(life.id);
            payload = payload.saturating_add(life.bytes);
            views.insert(slot, t.create_view(&Default::default()));
        }
        let mut initial = init.into_iter().enumerate();
        let (reservations, borrowed) = pool.reservations();
        let reused = report
            .slots
            .iter()
            .filter(|s| borrowed.get(s.heap) == Some(&true))
            .fold(0u64, |total, s| total.saturating_add(s.bytes));
        let shared = reservations
            .iter()
            .zip(&borrowed)
            .filter(|(_, hit)| **hit)
            .fold(0u64, |total, (r, _)| total.saturating_add(r.bytes()));
        let lease = Arc::new(ViewLease {
            markers: placed.markers,
            device: d.clone(),
            payload,
            reservations,
            shared,
            reused,
            report: placed.report,
            ids,
            plan: layout,
        });
        let mut next = || {
            initial.next().map(|(phase, e)| Activation {
                phase,
                lease: lease.clone(),
                commands: e.finish(),
            })
        };
        Ok(Some(ViewImages {
            views,
            begin: next(),
            end: next(),
        }))
    }
}

pub(crate) struct ViewImages {
    views: BTreeMap<usize, wgpu::TextureView>,
    pub(crate) begin: Option<Activation>,
    pub(crate) end: Option<Activation>,
}
impl ViewImages {
    pub(crate) fn get(&self, slot: usize) -> Option<&wgpu::TextureView> {
        self.views.get(&slot)
    }
}
pub(crate) struct ViewLease {
    // Drop native references before the owning device.
    markers: Markers,
    reservations: Vec<pool::Lease>,
    shared: u64,
    reused: u64,
    device: wgpu::Device,
    payload: u64,
    plan: Plan,
    report: HeapReport,
    ids: Vec<Resource>,
}

impl ViewLease {
    fn submit_epoch(
        &self,
        _queue: &wgpu::Queue,
        _phase: usize,
        _commands: wgpu::CommandBuffer,
    ) -> Result<wgpu::SubmissionIndex, String> {
        match &self.markers {
            Markers::Plain => Err("missing native heap markers".into()),
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "linux", target_os = "windows")
            ))]
            Markers::Vulkan(markers) => markers.submit_epoch(
                &self.device,
                _queue,
                vec![(_phase, _commands)],
                _phase == 0 && self.shared != 0,
            ),
            #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
            Markers::Dx12(markers) => markers.submit(_queue, vec![(_phase, _commands)]),
        }
    }
}

pub(crate) struct Activation {
    phase: usize,
    lease: Arc<ViewLease>,
    commands: wgpu::CommandBuffer,
}
impl Activation {
    pub(crate) fn resources(&self) -> &[Resource] {
        if self.phase == 0 {
            &self.lease.ids
        } else {
            &[]
        }
    }
    pub(in crate::rdg) fn charge(&self, m: &mut SceneMemory) {
        if self.phase != 0 {
            return;
        }
        let r = &self.lease.report;
        m.native_payload = m.native_payload.saturating_add(self.lease.payload);
        m.native_bytes = m
            .native_bytes
            .saturating_add(r.heap_bytes.saturating_sub(self.lease.shared));
        m.native_separate = m
            .native_separate
            .saturating_add(r.unaliased_bytes.saturating_sub(self.lease.reused));
        m.shared_between_views = m.shared_between_views.saturating_add(self.lease.shared);
        m.recycled_bytes = m.recycled_bytes.saturating_add(r.recycled_bytes);
        m.switches += r.switches.len();
    }
    pub(in crate::rdg) fn issue(self, queue: &wgpu::Queue) -> Result<Arc<ViewLease>, String> {
        self.lease.submit_epoch(queue, self.phase, self.commands)?;
        if self.phase == 0 {
            observe("viewport heap", &self.lease.plan);
            self.lease.report.emit(&self.lease.device, &self.lease.plan);
        }
        Ok(self.lease)
    }
}
