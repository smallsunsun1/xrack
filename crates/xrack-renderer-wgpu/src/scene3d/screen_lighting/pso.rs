//! Compile alternatives on the existing device-owned XRS worker. A cold
//! visible pass can build synchronously without blocking on another slot.
use super::*;
use crate::rdg::PipelineCoverage;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Id {
    entry: &'static str,
    format: wgpu::TextureFormat,
    samples: SampleCount,
    mode: usize,
    clip: bool,
}

#[derive(Default)]
pub(super) struct Pipelines {
    ready: HashMap<Id, PassPipeline>,
    #[cfg(all(xrg_experiment, not(target_arch = "wasm32")))]
    pending: HashMap<Id, crate::scene3d::xrs_compile::Slot<PassPipeline>>,
}

impl ScreenProgram {
    #[cfg(all(xrg_experiment, not(target_arch = "wasm32")))]
    pub(super) fn warm(
        &mut self,
        d: &wgpu::Device,
        projection: screen_depth::Mode,
        clip: bool,
        shared: bool,
        totals: &mut PipelineCoverage,
    ) {
        let entries: &[&'static str] = if shared {
            &["trace", "trace_indirect"]
        } else {
            &["trace_shared"]
        };
        for &entry in entries {
            let clip = entry != "trace_indirect" && clip;
            let id = Id {
                entry,
                format: HDR_FORMAT,
                samples: SampleCount::Single,
                mode: projection as usize,
                clip,
            };
            if self.pipelines.ready.contains_key(&id) || self.pipelines.pending.contains_key(&id) {
                continue;
            }
            let Ok(signature) = self.reflected.entry(entry) else {
                continue;
            };
            let count = signature.colors;
            let slot = self.pipelines.pending.entry(id).or_default();
            totals.requested += 1;
            slot.request(true, || {
                let d = d.clone();
                let shader = self.shader.clone();
                move || {
                    Ok(PassPipeline::new(
                        &d,
                        &shader,
                        entry,
                        HDR_FORMAT,
                        SampleCount::Single,
                        (projection, clip),
                        count,
                    ))
                }
            });
        }
    }
    pub(super) fn pipeline(
        &mut self,
        d: &wgpu::Device,
        entry: &'static str,
        key: frame::Key,
        projection: screen_depth::Mode,
        clip: bool,
        stats: &mut PipelineCoverage,
    ) -> Result<&PassPipeline, String> {
        let clip = clip && matches!(entry, "trace" | "trace_shared");
        let projection = if entry == "denoise_indirect" {
            screen_depth::Mode::Flat
        } else {
            projection
        };
        let (format, samples) = if entry == key.composite {
            (key.format, key.samples)
        } else {
            (HDR_FORMAT, SampleCount::Single)
        };
        let id = Id {
            entry,
            format,
            samples,
            mode: projection as usize,
            clip,
        };
        stats.draws += 1;
        Ok(match self.pipelines.ready.entry(id) {
            std::collections::hash_map::Entry::Occupied(v) => {
                stats.cached += 1;
                v.into_mut()
            }
            std::collections::hash_map::Entry::Vacant(v) => {
                #[cfg(all(xrg_experiment, not(target_arch = "wasm32")))]
                if let Some(slot) = self.pipelines.pending.remove(&id) {
                    if let Some(Some(value)) = slot.get() {
                        stats.prewarmed += 1;
                        return Ok(v.insert(value.clone()));
                    }
                    stats.late += 1;
                }
                stats.cold += 1;
                let targets = self.reflected.entry(entry)?.colors;
                v.insert(PassPipeline::new(
                    d,
                    &self.shader,
                    entry,
                    format,
                    samples,
                    (projection, clip),
                    targets,
                ))
            }
        })
    }
}
impl crate::Renderer {
    /// Cumulative first uses and warm-up coverage for screen lighting PSOs.
    pub fn screen_pipeline_coverage(&self) -> PipelineCoverage {
        self.scene3d.screen_lighting.coverage
    }
}
