//! Eligibility and program identity for offline image specializations.
//! GPU feedback, caching and scheduling are shared with other render domains.
use super::*;
#[cfg(test)]
use crate::scene3d::xrs_profile::Cache;
use crate::specialization::{Decision, OFFLINE, Request, Service};
use crate::viewport_gpu_timing::profile::Probe;
use std::hash::{DefaultHasher, Hash, Hasher};
fn signature(input: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    input.hash(&mut h);
    h.finish()
}

pub(super) struct Trials {
    #[cfg(test)]
    pub(super) reference: Option<([u32; 2], crate::viewport_gpu_timing::profile::Pair)>,
    service: Service,
    pub(super) enabled: bool,
}
impl Default for Trials {
    fn default() -> Self {
        Self {
            service: Service::default(),
            enabled: crate::rdg::adaptive(),
            #[cfg(test)]
            reference: None,
        }
    }
}
fn usable(device: &wgpu::Device, size: [u32; 2], program: &CompiledRun) -> bool {
    let Some([x, y]) = program.group else {
        return true;
    };
    let l = device.limits();
    x <= l.max_compute_workgroup_size_x
        && y <= l.max_compute_workgroup_size_y
        && x.checked_mul(y)
            .is_some_and(|n| n <= l.max_compute_invocations_per_workgroup)
        && program.shared <= l.max_compute_workgroup_storage_size
        && size[0].div_ceil(x) <= l.max_compute_workgroups_per_dimension
        && size[1].div_ceil(y) <= l.max_compute_workgroups_per_dimension
        && HDR_FORMAT
            .guaranteed_format_features(device.features())
            .allowed_usages
            .contains(wgpu::TextureUsages::STORAGE_BINDING)
}

impl Trials {
    // Reproduce the previous two-way policy in paired benchmark runs only.
    #[cfg(test)]
    pub(super) fn original(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        size: [u32; 2],
        run: &CompiledRun,
    ) -> (Decision, Option<Probe>) {
        let Some(tile) = run.alternate.as_deref() else {
            return (Decision::new(None, 0, None), None);
        };
        let initial = prefer_compute(d, size, tile);
        let fixed = Decision::new(None, usize::from(initial), None);
        if !self.enabled
            || !d.features().contains(wgpu::Features::TIMESTAMP_QUERY)
            || tile.shared > d.limits().max_compute_workgroup_storage_size
            || (initial
                && tile.replay >= 16
                && crate::RenderOptimizer::configured() != crate::RenderOptimizer::Profile)
        {
            return (fixed, None);
        }
        let Some((old, pair)) = &mut self.reference else {
            return (fixed, None);
        };
        if *old != size {
            *old = size;
            *pair = Default::default();
        }
        let (idx, probe, _) = pair.choose(d, q.get_timestamp_period(), [1, 1]);
        (Decision::new(None, usize::from(initial) ^ idx, None), probe)
    }

    pub(super) fn open(&self, d: &wgpu::Device) {
        if self.enabled {
            self.service.open(d)
        }
    }
    pub(super) fn choose(
        &mut self,
        d: &wgpu::Device,
        size: [u32; 2],
        run: &CompiledRun,
        owner: Option<Owner<'_>>,
        input: wgpu::TextureFormat,
        warming: [bool; 3],
    ) -> Decision {
        let variants = run.variants();
        let mut eligible = 0u8;
        for (i, program) in variants.iter().enumerate() {
            if program.is_some_and(|v| usable(d, size, v)) {
                eligible |= 1 << i;
            }
        }
        let tile = run.alternate.as_deref();
        let preferred = if eligible & 2 != 0 && tile.is_some_and(|v| prefer_compute(d, size, v)) {
            1
        } else if eligible & 1 != 0 {
            0
        } else if eligible & 4 != 0 {
            2
        } else {
            0
        };
        let fixed = Decision::new(None, preferred, None);
        if !self.enabled
            || eligible.count_ones() < 2
            || !d.features().contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return fixed;
        }
        if preferred == 1
            && tile.is_some_and(|v| v.replay >= 16)
            && crate::RenderOptimizer::configured() != crate::RenderOptimizer::Profile
        {
            eligible &= !1;
        }
        if eligible.count_ones() < 2 {
            return fixed;
        }

        let key = signature((
            variants.map(|v| v.map(|p| (p.fingerprint, p.group, p.shared))),
            eligible,
            size,
            input,
            run.first,
            run.count,
            owner.map(|v| (v.path, v.id, v.capture)),
        ));

