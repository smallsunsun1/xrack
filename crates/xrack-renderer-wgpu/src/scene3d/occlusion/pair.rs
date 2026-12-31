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
        uniform: &crate::rdg::Parameters,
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
            crate::rdg::Argument::Parameters(uniform),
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
        #[cfg(not(target_family = "wasm"))]
        let queue_pair = f.depth_dirty && crate::viewport_gpu_timing::deferred::pending_shadow(enc);
        #[cfg(target_family = "wasm")]
        let queue_pair = false;
        let choice = if !has_windows && fixed.is_none() && !queue_pair {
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
        let _stage = crate::viewport_gpu_timing::deferred::Producer::Filter.enter();
        let eval = evaluator.launch(f.size);
        #[cfg(not(target_family = "wasm"))]
        let grid = eval.grid;
        pair.record_cached(
            d,
            enc,
            "XRack ambient occlusion and softening",
            merge,
            [eval, softener.launch(f.size)],
            self.entries
                .iter_mut()
                .find(|entry| entry.map == f.raw)
                .map(|e| &mut e.filter.bindings),
        );
        let probe = window_probe.or_else(|| choice.and_then(|s| s.probe));
        #[cfg(not(target_family = "wasm"))]
        if merge && probe.is_none() && f.depth_dirty {
            use crate::rdg::scene_queue::{Call, Input, Purpose, Request};
            use crate::viewport_gpu_timing::deferred::{Producer, offer};
            offer(enc, Producer::Filter, || Request {
                purpose: Purpose::Occlusion,
                inputs: vec![
                    Input::Texture(f.depth.texture().clone()),
                    Input::Parameters(uniform.clone()),
                    Input::Buffer(f.raw.clone()),
                    Input::Buffer(f.map.clone()),
                ],
                calls: vec![Call {
                    source: fixed_evaluation(mode),
                    entry: "compute",
                    bindings: vec![(0, 0), (1, 1), (2, 2)],
                    groups: grid,
                }],
            });
        }
        if let Some(probe) = probe {
            probe.finish(enc);
        }
        true
    }
}

/// Produce a concrete WGSL entry from the same boolean depth options
/// used by the primary pipeline. An unrecognized override stays in the
/// module and fails the independent compiler's concrete-entry check.
#[cfg(not(target_family = "wasm"))]
fn fixed_evaluation(mode: screen_depth::Mode) -> &'static str {
    use std::fmt::Write;
    use std::sync::OnceLock;
    static CODE: [OnceLock<String>; screen_depth::MODES] =
        [const { OnceLock::new() }; screen_depth::MODES];
    CODE[mode as usize].get_or_init(|| {
        let constants = screen_depth::compilation(mode).constants;
        let mut source = String::new();
        for line in screen_depth::SHADER.lines() {
            if let Some(name) = line
                .strip_prefix("override ")
                .and_then(|s| s.strip_suffix(": bool = false;"))
            {
                let enabled = constants
                    .iter()
                    .any(|&(key, value)| key == name && value != 0.0);
                let _ = writeln!(source, "const {name}: bool = {enabled};");
            } else {
                source.push_str(line);
                source.push('\n');
            }
        }
        source.push_str(include_str!("../occlusion.wgsl"));
        source
    })
}
