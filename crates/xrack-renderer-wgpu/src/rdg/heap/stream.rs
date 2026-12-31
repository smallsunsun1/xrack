//! Keep the native alias commands and the ordinary command buffers in
//! one stream. Each marker precedes the next owner's wgpu transitions,
//! including when the intervening work was issued on the compute queue.
use super::*;
use std::sync::Arc;

pub(in crate::rdg) struct Ownership {
    markers: Markers,
    before: BTreeSet<usize>,
    after: BTreeSet<usize>,
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    releases: BTreeMap<usize, Vec<Resource>>,
    // Drop native objects before releasing the device's backend library.
    device: wgpu::Device,
}
impl Ownership {
    pub(super) fn new(
        device: &wgpu::Device,
        plan: &Plan,
        report: &HeapReport,
        markers: Markers,
    ) -> Result<Option<Arc<Self>>, String> {
        if report.switches.is_empty() {
            return Ok(None);
        }
        let mut before = BTreeSet::new();
        let mut after = BTreeSet::new();
        #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
        let mut releases = BTreeMap::<usize, Vec<Resource>>::new();
        for s in &report.switches {
            before.insert(s.acquire);
            if !s.split() {
                continue;
            }
            after.insert(s.release);
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            if matches!(markers, Markers::Dx12(_)) {
                let id = plan
                    .resources
                    .iter()
                    .flatten()
                    .find(|r| r.slot == Some(s.previous) && r.last == s.last_use)
                    .ok_or("missing outgoing alias owner")?
                    .id;
                releases.entry(s.release).or_default().push(id);
            }
        }
        let _ = plan;
        Ok(Some(Arc::new(Self {
            device: device.clone(),
            markers,
            before,
            after,
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            releases,
        })))
    }
    pub fn cuts(&self) -> impl Iterator<Item = usize> + '_ {
        self.before
            .iter()
            .copied()
            .chain(self.after.iter().map(|&i| i + 1))
    }
}

pub(in crate::rdg) struct Commands {
    timeline: Option<Arc<Ownership>>,
    parts: Vec<(usize, wgpu::CommandBuffer)>,
}
impl Commands {
    pub fn submit(self, q: &wgpu::Queue) -> Result<wgpu::SubmissionIndex, String> {
        let Some(owner) = self.timeline else {
            return Ok(q.submit(self.parts.into_iter().map(|(_, cmd)| cmd)));
        };
        let result = match &owner.markers {
            Markers::Plain => Ok(q.submit(self.parts.into_iter().map(|(_, cmd)| cmd))),
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            Markers::Vulkan(v) => v.submit(&owner.device, q, self.parts),
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            Markers::Dx12(v) => v.submit(q, self.parts),
        };
        // Queue callbacks also cover the case where a later interval
        // fails after this one has been issued.
        // Only native alias markers need the device retained. WebGPU
        // owns the submitted buffers and its Device is thread-local.
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        q.on_submitted_work_done(move || drop(owner));
        result
    }
    pub fn submit_many(
        q: &wgpu::Queue,
        items: impl IntoIterator<Item = Self>,
    ) -> Result<wgpu::SubmissionIndex, String> {
        let mut it = items.into_iter();
        let mut joined = it.next().ok_or("empty graph submission")?;
        for mut item in it {
            match (&joined.timeline, &item.timeline) {
                (None, None) => {}
                (Some(a), Some(b)) if Arc::ptr_eq(a, b) => {}
                _ => return Err("unrelated command streams".into()),
            }
            joined.parts.append(&mut item.parts);
        }
        joined.submit(q)
    }
}

pub(in crate::rdg) struct Encoder<'a> {
    device: &'a wgpu::Device,
    commands: Commands,
    current: wgpu::CommandEncoder,
    start: usize,
}
impl std::ops::Deref for Encoder<'_> {
    type Target = wgpu::CommandEncoder;
    fn deref(&self) -> &Self::Target {
        &self.current
    }
}
impl std::ops::DerefMut for Encoder<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.current
    }
}
impl<'a> Encoder<'a> {
    pub fn new(device: &'a wgpu::Device, timeline: Option<&Arc<Ownership>>) -> Self {
        Self {
            device,
            commands: Commands {
                timeline: timeline.cloned(),
                parts: Vec::new(),
            },
            current: device.create_command_encoder(&Default::default()),
            start: 0,
        }
    }
    fn cut(&mut self, pos: usize) {
        let next = self.device.create_command_encoder(&Default::default());
        let old = std::mem::replace(&mut self.current, next);
        self.commands.parts.push((self.start, old.finish()));
        self.start = pos;
    }
    /// Insert independently recorded ranges between the surrounding
    /// timestamp markers. Each range retains its own native alias cuts.
    #[cfg(not(target_family = "wasm"))]
    pub fn append(&mut self, chunks: Vec<Commands>) -> Result<(), String> {
        self.cut(0);
        for mut chunk in chunks {
            match (&self.commands.timeline, &chunk.timeline) {
                (Some(a), Some(b)) if Arc::ptr_eq(a, b) => {}
                (None, None) => {}
                _ => return Err("incompatible command range owner".into()),
            }
            self.commands.parts.append(&mut chunk.parts);
        }
        Ok(())
    }
    pub fn before(&mut self, pos: usize) {
        if self
            .commands
            .timeline
            .as_ref()
            .is_some_and(|t| t.before.contains(&pos))
        {
            self.cut(pos);
        }
    }
    pub fn after(&mut self, _arena: &Arena, pos: usize) -> Result<(), String> {
        let Some(t) = &self.commands.timeline else {
            return Ok(());
        };
        if t.after.contains(&pos) {
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            if let Some(ids) = t.releases.get(&pos) {
                for &id in ids {
                    let texture = _arena.texture(id)?;
                    let state = if texture.format().is_depth_stencil_format() {
                        wgpu::TextureUses::DEPTH_STENCIL_WRITE
                    } else {
                        wgpu::TextureUses::COLOR_TARGET
                    };
                    self.current.transition_resources(
                        std::iter::empty(),
                        std::iter::once(wgpu::TextureTransition {
                            texture,
                            selector: None,
                            state,
                        }),
                    );
                }
            }
            // If two different edges meet at a cut, execute their common
            // marker once in the consumer's stream, after any queue wait.
            if !t.before.contains(&(pos + 1)) {
                self.cut(pos + 1);
            }
        }
        Ok(())
    }
    pub fn record(
        &mut self,
        arena: &Arena,
        range: Range<usize>,
        mut record: impl FnMut(
            &Scheduled,
            Bindings<'_>,
            &mut wgpu::CommandEncoder,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        let passes = &arena.plan().passes;
        if self.commands.timeline.is_none() {
            return arena.record(&passes[range], &mut self.current, record);
        }
        for pos in range {
            self.before(pos);
            arena.record(&passes[pos..=pos], &mut self.current, &mut record)?;
            self.after(arena, pos)?;
        }
        Ok(())
    }
    pub fn finish(mut self) -> Commands {
        self.commands
            .parts
            .push((self.start, self.current.finish()));
        self.commands
    }
}