        // Preserve the existing offline cache key, including sampling guards.
        self.service.select(
            d,
            Request {
                key,
                size,
                eligible,
                preferred,
                whole: false,
                warming,
                family: OFFLINE,
                labels: [
                    if run.group.is_some() {
                        "compute"
                    } else {
                        "raster"
                    },
                    "compute",
                    "compact",
                ],
            },
        )
    }
    pub(super) fn begin(
        &self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        choice: Decision,
    ) -> Option<Probe> {
        self.service.begin(d, q, choice)
    }
    pub(super) fn reject(&self, decision: Decision, index: usize) {
        self.service.reject(decision, index)
    }
    pub(super) fn defer(&self, decision: Decision) {
        self.service.defer(decision)
    }
}
impl crate::scene3d::SceneRenderer {
    pub(crate) fn connect_specializations(&mut self, device: &wgpu::Device, service: &Service) {
        self.postprocess.effects.trials.service = service.clone();
        if std::env::var_os("XRACK_XRG_PROFILE_CACHE").is_some()
            && device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            self.postprocess.effects.trials.open(device);
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires a timestamp-capable GPU and XRACK_TEST_FEEDBACK_PACKAGE"]
fn render_feature_feedback_without_inspector_and_reopen() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_runtime::{Color, Length, Node, Value};
    let Some(file) = std::env::var_os("XRACK_TEST_FEEDBACK_PACKAGE") else {
        return Ok(());
    };
    if !crate::rdg::adaptive() {
        return Ok(());
    }
    let package = std::fs::read_to_string(file)?;
    let feature = crate::RenderFeature::from_compiled_effects(
        &package,
        &[[1.13, 0., 0.], [1., 0., 0.], [0., 1., 0.], [0.9, 1.1, 0.7]],
    )?;
    let _reg = crate::register_render_feature("test/feedback", feature.clone())?;
    let dir = tempfile::tempdir()?;
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut window = Node::new("Window", None);
    let mut view = Node::new("SceneView3D", Some("feedback"));
    view.set_property("width", Length(320.).into());
    view.set_property("height", Length(192.).into());
    view.set_property("scene-background", Value::Color(Color(0xe08040ff)));
    view.set_property("cache-rendering", Value::Bool(false));
    view.set_property(
        "render-extensions",
        Value::StringList(vec!["test/feedback".into()]),
    );
    window.children.push(view);
    let mut chosen = None;
    for restored in [false, true] {
        let mut renderer = crate::Renderer::with_device(gpu.clone())?;
        if !restored {
            let mut first = Cache::session(&renderer.device, ("session-test", 23));
            first.store(12u32, [1, 500, 22, 600]);
            let second = Cache::session(&renderer.device, ("session-test", 23));
            assert_eq!(second.lookup(12u32), Some([1, 500, 22, 600]));
            assert_eq!(
                Cache::session(&renderer.device, ("session-test", 24)).lookup(12u32),
                None
            );
        }
        if !renderer
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return Ok(());
        }
        let state = &mut renderer.scene3d.postprocess.effects.trials;
        state.service.test_cache(Cache::open(
            dir.path().into(),
            &renderer.device,
            "feedback-test",
            true,
            "v1",
        ));
        crate::scene3d::xrs_profile::drain();
        renderer.prewarm_render_feature(&feature)?;
        let start = std::time::Instant::now();
        while renderer.poll_render_features() > 0 {
            assert!(start.elapsed().as_secs() < 45);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let mut ready = false;
        for _ in 0..120 {
            renderer.snapshot(&window, 320, 192, 1., &Default::default())?;
            let state = renderer.specialization_feedback();
            if let Some(e) = state
                .iter()
                .find(|e| e.family == crate::specialization::OFFLINE)
                && e.settled
                && e.frame_ns.is_some()
            {
                println!("GPU feedback {e:?}");
                assert_eq!(e.restored, restored);
                assert!(e.kernel_ns.is_some_and(|k| k > 0));
                if restored {
                    assert_eq!(chosen, Some(e.program));
                } else {
                    assert!(e.accepted >= 14);
                    chosen = Some(e.program);
                }
                ready = true;
                break;
            }
        }
        assert!(
            ready,
            "feedback stalled: {:?}",
            renderer.specialization_feedback()
        );
        crate::scene3d::xrs_profile::drain();
        if restored {
            window.children[0].set_property("width", Length(312.).into());
            renderer.snapshot(&window, 320, 192, 1., &Default::default())?;
            let observations = renderer.specialization_feedback();
            assert!(
                observations
                    .iter()
                    .any(|e| e.family == crate::specialization::OFFLINE
                        && e.size[0] == 312
                        && !e.restored)
            );
            let (_, mut report) = crate::rdg::capture(|| ());
            report.attach_feedback(&renderer);
            assert!(report.html().contains("GPU specialization"));
            assert!(
                report.json()["feedback"]
                    .as_array()
                    .is_some_and(|a| a.len() >= 2)
            );
        }
    }
    Ok(())
}
