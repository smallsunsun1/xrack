//! Prepare generic shadow receiver pipelines before timing a graph that
//! changes material shaders. Only the main renderer records demand. Worker
//! pipelines stay inactive and use the normal device-local program cache.
use super::{ColorOutput, Deformation, MaterialProgram, Pipelines, Surface, owned::OwnedProgram};
use crate::scene3d::xrs_compile::{self, Slot};

// A bound on speculative recipes per device. Eviction never invalidates a
// pipeline already retained by a command buffer or a render bundle.
const LIMIT: usize = 128;

#[derive(Clone, PartialEq)]
struct Recipe {
    surface: Surface,
    output: ColorOutput<'static>,
    deformation: Deformation,
    material: Option<OwnedProgram>,
}

#[derive(Clone)]
struct Prepared {
    pipeline: wgpu::RenderPipeline,
    compact: bool,
    packed: bool,
}

struct Entry {
    key: Recipe,
    last: u64,
    result: Option<Prepared>,
}

type Batch = Vec<(Recipe, Prepared)>;

#[derive(Default)]
pub(super) struct Trials {
    enabled: Option<bool>,
    active: bool,
    generation: u64,
    entries: Vec<Entry>,
    pending: Option<Slot<Batch>>,
    trace: bool,
    #[cfg(test)]
    served: usize,
}

impl Trials {
    pub(super) fn active(&self) -> bool {
        self.active
    }

    pub(super) fn visit(
        &mut self,
        surface: Surface,
        output: ColorOutput<'_>,
        deformation: Deformation,
        material: Option<MaterialProgram<'_>>,
    ) -> Option<usize> {
        // GeometryOutput only describes the target formats. The job retains
        // that exact value, including the material data and MRT masks. The
        // pass attachments themselves stay on the recording thread.
        if output.attachment_blends.is_some() || output.linked_transparency {
            return None;
        }
        let specialized = output.receiver.taps != 0;
        let key = Recipe {
            surface,
            output: ColorOutput {
                receiver: Default::default(),
                attachment_blends: None,
                ..output
            },
            deformation,
            material: material.map(OwnedProgram::new),
        };
        if let Some(index) = self.entries.iter().position(|e| e.key == key) {
            let entry = &mut self.entries[index];
            entry.last = self.generation;
            if !specialized && entry.result.is_some() {
                #[cfg(test)]
                {
                    self.served += 1;
                }
                return Some(index);
            }
            return None;
        }
        if specialized {
            if self.entries.len() == LIMIT {
                let (oldest, entry) = self
                    .entries
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, e)| e.last)?;
                if entry.last == self.generation {
                    return None;
                }
                self.entries.swap_remove(oldest);
            }
            self.entries.push(Entry {
                key,
                last: self.generation,
                result: None,
            });
        }
        None
    }

    // The index comes from visit on this draw. Publication and eviction
    // never occur between the lookup and the returned borrow.
    pub(super) fn ready(&self, index: usize) -> (&wgpu::RenderPipeline, bool, bool) {
        let Some(p) = &self.entries[index].result else {
            unreachable!("an unprepared receiver cannot be selected")
        };
        (&p.pipeline, p.compact, p.packed)
    }

    pub(super) fn pipelines(&self) -> impl Iterator<Item = &wgpu::RenderPipeline> {
        self.entries
            .iter()
            .filter_map(|e| e.result.as_ref().map(|p| &p.pipeline))
    }

    fn publish(&mut self) -> Result<bool, String> {
        let Some(batch) = &self.pending else {
            return Ok(true);
        };
        let Some(result) = batch.get() else {
            return Ok(false);
        };
        let Some(results) = result else {
            self.pending = None;
            return Err("receiver batch failed validation".into());
        };
        if self.trace {
            eprintln!("xrg-receiver-published,{}", results.len());
        }
        for (key, program) in results {
            if let Some(entry) = self.entries.iter_mut().find(|e| e.key == *key) {
                entry.result = Some(program.clone());
            }
        }
        self.pending = None;
        Ok(true)
    }

    fn prepare(&mut self, device: &wgpu::Device) -> Result<bool, String> {
        if self.enabled != Some(true) {
            return Ok(true);
        }
        if !self.publish()? {
            return Ok(false);
        }
        let jobs: Vec<_> = self
            .entries
            .iter()
            // A bundle hit can go many frames without looking up its pipeline.
            // Prepare every retained recipe before changing the material.
            .filter(|entry| entry.result.is_none())
            .map(|entry| entry.key.clone())
            .collect();
        if jobs.is_empty() {
            return Ok(true);
        }
        if self.trace {
            eprintln!("xrg-receiver-preparing,{}", jobs.len());
        }
        let slot = Slot::default();
        let device = device.clone();
        let _ = slot.material(|| {
            move || {
                let mut worker = Pipelines::new(&device);
                let mut result = Vec::with_capacity(jobs.len());
                for job in jobs {
                    let output = super::checked_material_gpu(&device, || {
                        let (pipeline, compact, packed) = worker.get(
                            &device,
                            job.surface,
                            job.output,
                            job.deformation,
                            job.material.as_ref().map(OwnedProgram::program),
                        );
                        Prepared {
                            pipeline: pipeline.clone(),
                            compact,
                            packed,
                        }
                    })
                    .ok_or("invalid generic receiver pipeline")?;
                    result.push((job, output));
                }
                Ok(result)
            }
        });
        self.pending = Some(slot);
        Ok(false)
    }
}

impl Pipelines {
    #[cfg(test)]
    pub(in crate::scene3d) fn receiver_trial_usage(&self) -> Option<(usize, usize)> {
        let trials = &self.receiver_trials;
        (trials.enabled == Some(true)).then(|| (trials.pipelines().count(), trials.served))
    }

    pub(in crate::scene3d) fn begin_receiver_trials(
        &mut self,
        device: &wgpu::Device,
        frame: u64,
        requested: bool,
    ) {
        let trials = &mut self.receiver_trials;
        trials.generation = frame;
        trials.active = requested
            && *trials.enabled.get_or_insert_with(|| {
                trials.trace = std::env::var_os("XRACK_XRG_TRACE").is_some();
                xrs_compile::prewarm() && crate::compilation::cache(device).active()
            });
    }

    pub(in crate::scene3d) fn receiver_pending(&self) -> bool {
        self.receiver_trials
            .pending
            .as_ref()
            .is_some_and(Slot::pending)
    }

    pub(in crate::scene3d) fn prepare_receiver_trials(
        &mut self,
        device: &wgpu::Device,
    ) -> Result<bool, String> {
        self.receiver_trials.prepare(device)
    }
}
