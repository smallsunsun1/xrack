//! Ray programs are shared by a renderer. Motion, acceleration structures
//! and temporal signals belong to the view which recorded them.
use super::{GuideOutput, Inputs, ProgramCache, SceneDrawStats, Trace, w};
use crate::scene3d::effect_history::{Owner, ViewKey};

use crate::scene3d::{
    color_capture::CaptureViews,
    extensions::{ExtensionVersions, ViewExtensions},
    item_textures::ItemTextureVersions,
};

/// Data outside the ray scene's own geometry and lighting records. A
/// producer can replace coverage or shading without changing either one.
#[derive(Default, PartialEq)]
pub(in crate::scene3d) struct MaterialInputs {
    pub(super) world: bool,
    items: ItemTextureVersions,
    extensions: ExtensionVersions,
    revision: i64,
    reads: Vec<Option<(u64, u64)>>,
}

impl MaterialInputs {
    pub(in crate::scene3d) fn new(
        items: ItemTextureVersions,
        extensions: &ViewExtensions,
        revision: i64,
        captures: &CaptureViews,
    ) -> Self {
        if extensions.is_empty() {
            return Self {
                items,
                ..Self::default()
            };
        }
        // The registration version fixes the binding order. Keep missing
        // captures distinct from an existing value in the same slot.
        let reads = extensions
            .capture_reads()
            .map(|key| captures.get(key).map(|v| (v.allocation, v.revision)))
            .collect();
        Self {
            items,
            extensions: extensions.versions(),
            world: extensions.has_world(),
            revision,
            reads,
        }
    }
}

const RETAINED_VIEWS: usize = 4;
const ADDITIONAL_BYTES: u64 = 256 * 1024 * 1024;

struct Slot {
    key: Option<ViewKey>,
    revision: i64,
    size: [f32; 2],
    trace: Box<Trace>,
}

impl Slot {
    fn new(owner: Option<Owner<'_>>) -> Self {
        Self {
            key: owner.map(ViewKey::new),
            revision: owner.map_or(0, |v| v.revision),
            size: owner.map_or([0.; 2], |v| v.logical_size),
            trace: Box::default(),
        }
    }

    fn matches(&self, owner: Option<Owner<'_>>) -> bool {
        match (&self.key, owner) {
            (Some(key), Some(v)) => {
                self.revision == v.revision && self.size == v.logical_size && key.matches(v)
            }
            (None, None) => true,
            _ => false,
        }
    }
}

#[derive(Default)]
struct Slots {
    views: Vec<Slot>,
    used: usize,
    spill: Option<Box<Trace>>,
}

impl Slots {
    fn select(&mut self, owner: Option<Owner<'_>>) -> &mut Trace {
        let found = self.views.iter().position(|v| v.matches(owner));
        if let Some(i) = found
            && i < self.used
        {
            return &mut self.views[i].trace;
        }
        if self.used == RETAINED_VIEWS {
            // A fifth view still draws. Repeated encodes reset their own
            // resources before use, and this scratch state is never published.
            return self.spill.get_or_insert_with(Box::default);
        }
        let i = found.unwrap_or_else(|| {
            self.views.push(Slot::new(owner));
            self.views.len() - 1
        });
        // Keep the prefix in the current frame's draw order. Previously
        // retained cameras may be visited in a different order after a cut.
        self.views.swap(self.used, i);
        self.used += 1;
        &mut self.views[self.used - 1].trace
    }

    /// A checkpoint seek can reproduce the same camera and pose as the
    /// previous draw. Invalidate the sampling sequence even in that case.
    /// Preserve submitted geometry, acceleration structures and programs.
    fn rewind(&mut self) {
        if self.used != 0 {
            // Unsubmitted encodes may also have touched the geometry.
            self.finish(false);
            return;
        }
        for slot in &mut self.views {
            let pass = &mut slot.trace;
            pass.recorded = false;
            pass.refining = false;
            pass.motion = None;
            pass.material_inputs = Default::default();
            pass.history = None;
        }
    }

