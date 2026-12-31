//! Preserve the history boundary between frames, but coalesce evaluation
//! and softening when both maps are dirty in this view.
use super::*;
use crate::rdg::{
    Argument::{Buffer, Sample},
    ComputeChain, Kernel, Launch,
};

static FILTER: ComputeChain<4, 2> = ComputeChain::new(
    "ambient occlusion",
    occlusion_source,
    ["AO depth", "AO parameters", "evaluated AO", "filtered AO"],
    [
        Kernel {
            label: "XRack screen-space ambient occlusion",
            entry: "compute",
            bindings: &[(0, 0), (1, 1), (2, 2)],
        },
        Kernel {
            label: "XRack ambient occlusion softening",
            entry: "soften",
            bindings: &[(1, 1), (2, 3), (3, 2)],
        },
    ],
);

impl Evaluator {
    pub(super) fn launch(&self, size: [u32; 2]) -> Launch<'_> {
        Launch {
            pipeline: &self.pipeline,
            layout: &self.layout,
            grid: [
                size[0].div_ceil(self.group[0]),
                size[1].div_ceil(self.group[1]),
                1,
            ],
        }
    }
}

impl AmbientOcclusion {
    pub(super) fn record_pair(
        &mut self,
        d: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        f: &OcclusionFrame,
        camera: SceneCamera,
        settings: OcclusionSettings,
        uniform: &wgpu::Buffer,
    ) -> bool {
        #[cfg(test)]
        let fixed = TEST_BATCH.get();
        #[cfg(not(test))]
        let fixed: Option<bool> = None;
        if !crate::rdg::adaptive()
            || fixed == Some(false)
            || f.map == f.raw
            || f.map.size() != f.raw.size()
            || f.area != [0, 0, f.size[0], f.size[1]]
        {
            return false;
        }
        let pair = match FILTER.prepare([
            Sample(&f.depth),
            Buffer(uniform),
            Buffer(&f.raw),
            Buffer(&f.map),
        ]) {
            Ok(p) => p,
            Err(error) => {
                tracing::warn!(%error,"unable to prepare AO dispatches");
                return false;
            }
        };
        let mode = screen_depth::mode(camera);
        let evaluator = self.evaluators[mode as usize]
            .get_or_insert_with(|| Evaluator::new(d, mode, "compute"));
        // A specialized softener measures this exact one-pass interval.
        // Include the evaluation mode in its key so standalone and combined
        // observations cannot invalidate one another.
        #[cfg(xrg_live)]
        let has_windows = self.windows.is_some();
        #[cfg(not(xrg_live))]
        let has_windows = false;
        #[cfg(xrg_live)]
        let (specialized, window_probe) = self
            .windows
            .as_mut()
            .and_then(|w| {
                w.get(
                    d,
                    f.size,
                    settings.softness,
                    Some((mode as usize, settings.samples)),
                )
            })
            .map_or((None, None), |(p, q)| (Some(p), q));
        #[cfg(not(xrg_live))]
        let (specialized, window_probe): (
            Option<&Evaluator>,
            Option<crate::viewport_gpu_timing::profile::Probe>,
        ) = (None, None);
        let softener = specialized.unwrap_or_else(|| {
            self.softener
                .get_or_insert_with(|| Evaluator::new(d, screen_depth::Mode::Flat, "soften"))
        });
        let choice = if !has_windows && fixed.is_none() {
            crate::specialization::Family::new(
                "AO pass recording",
                1,
                ("combined", true),
                ("split", false),
            )
            .measure(f.size, (mode as usize, settings.samples), [1, 2, 0])
        } else {
            None
        };
        let merge = choice.as_ref().is_none_or(|s| s.value);
        let _stage = crate::viewport_gpu_timing::deferred::group("Evaluate", &["Soften"]);
        pair.record(
            d,
            enc,
            "XRack ambient occlusion and softening",
            merge,
            [evaluator.launch(f.size), softener.launch(f.size)],
        );
        if let Some(probe) = window_probe.or_else(|| choice.and_then(|s| s.probe)) {
            probe.finish(enc);
        }
        true
    }
}