    fn finish(&mut self, submitted: bool) {
        self.spill = None;
        self.views.truncate(if submitted { self.used } else { 0 });
        self.used = 0;
        let mut remaining = None;
        self.views.retain(|view| {
            let pass = &view.trace;
            if !pass.recorded || pass.history.is_none() {
                return false;
            }
            // The primary view has the same budget as before. Bound the
            // additional histories, map buffers and continuation queues.
            let Some(bytes) = remaining.as_mut() else {
                remaining = Some(ADDITIONAL_BYTES);
                return true;
            };
            let (queue, history) = pass.working_bytes();
            reserve(bytes, queue, history)
        });
    }
}

fn reserve(remaining: &mut u64, queue: u64, history: u64) -> bool {
    let Some(left) = remaining
        .checked_sub(queue)
        .and_then(|n| n.checked_sub(history))
    else {
        return false;
    };
    *remaining = left;
    true
}

#[derive(Default)]
pub(in crate::scene3d) struct View {
    slots: Slots,
    cache: ProgramCache,
}

impl crate::scene3d::SceneRenderer {
    pub(crate) fn reset_ray_history(&mut self) {
        if let Some(ray) = &mut self.ray {
            ray.slots.rewind();
        }
    }

    /// A full cache trim invalidates view-owned acceleration structures,
    /// queues, motion and sampling sequence. Keep compiled ray programs.
    pub(crate) fn trim_ray_views(&mut self) {
        if let Some(view) = self.ray.as_mut() {
            view.slots = Slots::default();
        }
    }
}

impl View {
    #[cfg(not(target_arch = "wasm32"))]
    pub(in crate::scene3d) fn working_bytes(&self) -> (u64, u64) {
        self.slots
            .views
            .iter()
            .map(|v| v.trace.working_bytes())
            .fold((0u64, 0u64), |(q, h), (a, b)| {
                (q.saturating_add(a), h.saturating_add(b))
            })
    }

    pub(in crate::scene3d) fn motion(
        &mut self,
        path: &[usize],
        owner: Option<Owner<'_>>,
    ) -> std::rc::Rc<std::cell::RefCell<crate::scene3d::motion::MotionHistory>> {
        self.slots.select(owner).motion(path)
    }

    pub(in crate::scene3d) fn refining(&self) -> bool {
        self.slots
            .views
            .iter()
            .any(|v| v.trace.recorded && v.trace.refining)
    }

    pub(in crate::scene3d) fn requests_sample(&self, owner: Owner<'_>) -> bool {
        self.slots
            .views
            .iter()
            .any(|v| v.matches(Some(owner)) && v.trace.requests_sample(owner.path))
    }

    pub(in crate::scene3d) fn begin_frame(&mut self) {
        if self.slots.used != 0 {
            // An abandoned encoder may already have changed motion or BLAS data.
            self.slots.finish(false);
        }
        for slot in &mut self.slots.views {
            slot.trace.recorded = false;
        }
    }

    pub(in crate::scene3d) fn finish_frame(&mut self, submitted: bool) {
        self.slots.finish(submitted);
    }

    pub(in crate::scene3d) fn record(
        &mut self,
        d: &w::Device,
        e: &mut w::CommandEncoder,
        input: Inputs<'_>,
        stats: &mut SceneDrawStats,
    ) -> Option<GuideOutput> {
        self.slots
            .select(input.owner)
            .record(d, e, input, stats, &mut self.cache)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(id: &str) -> Owner<'_> {
        Owner {
            path: &[0, 1],
            id: Some(id),
            revision: 0,
            scope: [None; 2],
            generation: 8,
            capture: None,
            logical_size: [64., 32.],
        }
    }

    #[test]
    fn checkpoint_seek_resets_every_camera_and_preserves_submitted_geometry() {
        let mut slots = Slots::default();
        let mut motions = vec![];
        for (n, id) in ["world", "mirror"].into_iter().enumerate() {
            let trace = slots.select(Some(owner(id)));
            let motion = trace.motion(&[0, 1]);
            motions.push(motion);
            trace.recorded = true;
            trace.refining = true;
            trace.scene.triangles = n + 5;
        }
        slots.used = 0;
        slots.rewind();
        assert_eq!(slots.views.len(), 2);
        for (i, id) in ["world", "mirror"].into_iter().enumerate() {
            let trace = slots.select(Some(owner(id)));
            assert!(!trace.recorded && !trace.refining);
            assert_eq!(trace.scene.triangles, i + 5);
            assert!(!std::rc::Rc::ptr_eq(&motions[i], &trace.motion(&[0, 1])));
        }
        // A frame that was never submitted must not preserve its BLAS.
        slots.rewind();
        assert!(slots.views.is_empty() && slots.spill.is_none());
    }

    #[test]
    fn entry_identity_includes_the_view_generation_and_capture() {
        let mut slots = Slots::default();
        let a = owner("view");
        slots.select(Some(a)).refining = true;
        assert!(slots.select(Some(a)).refining);
        for other in [
            owner("second"),
            Owner { generation: 9, ..a },
            Owner {
                capture: Some("mirror"),
                ..a
            },
        ] {
            assert!(!slots.select(Some(other)).refining);
        }
        assert_eq!(slots.used, RETAINED_VIEWS);
        assert!(slots.spill.is_none());
        assert!(!slots.select(Some(Owner { revision: 1, ..a })).refining);
        assert!(slots.spill.is_some());
        assert!(slots.select(Some(a)).refining);
        slots.finish(false);
        assert!(slots.views.is_empty() && slots.spill.is_none());
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn abandoned_geometry_is_rebuilt_before_the_same_owner_traces_again()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::super::native;
        use xrack_runtime::scene3d::{SceneCamera, SceneObject};
        let instance =
            w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(crate::GpuSelection::from_env()?.select(&instance, None))?;
        let mut descriptor = w::DeviceDescriptor::default();
        let query = native::request(&mut descriptor, &adapter);
        descriptor.required_features |= crate::rdg::ComputeModule::features(&adapter);
        let (d, queue) = pollster::block_on(adapter.request_device(&descriptor))?;
        let camera = SceneCamera::new(0., 0., 6., [96., 96.]).ok_or("scene camera")?;
        let cube = |x| {
            SceneObject::cuboid(
                "inline",
                [x, 0., 3.],
                [1., 1., 1.],
                [0.; 3],
                xrack_runtime::Color(0xffffffff),
            )
            .unwrap()
        };
        let mut view = View::default();
        for (pass, x) in [3., 0., 3.].into_iter().enumerate() {
            // Omit finish_frame for the first pass, like an interrupted draw.
            if pass < 2 {
                view.begin_frame();
            }
            let mut enc = d.create_command_encoder(&Default::default());
            let trace = view.slots.select(Some(owner("tracked")));
            let old = trace.scene.gpu.is_some();
            assert_eq!(old, pass == 2);
            let objects = [cube(12.), cube(x)];
            assert!(
                trace
                    .scene
                    .sync(&d, &queue, &mut enc, &objects, camera, 100.)
            );
            assert_eq!(trace.scene.count(), 2);
            trace.recorded = true;
            if pass == 0 {
                drop(enc);
                continue;
            }
            queue.submit([enc.finish()]);
            let gpu = trace.scene.gpu.as_ref().ok_or("missing geometry")?;
            assert_eq!(gpu.top.is_some(), query);
            if let Some(top) = gpu.top.as_ref() {
                let hits = native::probe(&d, &queue, top)?;
                assert_eq!(hits, if pass == 1 { [1, 0] } else { [0, 1] });
            }
        }
        view.finish_frame(false);
        assert!(view.slots.views.is_empty());
        Ok(())
    }

    #[test]
    fn an_over_budget_camera_does_not_starve_a_later_small_view() {
        let mut remaining = 2048;
        assert!(!reserve(&mut remaining, 1024, 1025));
        assert!(!reserve(&mut remaining, u64::MAX, 1));
        assert_eq!(remaining, 2048);
        assert!(reserve(&mut remaining, 1536, 512));
        assert_eq!(remaining, 0);
    }
}
