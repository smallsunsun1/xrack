//! Scene cubemaps captured and prefiltered entirely on the renderer's GPU queue.
use std::{
    collections::VecDeque,
    ops::Range,
    sync::{Arc, OnceLock},
};
use xrack_painter::renderer::programs::DevicePrograms as _;

use xrack_runtime::{
    Node, RowKey,
    scene_effect::CaptureRead,
    scene3d::{
        ReflectionCapture, ReflectionProbe, ReflectionProbeId, ReflectionRefresh,
        ReflectionSlicing, SceneCamera, SceneLodFade, SceneSectionSnapshot,
    },
};

use super::{
    HDR_FORMAT, buffer,
    color_capture::{CaptureViews, FrozenCaptureViews},
    effect_history::Owner,
    environment::{EnvironmentInput, SKYBOX_PROPERTIES, SkyboxInput},
    item_textures::{FrozenItemTextures, ItemTextureVersions, ItemTextureViews},
    lighting::LightSet,
};

const MAX_PROBES: usize = 8;
pub(super) const FACES: u32 = 6;
const MIN_FACE_SIZE: u32 = 32;
// Two complete 2048 RGBA16F cubemaps fit, with space for other probes.
const MAX_CUBEMAP_BYTES: u64 = 576 * 1024 * 1024;
// Larger requests leave room for one published and one in-progress
// minimum-sized cubemap for every slot.
const MIN_SIZE_RESERVE: u64 = 2 * MAX_PROBES as u64 * cubemap_bytes(MIN_FACE_SIZE);

#[derive(Clone)]
pub(crate) struct CapturedCube {
    gpu: Arc<CubeImages>,
    pub view: wgpu::TextureView,
    pub last_mip: u32,
    pub revision: u64,
    pub position: [f32; 3],
}

pub(crate) type ProbeKey = (ReflectionProbeId, u64);

pub(crate) struct ProbeCube {
    pub key: ProbeKey,
    pub cube: CapturedCube,
}

pub(crate) fn cube_revisions(cubes: &[ProbeCube]) -> Vec<(ProbeKey, u64)> {
    cubes
        .iter()
        .map(|probe| (probe.key.clone(), probe.cube.revision))
        .collect()
}

struct CubeImages {
    texture: wgpu::Texture,
    base: wgpu::TextureView,
    faces: [wgpu::TextureView; FACES as usize],
    filtered: Box<[OnceLock<MipFace>]>,
    bytes: u64,
}

struct MipFace {
    target: wgpu::TextureView,
    input: wgpu::BindGroup,
}

impl CapturedCube {
    fn new(device: &wgpu::Device, size: u32) -> Self {
        let last_mip = size.ilog2();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack reflection capture cubemap"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: FACES,
            },
            mip_level_count: last_mip + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        let faces = std::array::from_fn(|face| face_view(&texture, face as u32, 0));
        let base = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            mip_level_count: Some(1),
            ..Default::default()
        });
        Self {
            gpu: Arc::new(CubeImages {
                texture,
                base,
                faces,
                filtered: std::iter::repeat_with(OnceLock::new)
                    .take((last_mip * FACES) as usize)
                    .collect(),
                bytes: cubemap_bytes(size),
            }),
            view,
            last_mip,
            revision: 0,
            position: [0.0; 3],
        }
    }

    pub fn size(&self) -> u32 {
        self.gpu.texture.width()
    }

    fn bytes(&self) -> u64 {
        self.gpu.bytes
    }

    pub fn face(&self, face: u32) -> &wgpu::TextureView {
        &self.gpu.faces[face as usize]
    }
}

struct FilterScratch {
    texture: wgpu::Texture,
    faces: [wgpu::TextureView; FACES as usize],
}

impl FilterScratch {
    fn new(device: &wgpu::Device, size: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack incomplete reflection mip"),
            size: mip_extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let faces = std::array::from_fn(|face| face_view(&texture, face as u32, 0));
        Self { texture, faces }
    }

    fn bytes(&self) -> u64 {
        mip_bytes(self.texture.width())
    }
}

fn mip_extent(size: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: size,
        height: size,
        depth_or_array_layers: FACES,
    }
}

const fn mip_bytes(side: u32) -> u64 {
    // RGBA16F stores eight bytes per texel.
    side as u64 * side as u64 * FACES as u64 * 8
}

fn copy_mip(
    encoder: &mut wgpu::CommandEncoder,
    source: &wgpu::Texture,
    source_mip: u32,
    target: &wgpu::Texture,
    target_mip: u32,
) {
    encoder.copy_texture_to_texture(
        wgpu::TexelCopyTextureInfo {
            texture: source,
            mip_level: source_mip,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyTextureInfo {
            texture: target,
            mip_level: target_mip,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        mip_extent((target.width() >> target_mip).max(1)),
    );
}

const fn cubemap_bytes(mut side: u32) -> u64 {
    let mut texels = 0;
    while side != 0 {
        texels += mip_bytes(side);
        side >>= 1;
    }
    texels
}

fn fit_face_size(mut requested: u32, occupied: u64, byte_limit: u64) -> Option<u32> {
    if requested == 0 {
        return None;
    }
    let floor = requested.min(MIN_FACE_SIZE);
    while requested > floor
        && cubemap_bytes(requested) > byte_limit.saturating_sub(MIN_SIZE_RESERVE + occupied)
    {
        requested = (requested / 2).max(floor);
    }
    (cubemap_bytes(requested) <= byte_limit.saturating_sub(occupied)).then_some(requested)
}

#[cfg(test)]
mod residency_tests {
    use super::*;

    #[test]
    fn two_large_versions_fit_and_other_probes_can_reduce_their_size() {
        let one_large = cubemap_bytes(2048);
        assert_eq!(one_large, 256 * 1024 * 1024 - 16);
        assert_eq!(cubemap_bytes(65), 268_320);
        assert_eq!(
            fit_face_size(2048, one_large, MAX_CUBEMAP_BYTES),
            Some(2048)
        );
        assert_eq!(
            fit_face_size(2048, 2 * one_large, MAX_CUBEMAP_BYTES),
            Some(512)
        );
        assert_eq!(
            fit_face_size(768, 2 * one_large, MAX_CUBEMAP_BYTES),
            Some(768)
        );
    }

    #[test]
    fn minimum_cubes_use_the_reserved_space() {
        let occupied = MAX_CUBEMAP_BYTES - cubemap_bytes(32);
        assert_eq!(fit_face_size(2048, occupied, MAX_CUBEMAP_BYTES), Some(32));
        assert_eq!(fit_face_size(1, occupied, MAX_CUBEMAP_BYTES), Some(1));
        assert_eq!(
            fit_face_size(32, MAX_CUBEMAP_BYTES, MAX_CUBEMAP_BYTES),
            None
        );
        assert_eq!(fit_face_size(0, 0, MAX_CUBEMAP_BYTES), None);
    }

    #[test]
    fn texture_pressure_reclaims_spares_and_reuses_reduced_cubes()
    -> Result<(), Box<dyn std::error::Error>> {
        let gpu = pollster::block_on(crate::RenderDevice::request(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        let device = &gpu.device;
        let make_entry = |slot, published: Option<CapturedCube>, spare| Entry {
            viewport: ViewportKey {
                path: Vec::new(),
                generation: 1,
                scope: [None; 2],
                id: None,
            },
            slot: ReflectionProbeId::record(slot),
            layers: 1,
            published: published.map(|cube| CaptureImage {
                capture: ReflectionCapture {
                    size: cube.size(),
                    refresh: ReflectionRefresh::OnChange,
                    revision: 0,
                    slicing: ReflectionSlicing::None,
                },
                scene: ProbeScene {
                    sections: SceneSectionSnapshot::default(),
                    node: Node::new("SceneView3D", None),
                    solid: false,
                },
                feeds: Vec::new(),
                panel_stamps: Vec::new(),
                items: ItemTextureVersions::default(),
                cube,
            }),
            pending: None,
            spare,
            frame: 1,
            last_work_frame: None,
        };
        let mut cache = Reflections::default();
        let published = CapturedCube::new(device, 128);
        let old_view = published.view.clone();
        let spare = CapturedCube::new(device, 128);
        let spare_view = spare.view.clone();
        cache
            .entries
            .push_back(make_entry(0, Some(published), Some(spare)));
        let mut discarded = Vec::new();
        let mut discard = |view: &wgpu::TextureView| discarded.push(view.clone());

        let mut entry = make_entry(1, None, None);
        let budget = 2 * cubemap_bytes(128) + MIN_SIZE_RESERVE;
        let second = cache
            .acquire_cube(device, &mut entry, (128, budget), &mut discard)
            .ok_or("missing replacement cube")?;
        assert_eq!(second.size(), 128);
        assert!(cache.contains_view(&old_view));
        assert!(!cache.contains_view(&spare_view));
        assert_eq!(
            cache.resident_bytes() + second.bytes(),
            2 * cubemap_bytes(128)
        );

        let second_view = second.view.clone();
        let mut entry = make_entry(1, Some(second), None);
        let constrained_budget = budget + cubemap_bytes(64);
        let reduced = cache
            .acquire_cube(device, &mut entry, (128, constrained_budget), &mut discard)
            .ok_or("missing reduced cube")?;
        assert_eq!(reduced.size(), 64);
        assert!(
            cache.resident_bytes() + entry.retained_bytes() + reduced.bytes() <= constrained_budget
        );
        let reduced_view = reduced.view.clone();
        entry.spare = Some(reduced);
        let reused = cache
            .acquire_cube(device, &mut entry, (128, constrained_budget), &mut discard)
            .ok_or("missing recycled reduced cube")?;
        assert_eq!(reused.view, reduced_view);
        assert_eq!(
            entry.published.as_ref().map(|image| &image.cube.view),
            Some(&second_view)
        );
        assert_eq!(cache.size_reductions, 2);
        assert_eq!(discarded, [spare_view]);
        Ok(())
    }
}

fn face_view(texture: &wgpu::Texture, face: u32, level: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2),
        base_mip_level: level,
        mip_level_count: Some(1),
        base_array_layer: face,
        array_layer_count: Some(1),
        ..Default::default()
    })
}

struct ViewportKey {
    path: Vec<usize>,
    generation: u64,
    scope: [Option<RowKey>; 2],
    id: Option<String>,
}

impl ViewportKey {
    fn new(owner: Owner<'_>) -> Self {
        Self {
            path: owner.path.to_vec(),
            generation: owner.generation,
            scope: owner.scope,
            id: owner.id.map(str::to_owned),
        }
    }

    fn matches(&self, owner: Owner<'_>) -> bool {
        self.path == owner.path
            && self.generation == owner.generation
            && self.scope == owner.scope
            && self.id.as_deref() == owner.id
    }
}

#[derive(Clone, Copy)]
pub(super) struct ProbeBudget {
    faces: u32,
    capture_texels: u32,
    filters: u32,
    filter_texels: u32,
}

impl Default for ProbeBudget {
    fn default() -> Self {
        Self {
            faces: u32::MAX,
            capture_texels: u32::MAX,
            filters: u32::MAX,
            filter_texels: u32::MAX,
        }
    }
}

impl ProbeBudget {
    pub fn from_node(node: &Node) -> Self {
        let limit = |name| {
            node.int(name)
                .filter(|value| *value > 0)
                .map_or(u32::MAX, |value| u32::try_from(value).unwrap_or(u32::MAX))
        };
        Self {
            faces: limit("reflection-faces-per-frame"),
            capture_texels: limit("reflection-capture-texels-per-frame"),
            filters: limit("reflection-filter-passes-per-frame"),
            filter_texels: limit("reflection-filter-texels-per-frame"),
        }
    }

    fn limited(self) -> bool {
        self.faces_limited() || self.filters != u32::MAX || self.filter_texels != u32::MAX
    }

    fn faces_limited(self) -> bool {
        self.faces != u32::MAX || self.capture_texels != u32::MAX
    }

    fn intersection(self, other: Self) -> Self {
        Self {
            faces: self.faces.min(other.faces),
            capture_texels: self.capture_texels.min(other.capture_texels),
            filters: self.filters.min(other.filters),
            filter_texels: self.filter_texels.min(other.filter_texels),
        }
    }

    fn subtract(self, used: Self) -> Self {
        Self {
            faces: self.faces - used.faces,
            capture_texels: self.capture_after(used.capture_texels),
            filters: self.filters - used.filters,
            filter_texels: self.filter_texels - used.filter_texels,
        }
    }

    fn can_filter(self) -> bool {
        self.filters != 0 && self.filter_texels != 0
    }

    fn capture_after(self, texels: u32) -> u32 {
        if self.capture_texels == u32::MAX {
            u32::MAX
        } else {
            self.capture_texels.saturating_sub(texels)
        }
    }

    fn largest_face(self, limit: u32) -> u32 {
        // A fresh allowance can admit one whole face even if it exceeds the cap.
        if self.capture_texels == limit {
            u32::MAX
        } else {
            self.capture_texels
        }
    }
}

struct FrameBudget {
    viewport: ViewportKey,
    remaining: ProbeBudget,
}

pub(super) struct ViewBudget {
    slot: Option<usize>,
    local: ProbeBudget,
    granted: ProbeBudget,
    remaining: ProbeBudget,
    largest_face: u32,
    local_capture_limit: u32,
    captured_texels: u32,
    window_limited: bool,
    window_blocks_faces: bool,
}

impl ViewBudget {
    pub fn limited(&self) -> bool {
        self.granted.limited()
    }

    pub fn tracks_window_work(&self) -> bool {
        self.window_limited
    }

    fn faces_for(&self, texels_per_face: u32) -> u32 {
        if self.remaining.capture_texels == u32::MAX {
            return self.remaining.faces;
        }
        let regular = self.remaining.capture_texels / texels_per_face;
        self.remaining
            .faces
            .min(regular.max(u32::from(texels_per_face <= self.largest_face)))
    }

    fn window_blocks_face(&self, local: ProbeBudget, texels: u32) -> bool {
        local.faces != 0
            && texels <= local.largest_face(self.local_capture_limit)
            && self.faces_for(texels) == 0
    }

    pub fn note_pending_work(&mut self, work: &PendingWork) {
        // A following small job can spend the local remainder. Keep the
        // blocked job's claim on a fresh window budget for the next frame.
        if let Some(texels) = work.face_texels
            && !self.window_blocks_faces
        {
            self.window_blocks_faces =
                self.window_blocks_face(self.local.subtract(self.used()), texels);
        }
    }

    fn used(&self) -> ProbeBudget {
        ProbeBudget {
            capture_texels: self.captured_texels,
            ..self.granted.subtract(self.remaining)
        }
    }

    fn record_faces(&mut self, faces: u32, texels_per_face: u32) {
        if faces != 0 {
            let used = faces * texels_per_face;
            self.remaining.faces -= faces;
            self.remaining.capture_texels = self.remaining.capture_after(used);
            self.captured_texels += used;
            self.largest_face = self.remaining.capture_texels;
        }
    }
}

#[derive(Default)]
pub(super) struct PendingWork {
    face_texels: Option<u32>,
    filter: bool,
}

impl PendingWork {
    pub fn is_empty(&self) -> bool {
        self.face_texels.is_none() && !self.filter
    }

    fn faces(texels: u32) -> Self {
        Self {
            face_texels: Some(texels),
            filter: false,
        }
    }
}

struct WaitingView {
    viewport: ViewportKey,
    seen: u64,
}

#[derive(Default)]
struct WorkQueue(VecDeque<WaitingView>);

impl WorkQueue {
    fn grants(&self, owner: Owner<'_>) -> bool {
        self.0
            .front()
            .is_none_or(|view| view.viewport.matches(owner))
    }

    fn visit(&mut self, owner: Owner<'_>, frame: u64, waiting: bool, served: bool) {
        let index = self
            .0
            .iter()
            .position(|entry| entry.viewport.matches(owner));
        match (waiting, served, index) {
            (false, _, Some(index)) => {
                self.0.remove(index);
            }
            (true, false, Some(index)) => {
                self.0[index].seen = frame;
            }
            (true, _, index) => {
                if let Some(index) = index {
                    self.0.remove(index);
                }
                self.0.push_back(WaitingView {
                    viewport: ViewportKey::new(owner),
                    seen: frame,
                });
            }
            (false, _, None) => {}
        }
    }
}

#[derive(Default)]
struct WindowWork {
    limits: ProbeBudget,
    remaining: ProbeBudget,
    faces: WorkQueue,
    filter: WorkQueue,
}

impl WindowWork {
    fn begin_frame(&mut self, limits: ProbeBudget) {
        self.limits = limits;
        self.remaining = limits;
        if !limits.faces_limited() {
            self.faces.0.clear();
        }
        if limits.filters == u32::MAX && limits.filter_texels == u32::MAX {
            self.filter.0.clear();
        }
    }

    fn available(&self, owner: Owner<'_>) -> (ProbeBudget, u32) {
        if !self.limits.limited() {
            return (ProbeBudget::default(), u32::MAX);
        }
        let mut available = self.remaining;
        let largest_face = if self.faces.grants(owner) {
            available.largest_face(self.limits.capture_texels)
        } else {
            available.faces = 0;
            available.capture_texels = 0;
            0
        };
        if !self.filter.grants(owner) {
            available.filters = 0;
            available.filter_texels = 0;
        }
        (available, largest_face)
    }

    fn record(
        &mut self,
        owner: Owner<'_>,
        frame: u64,
        view: &ViewBudget,
        local: ProbeBudget,
        used: ProbeBudget,
        pending: &[PendingWork],
    ) {
        if !self.limits.limited() {
            return;
        }
        self.remaining = self.remaining.subtract(used);
        if self.limits.faces_limited() {
            self.faces.visit(
                owner,
                frame,
                view.window_blocks_faces
                    || pending
                        .iter()
                        .filter_map(|work| work.face_texels)
                        .any(|cost| view.window_blocks_face(local, cost)),
                used.faces != 0,
            );
        }
        if self.limits.filters != u32::MAX || self.limits.filter_texels != u32::MAX {
            self.filter.visit(
                owner,
                frame,
                pending.iter().any(|work| work.filter)
                    && local.can_filter()
                    && !view.remaining.can_filter(),
                used.filters != 0,
            );
        }
    }

    fn finish_frame(&mut self, frame: u64) {
        // A disappeared or no-longer-demanded viewport relinquishes its turn.
        self.faces.0.retain(|entry| entry.seen == frame);
        self.filter.0.retain(|entry| entry.seen == frame);
    }
}

#[cfg(test)]
mod window_budget_tests {
    use super::*;

    fn owner(path: &[usize]) -> Owner<'_> {
        Owner {
            path,
            generation: 1,
            scope: [None; 2],
            id: None,
            capture: None,
            logical_size: [16.0; 2],
            revision: 0,
        }
    }

    #[test]
    fn window_turns_are_independent_by_stage_and_expire_when_not_visited() {
        let left = owner(&[0]);
        let right = owner(&[1]);
        let limits = ProbeBudget {
            faces: 1,
            filters: 2,
            filter_texels: 8,
            ..ProbeBudget::default()
        };
        let mut cache = Reflections::default();
        let filter_pending = [PendingWork {
            face_texels: None,
            filter: true,
        }];
        cache.begin_frame(limits);
        let mut left_work = cache.frame_budget(left, ProbeBudget::default());
        left_work.record_faces(1, 1);
        left_work.remaining.filters = 0;
        left_work.remaining.filter_texels = 0;
        cache.store_budget(left, left_work, &[]);
        let right_work = cache.frame_budget(right, ProbeBudget::default());
        assert!(!right_work.remaining.can_filter());
        cache.store_budget(right, right_work, &filter_pending);
        cache.finish_frame(true);

        cache.begin_frame(limits);
        let mut left_work = cache.frame_budget(left, ProbeBudget::default());
        assert_eq!(left_work.remaining.faces, 1);
        assert!(!left_work.remaining.can_filter());
        left_work.record_faces(1, 1);
        cache.store_budget(left, left_work, &filter_pending);
        let mut right_work = cache.frame_budget(right, ProbeBudget::default());
        assert_eq!(right_work.remaining.faces, 0);
        assert!(right_work.remaining.can_filter());
        right_work.remaining.filters = 0;
        right_work.remaining.filter_texels = 0;
        cache.store_budget(right, right_work, &filter_pending);
        cache.finish_frame(true);

        cache.begin_frame(limits);
        let right_work = cache.frame_budget(right, ProbeBudget::default());
        assert!(!right_work.remaining.can_filter());
        cache.store_budget(right, right_work, &filter_pending);
        // The left viewport disappears before taking the reserved turn.
        cache.finish_frame(true);
        cache.begin_frame(limits);
        let right_work = cache.frame_budget(right, ProbeBudget::default());
        assert!(right_work.remaining.can_filter());
    }

    #[test]
    fn whole_faces_charge_their_actual_area_in_both_scopes() {
        let left = owner(&[0]);
        let right = owner(&[1]);
        let limits = ProbeBudget {
            capture_texels: 40,
            ..ProbeBudget::default()
        };
        let local = ProbeBudget {
            capture_texels: 4,
            ..ProbeBudget::default()
        };
        let mut cache = Reflections::default();
        cache.begin_frame(limits);
        let mut first = cache.frame_budget(left, local);
        assert_eq!(
            first.faces_for(12),
            1,
            "a face can exceed the fresh local cap"
        );
        first.record_faces(1, 12);
        assert_eq!(first.faces_for(12), 0);
        cache.store_budget(left, first, &[]);
        let second = cache.frame_budget(right, ProbeBudget::default());
        assert_eq!(second.remaining.capture_texels, 28);
        assert_eq!(second.faces_for(32), 0, "wait for a fresh window budget");
        cache.store_budget(right, second, &[PendingWork::faces(32)]);
        cache.finish_frame(true);

        cache.begin_frame(limits);
        let first = cache.frame_budget(left, local);
        assert_eq!(
            first.faces_for(12),
            0,
            "the waiting viewport has the first turn"
        );
        cache.store_budget(left, first, &[PendingWork::faces(12)]);
        let mut second = cache.frame_budget(right, ProbeBudget::default());
        assert_eq!(second.faces_for(32), 1);
        second.record_faces(1, 32);
        cache.store_budget(right, second, &[]);
        cache.finish_frame(true);

        cache.begin_frame(ProbeBudget {
            capture_texels: 8,
            ..ProbeBudget::default()
        });
        let mut first = cache.frame_budget(left, local);
        assert_eq!(
            first.faces_for(64),
            1,
            "one oversized face must be able to make progress"
        );
        first.record_faces(1, 64);
        cache.store_budget(left, first, &[]);
        let second = cache.frame_budget(right, ProbeBudget::default());
        assert_eq!(
            second.faces_for(1),
            0,
            "the oversize used the window budget"
        );
    }

    #[test]
    fn a_smaller_job_does_not_erase_a_deferred_large_face() {
        let left = owner(&[0]);
        let right = owner(&[1]);
        let limits = ProbeBudget {
            capture_texels: 40,
            ..ProbeBudget::default()
        };
        let local = ProbeBudget {
            capture_texels: 4,
            ..ProbeBudget::default()
        };
        let mut cache = Reflections::default();
        cache.begin_frame(limits);
        let mut first = cache.frame_budget(left, ProbeBudget::default());
        first.record_faces(1, 1);
        cache.store_budget(left, first, &[]);
        let mut second = cache.frame_budget(right, local);
        let large = PendingWork::faces(64);
        assert_eq!(second.faces_for(64), 0);
        second.note_pending_work(&large);
        assert_eq!(second.faces_for(4), 1);
        second.record_faces(1, 4);
        cache.store_budget(right, second, &[large]);
        cache.finish_frame(true);
        cache.begin_frame(limits);
        assert_eq!(
            cache
                .frame_budget(left, ProbeBudget::default())
                .faces_for(1),
            0
        );
        assert_eq!(cache.frame_budget(right, local).faces_for(64), 1);
    }
}

struct Entry {
    viewport: ViewportKey,
    slot: ReflectionProbeId,
    layers: u64,
    published: Option<CaptureImage>,
    pending: Option<CaptureJob>,
    spare: Option<CapturedCube>,
    frame: u64,
    last_work_frame: Option<u64>,
}

impl Entry {
    fn owns_probe(&self, key: (Owner<'_>, &ReflectionProbeId, u64)) -> bool {
        let (owner, slot, layers) = key;
        &self.slot == slot && self.layers == layers && self.viewport.matches(owner)
    }

    fn cube_bytes(&self) -> u64 {
        self.published
            .as_ref()
            .map_or(0, |image| image.cube.bytes())
            + self
                .pending
                .as_ref()
                .map_or(0, |job| job.image.cube.bytes())
            + self.spare.as_ref().map_or(0, CapturedCube::bytes)
    }

    fn retained_bytes(&self) -> u64 {
        self.cube_bytes()
            + self
                .pending
                .as_ref()
                .and_then(|job| job.scratch.as_deref())
                .map_or(0, FilterScratch::bytes)
    }

    fn budgeted_bytes(&self) -> u64 {
        self.cube_bytes()
            + self
                .pending
                .as_ref()
                .filter(|job| job.progressive)
                .map_or(0, |job| mip_bytes(job.image.cube.size() / 2))
    }

    fn discard_bindings(&self, mut discard: impl FnMut(&wgpu::TextureView)) {
        for cube in self
            .published
            .iter()
            .map(|image| &image.cube)
            .chain(self.pending.iter().map(|job| &job.image.cube))
            .chain(self.spare.iter())
        {
            discard(&cube.view);
        }
    }
}

struct CaptureImage {
    capture: ReflectionCapture,
    scene: ProbeScene,
    feeds: Vec<(CaptureRead, u64)>,
    panel_stamps: Vec<super::spatial_capture::PanelStamp>,
    items: ItemTextureVersions,
    cube: CapturedCube,
}

pub(super) struct ProbeInputs<'a> {
    pub scene: &'a ProbeScene,
    pub feeds: &'a CaptureViews,
    pub items: &'a ItemTextureViews,
    pub panels: &'a super::spatial_capture::Panels,
}

impl CaptureImage {
    fn inputs_match(
        &self,
        sources: &ProbeInputs<'_>,
        settings: ReflectionCapture,
        position: [f32; 3],
        layers: u64,
    ) -> bool {
        self.capture == settings
            && self.cube.position == position
            && (settings.refresh == ReflectionRefresh::FirstFrame
                || (self
                    .feeds
                    .iter()
                    .map(|(name, revision)| (name, *revision))
                    .eq(sources
                        .feeds
                        .iter()
                        .map(|(name, image)| (name, image.revision)))
                    && self.items == ItemTextureVersions::select(sources.items, |_| true)
                    && self.scene.solid == sources.scene.solid
                    && self.scene.sections == sources.scene.sections
                    && self
                        .panel_stamps
                        .iter()
                        .eq(sources.panels.iter().map(|panel| &panel.stamp))
                    && same_probe_scene(&self.scene.node, &sources.scene.node, position, layers)))
    }
}

struct CaptureJob {
    image: CaptureImage,
    panels: super::spatial_capture::Panels,
    slicing: ReflectionSlicing,
    captured_faces: u32,
    filtered: u32,
    filter_offset: u32,
    recorded_frame: Option<u64>,
    complete: bool,
    progressive: bool,
    scratch: Option<Arc<FilterScratch>>,
    frozen_inputs: Option<Arc<FrozenProbeInputs>>,
}

pub(super) struct FrozenProbeInputs {
    pub feeds: FrozenCaptureViews,
    pub items: FrozenItemTextures,
}

pub(super) struct CaptureStep {
    pub cube: CapturedCube,
    pub scene: Node,
    sections: SceneSectionSnapshot,
    pub panels: super::spatial_capture::Panels,
    pub faces: Range<u32>,
    pub capture_texels: u64,
    filters: Range<u32>,
    filter_by_face: bool,
    first_filter_texel: u32,
    last_filter_end: Option<u32>,
    old_tail: Option<CapturedCube>,
    scratch: Option<Arc<FilterScratch>>,
    pub filter_texels: u64,
    pub complete: bool,
    pub use_feeds: bool,
    pub frozen_inputs: Option<Arc<FrozenProbeInputs>>,
}

impl CaptureStep {
    pub(super) fn camera(&self, face: usize, layers: u64) -> Option<SceneCamera> {
        SceneCamera::reflection_face(self.cube.position, face, layers)
            .map(|camera| camera.with_section_snapshot(self.sections))
    }
}

#[derive(Default)]
pub(super) struct ProbeFrame {
    pub output: Option<CapturedCube>,
    pub step: Option<CaptureStep>,
    pub needs_redraw: bool,
    pub pending: PendingWork,
}

impl CaptureJob {
    fn ready_mips(&self) -> u32 {
        if self.captured_faces == FACES {
            1 + self.filtered / FACES
        } else {
            0
        }
    }

    fn at_mip_boundary(&self) -> bool {
        self.filtered.is_multiple_of(FACES) && self.filter_offset == 0
    }

    fn next(&mut self, frame: u64, budget: &mut ViewBudget) -> Option<CaptureStep> {
        if self.recorded_frame == Some(frame) || self.complete {
            return None;
        }
        let last_mip = self.image.cube.last_mip;
        let face_limit = if self.slicing == ReflectionSlicing::IndividualFaces {
            1
        } else {
            FACES
        };
        let texels_per_face = self.image.cube.size().pow(2);
        let face_count = (FACES - self.captured_faces)
            .min(face_limit)
            .min(budget.faces_for(texels_per_face));
        let faces = self.captured_faces..self.captured_faces + face_count;
        let total_filters = last_mip * FACES;
        let filter_limit = if faces.end == FACES
            && self.filtered < total_filters
            && (faces.is_empty() || self.slicing == ReflectionSlicing::None)
        {
            match self.slicing {
                ReflectionSlicing::None => total_filters - self.filtered,
                ReflectionSlicing::IndividualFaces => last_mip - self.filtered % last_mip,
                ReflectionSlicing::AllFacesAtOnce => FACES - self.filtered % FACES,
            }
        } else {
            0
        };
        let filter_by_face = self.slicing == ReflectionSlicing::IndividualFaces;
        let first_filter = self.filtered;
        let first_filter_texel = self.filter_offset;
        let before = budget.remaining.filter_texels;
        let mut passes = 0;
        for _ in 0..filter_limit.min(budget.remaining.filters) {
            if budget.remaining.filter_texels == 0 {
                break;
            }
            let (level, _) = filter_face(self.filtered, last_mip, filter_by_face);
            let size = (self.image.cube.size() >> level).max(1);
            let face_texels = size * size;
            let texels = (face_texels - self.filter_offset).min(budget.remaining.filter_texels);
            budget.remaining.filter_texels -= texels;
            passes += 1;
            self.filter_offset += texels;
            if self.filter_offset == face_texels {
                self.filtered += 1;
                self.filter_offset = 0;
            }
        }
        let filters = first_filter..first_filter + passes;
        if faces.is_empty() && filters.is_empty() {
            return None;
        }
        budget.record_faces(face_count, texels_per_face);
        budget.remaining.filters -= passes;
        self.recorded_frame = Some(frame);
        self.captured_faces = faces.end;
        self.complete = self.captured_faces == FACES && self.filtered == total_filters;
        Some(CaptureStep {
            cube: self.image.cube.clone(),
            scene: self.image.scene.node.clone(),
            sections: self.image.scene.sections,
            panels: self.panels.clone(),
            faces,
            capture_texels: u64::from(face_count * texels_per_face),
            filters,
            filter_by_face,
            first_filter_texel,
            last_filter_end: (self.filter_offset != 0).then_some(self.filter_offset),
            old_tail: None,
            scratch: None,
            filter_texels: u64::from(before - budget.remaining.filter_texels),
            complete: self.complete,
            use_feeds: !self.image.feeds.is_empty(),
            frozen_inputs: self.frozen_inputs.clone(),
        })
    }
}

fn filter_face(unit: u32, last_mip: u32, by_face: bool) -> (u32, u32) {
    if by_face {
        (1 + unit % last_mip, unit / last_mip)
    } else {
        (1 + unit / FACES, unit % FACES)
    }
}

#[derive(Default)]
pub(super) struct Reflections {
    entries: VecDeque<Entry>,
    filter: Option<Filter>,
    frame: u64,
    revision: u64,
    budgets: Vec<FrameBudget>,
    window_work: WindowWork,
    pub size_reductions: u64,
}

impl Reflections {
    pub fn resident_bytes(&self) -> u64 {
        self.entries.iter().map(Entry::retained_bytes).sum()
    }

    fn budgeted_bytes(&self) -> u64 {
        self.entries.iter().map(Entry::budgeted_bytes).sum()
    }

    fn acquire_cube(
        &mut self,
        device: &wgpu::Device,
        entry: &mut Entry,
        (requested, byte_limit): (u32, u64),
        discard_binding: &mut impl FnMut(&wgpu::TextureView),
    ) -> Option<CapturedCube> {
        let device_limit = device.limits().max_texture_dimension_2d;
        let desired = requested.min(device_limit);
        let spare = entry.spare.take();
        if spare.as_ref().is_some_and(|cube| cube.size() == desired) {
            self.size_reductions += u64::from(desired < requested);
            return spare;
        }

        let occupied = self.budgeted_bytes() + entry.budgeted_bytes();
        let reclaimable: u64 = self
            .entries
            .iter()
            .filter_map(|entry| entry.spare.as_ref().map(CapturedCube::bytes))
            .sum();
        let Some(size) = fit_face_size(desired, occupied - reclaimable, byte_limit) else {
            entry.spare = spare;
            return None;
        };
        self.size_reductions += u64::from(size < requested);
        if spare.as_ref().is_some_and(|cube| cube.size() == size) {
            return spare;
        }
        if let Some(spare) = spare {
            discard_binding(&spare.view);
        }
        let limit = if size <= MIN_FACE_SIZE {
            byte_limit
        } else {
            byte_limit.saturating_sub(MIN_SIZE_RESERVE)
        };
        let bytes = cubemap_bytes(size);
        let mut occupied = occupied;
        // Reclaim only spare allocations, starting with the oldest.
        // A probe keeps sampling its last complete image during a resize.
        for other in self.entries.iter_mut().rev() {
            if occupied + bytes <= limit {
                break;
            }
            if let Some(spare) = other.spare.take() {
                occupied -= spare.bytes();
                discard_binding(&spare.view);
            }
        }
        Some(CapturedCube::new(device, size))
    }

    pub fn frame_budget(&mut self, owner: Owner<'_>, limits: ProbeBudget) -> ViewBudget {
        let existing = self
            .budgets
            .iter()
            .position(|entry| entry.viewport.matches(owner));
        let local = existing.map_or(limits, |index| self.budgets[index].remaining);
        let slot = existing.or_else(|| {
            limits.limited().then(|| {
                let index = self.budgets.len();
                self.budgets.push(FrameBudget {
                    viewport: ViewportKey::new(owner),
                    remaining: limits,
                });
                index
            })
        });
        let (window_work, window_largest_face) = self.window_work.available(owner);
        let granted = local.intersection(window_work);
        ViewBudget {
            slot,
            local,
            granted,
            remaining: granted,
            largest_face: local
                .largest_face(limits.capture_texels)
                .min(window_largest_face),
            local_capture_limit: limits.capture_texels,
            captured_texels: 0,
            window_limited: self.window_work.limits.limited(),
            window_blocks_faces: false,
        }
    }

    pub fn store_budget(&mut self, owner: Owner<'_>, ticket: ViewBudget, pending: &[PendingWork]) {
        let used = ticket.used();
        let local = ticket.local.subtract(used);
        if let Some(slot) = ticket.slot {
            self.budgets[slot].remaining = local;
        }
        self.window_work
            .record(owner, self.frame, &ticket, local, used, pending);
    }

    pub fn idle_view(&mut self, owner: Owner<'_>) {
        self.window_work
            .faces
            .visit(owner, self.frame, false, false);
        self.window_work
            .filter
            .visit(owner, self.frame, false, false);
    }
    pub fn last_work(&self, key: (Owner<'_>, &ReflectionProbeId, u64)) -> Option<u64> {
        self.entries
            .iter()
            .find(|entry| entry.owns_probe(key))?
            .last_work_frame
    }

    pub fn contains_view(&self, view: &wgpu::TextureView) -> bool {
        self.entries.iter().any(|entry| {
            entry
                .published
                .as_ref()
                .is_some_and(|image| image.cube.view == *view)
                || entry.pending.as_ref().is_some_and(|job| {
                    job.progressive && job.ready_mips() > 0 && job.image.cube.view == *view
                })
                || entry.spare.as_ref().is_some_and(|cube| cube.view == *view)
        })
    }

    pub fn begin_frame(&mut self, window_budget: ProbeBudget) {
        self.frame = self.frame.wrapping_add(1);
        self.budgets.clear();
        self.window_work.begin_frame(window_budget);
        self.entries
            .retain(|entry| self.frame.wrapping_sub(entry.frame) <= 120);
    }

    pub fn finish_frame(&mut self, submitted: bool) {
        self.window_work.finish_frame(self.frame);
        for entry in &mut self.entries {
            let Some(job) = entry.pending.as_mut() else {
                continue;
            };
            if job.recorded_frame != Some(self.frame) {
                continue;
            }
            if !submitted {
                // Incomplete passes may have reached a nested encoder. Start from
                // a fresh set of base faces before letting the cube be sampled.
                entry.spare = entry.pending.take().map(|job| job.image.cube);
            } else if job.complete {
                if let Some(job) = entry.pending.take() {
                    let previous = entry.published.replace(job.image);
                    entry.spare = previous.map(|image| image.cube);
                }
            } else if job.captured_faces == FACES {
                job.frozen_inputs = None;
                job.panels = Default::default();
                if job.at_mip_boundary() {
                    job.scratch = None;
                }
            }
        }
    }

    pub fn first_frame_ready(
        &self,
        key: (Owner<'_>, &ReflectionProbeId, u64),
        probe: &ReflectionProbe,
        capture: ReflectionCapture,
    ) -> bool {
        capture.refresh == ReflectionRefresh::FirstFrame
            && self.entries.iter().any(|entry| {
                entry.owns_probe(key)
                    && entry.pending.is_none()
                    && entry.published.as_ref().is_some_and(|image| {
                        image.capture == capture && image.cube.position == probe.position
                    })
            })
    }

    pub fn prepare(
        &mut self,
        (device, mut discard_binding): (&wgpu::Device, impl FnMut(&wgpu::TextureView)),
        sources: ProbeInputs<'_>,
        key: (Owner<'_>, &ReflectionProbeId, u64),
        probe: &ReflectionProbe,
        capture: ReflectionCapture,
        budget: &mut ViewBudget,
    ) -> ProbeFrame {
        let (viewport, slot, layers) = key;
        let same_scope = |entry: &Entry| {
            entry.viewport.generation == viewport.generation && entry.layers == layers
        };
        let same_slot = |entry: &Entry| entry.owns_probe(key);
        let owner = self.entries.iter().position(same_slot);
        let working = owner.is_some_and(|index| self.entries[index].pending.is_some());
        if !working && capture.refresh != ReflectionRefresh::EveryFrame {
            let index = self.entries.iter().position(|entry| {
                same_scope(entry)
                    && (capture.refresh != ReflectionRefresh::FirstFrame || same_slot(entry))
                    && entry.published.as_ref().is_some_and(|image| {
                        image.inputs_match(&sources, capture, probe.position, layers)
                    })
            });
            if let Some(mut entry) = index.and_then(|index| self.entries.remove(index)) {
                entry.frame = self.frame;
                if capture.refresh == ReflectionRefresh::OnChange
                    && let Some(image) = &mut entry.published
                    && !same_inputs(&image.scene.node, &sources.scene.node)
                {
                    image.scene = sources.scene.clone();
                }
                let output = entry.published.as_ref().map(|image| image.cube.clone());
                self.entries.push_front(entry);
                return ProbeFrame {
                    output,
                    ..ProbeFrame::default()
                };
            }
        }
        let requested = if sources.scene.solid { 1 } else { capture.size };
        if !working && budget.remaining.faces == 0 {
            let output = owner.and_then(|index| {
                let entry = self.entries.get_mut(index)?;
                entry.frame = self.frame;
                entry.published.as_ref().map(|image| image.cube.clone())
            });
            return ProbeFrame {
                output,
                needs_redraw: true,
                pending: PendingWork::faces(
                    requested
                        .min(device.limits().max_texture_dimension_2d)
                        .pow(2),
                ),
                ..ProbeFrame::default()
            };
        }
        let mut entry = if let Some(entry) = owner.and_then(|index| self.entries.remove(index)) {
            entry
        } else {
            if self.entries.len() >= MAX_PROBES {
                let Some(index) = self
                    .entries
                    .iter()
                    .rposition(|entry| entry.frame != self.frame)
                else {
                    return ProbeFrame::default();
                };
                if let Some(removed) = self.entries.remove(index) {
                    removed.discard_bindings(&mut discard_binding);
                }
            }
            Entry {
                viewport: ViewportKey::new(viewport),
                slot: slot.clone(),
                layers,
                published: None,
                pending: None,
                spare: None,
                frame: self.frame,
                last_work_frame: None,
            }
        };
        entry.frame = self.frame;
        if entry.pending.is_none() {
            let Some(mut cube) = self.acquire_cube(
                device,
                &mut entry,
                (requested, MAX_CUBEMAP_BYTES),
                &mut discard_binding,
            ) else {
                let output = entry.published.as_ref().map(|image| image.cube.clone());
                self.entries.push_front(entry);
                return ProbeFrame {
                    output,
                    needs_redraw: true,
                    pending: PendingWork::faces(
                        requested
                            .min(device.limits().max_texture_dimension_2d)
                            .pow(2),
                    ),
                    ..ProbeFrame::default()
                };
            };
            cube.position = probe.position;
            let slicing = capture.slicing;
            // A split mip can require temporary storage even if the budgets
            // were unlimited when the job started. Reserve its maximum size.
            let progressive = slicing == ReflectionSlicing::AllFacesAtOnce
                && cube.last_mip > 0
                && entry.published.as_ref().is_some_and(|image| {
                    image.cube.size() == cube.size() && image.cube.position == cube.position
                })
                && self.budgeted_bytes()
                    + entry.budgeted_bytes()
                    + cube.bytes()
                    + mip_bytes(cube.size() / 2)
                    <= MAX_CUBEMAP_BYTES;
            let freeze_inputs = !sources.scene.solid
                && (slicing == ReflectionSlicing::IndividualFaces
                    || budget.faces_for(cube.size().pow(2)) < FACES);
            entry.pending = Some(CaptureJob {
                image: CaptureImage {
                    capture,
                    scene: sources.scene.clone(),
                    feeds: sources
                        .feeds
                        .iter()
                        .map(|(name, image)| (name.clone(), image.revision))
                        .collect(),
                    items: ItemTextureVersions::select(sources.items, |_| true),
                    panel_stamps: sources
                        .panels
                        .iter()
                        .map(|panel| panel.stamp.clone())
                        .collect(),
                    cube,
                },
                panels: sources.panels.clone(),
                slicing,
                captured_faces: 0,
                filtered: 0,
                filter_offset: 0,
                recorded_frame: None,
                complete: false,
                progressive,
                scratch: None,
                frozen_inputs: freeze_inputs.then(|| {
                    Arc::new(FrozenProbeInputs {
                        feeds: FrozenCaptureViews::new(sources.feeds),
                        items: FrozenItemTextures::new(sources.items),
                    })
                }),
            });
        }
        let Some(job) = &mut entry.pending else {
            return ProbeFrame::default();
        };
        let mut output = entry.published.as_ref().map(|image| image.cube.clone());
        let previous_mips = job.ready_mips();
        let mut step = job.next(self.frame, budget);
        if let Some(step) = &mut step {
            entry.last_work_frame = Some(self.frame);
            if job.progressive {
                if previous_mips == 0 && job.ready_mips() > 0 {
                    step.old_tail = output.clone();
                }
                if !step.filters.is_empty() && (job.scratch.is_some() || !job.at_mip_boundary()) {
                    let (level, _) = filter_face(step.filters.start, step.cube.last_mip, false);
                    let size = step.cube.size() >> level;
                    step.scratch = Some(
                        job.scratch
                            .get_or_insert_with(|| Arc::new(FilterScratch::new(device, size)))
                            .clone(),
                    );
                }
            }
            if job.complete || (job.progressive && job.ready_mips() != previous_mips) {
                self.revision = self.revision.wrapping_add(1);
                job.image.cube.revision = self.revision;
            }
        }
        if job.complete || (job.progressive && job.ready_mips() > 0) {
            output = Some(job.image.cube.clone());
        }
        let needs_redraw = !job.complete
            || !job
                .image
                .inputs_match(&sources, capture, probe.position, layers);
        let pending = PendingWork {
            face_texels: (job.captured_faces < FACES).then(|| job.image.cube.size().pow(2)),
            filter: job.captured_faces == FACES && !job.complete,
        };
        self.entries.push_front(entry);
        ProbeFrame {
            output,
            step,
            needs_redraw,
            pending,
        }
    }

    pub fn prefilter(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        step: &CaptureStep,
    ) -> u64 {
        // All base faces are ready. Seed the rougher mips from the last
        // complete capture and leave that texture available for frame rollback.
        if let Some(old) = &step.old_tail {
            for level in 1..=step.cube.last_mip {
                copy_mip(
                    encoder,
                    &old.gpu.texture,
                    level,
                    &step.cube.gpu.texture,
                    level,
                );
            }
        }
        if step.filters.is_empty() {
            return 0;
        }
        let filter = self.filter.get_or_insert_with(|| Filter::new(device));
        for unit in step.filters.clone() {
            let (level, face) = filter_face(unit, step.cube.last_mip, step.filter_by_face);
            let size = (step.cube.size() >> level).max(1);
            let first = if unit == step.filters.start {
                step.first_filter_texel
            } else {
                0
            };
            let end = if unit + 1 == step.filters.end {
                step.last_filter_end.unwrap_or(size * size)
            } else {
                size * size
            };
            let full_face = first == 0 && end == size * size;
            let index = ((level - 1) * FACES + face) as usize;
            let mip = step.cube.gpu.filtered[index]
                .get_or_init(|| filter.mip_face(device, &step.cube, level, face));
            let mut pass = crate::viewport_gpu_timing::render_pass(
                encoder,
                &wgpu::RenderPassDescriptor {
                    label: Some("XRack reflection prefilter roughness mip"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: step
                            .scratch
                            .as_ref()
                            .map_or(&mip.target, |scratch| &scratch.faces[face as usize]),
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: if full_face {
                                wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                            } else {
                                wgpu::LoadOp::Load
                            },
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                },
            );
            pass.set_pipeline(&filter.pipeline);
            pass.set_bind_group(0, &mip.input, &[]);
            if full_face {
                pass.draw(0..3, 0..1);
            } else {
                // Draw whole rows together and clip the two partial rows
                // independently. Fragment coordinates remain face-relative.
                let mut pixel = first;
                while pixel < end {
                    let (x, y) = (pixel % size, pixel / size);
                    let remaining = end - pixel;
                    let (width, height) = if x == 0 && remaining >= size {
                        (size, remaining / size)
                    } else {
                        ((size - x).min(remaining), 1)
                    };
                    pass.set_scissor_rect(x, y, width, height);
                    pass.draw(0..3, 0..1);
                    pixel += width * height;
                }
            }
        }
        // In this mode a step covers at most one level. Expose it once each
        // face has been fully written, including the last partial face.
        if let Some(scratch) = &step.scratch
            && step.filters.end.is_multiple_of(FACES)
            && step.last_filter_end.is_none()
        {
            let (level, _) = filter_face(step.filters.start, step.cube.last_mip, false);
            copy_mip(encoder, &scratch.texture, 0, &step.cube.gpu.texture, level);
        }
        step.filters.len() as u64
    }
}

impl Filter {
    fn mip_face(
        &self,
        device: &wgpu::Device,
        cube: &CapturedCube,
        level: u32,
        face: u32,
    ) -> MipFace {
        let size = (cube.size() >> level).max(1);
        let roughness = level as f32 / cube.last_mip as f32;
        let words = [face, size, roughness.to_bits(), 0];
        let bytes: Vec<_> = words.into_iter().flat_map(u32::to_ne_bytes).collect();
        let settings = buffer(
            device,
            "XRack reflection prefilter face",
            &bytes,
            wgpu::BufferUsages::UNIFORM,
        );
        let input = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack reflection prefilter inputs"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&cube.gpu.base),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: settings.as_entire_binding(),
                },
            ],
        });
        MipFace {
            target: face_view(&cube.gpu.texture, face, level),
            input,
        }
    }
}

pub(super) fn same_inputs(a: &Node, b: &Node) -> bool {
    a.properties.len() == b.properties.len()
        && a.properties
            .entries()
            .zip(b.properties.entries())
            .all(|((a_key, a), (b_key, b))| {
                a_key == b_key
                    && match (a, b) {
                        (
                            xrack_runtime::PropertyRef::SceneObjects(a),
                            xrack_runtime::PropertyRef::SceneObjects(b),
                        ) => Arc::ptr_eq(a, b),
                        _ => a == b,
                    }
            })
}

fn same_probe_scene(a: &Node, b: &Node, position: [f32; 3], layers: u64) -> bool {
    if same_inputs(a, b) {
        return true;
    }
    if a.properties.len() != b.properties.len()
        || a.properties.contains_key("particle-emitters")
        || !a
            .properties
            .entries()
            .zip(b.properties.entries())
            .all(|((an, av), (bn, bv))| {
                an == bn && (an.id() == Some(xrack_runtime::PropertyId::MODEL) || av == bv)
            })
    {
        return false;
    }
    let (
        Some(xrack_runtime::PropertyRef::SceneObjects(old)),
        Some(xrack_runtime::PropertyRef::SceneObjects(new)),
        Some(camera),
    ) = (
        a.properties.get("model"),
        b.properties.get("model"),
        SceneCamera::reflection_face(position, 0, layers),
    )
    else {
        return false;
    };
    let fade = SceneLodFade::from_node(a);
    let old_geometry = old.render_geometry(&camera, fade);
    let new_geometry = new.render_geometry(&camera, fade);
    if old_geometry.lod_fade != new_geometry.lod_fade
        || old_geometry.objects() != new_geometry.objects()
    {
        return false;
    }
    let old_lights = LightSet::from_node(a, Some(old), Some(&old_geometry), layers);
    let new_lights = LightSet::from_node(b, Some(new), Some(&new_geometry), layers);
    old_lights == new_lights && old_lights.lights() == new_lights.lights()
}

/// Capture inputs have no dependencies on the observing camera or screen effects.
#[derive(Clone)]
pub(super) struct ProbeScene {
    pub node: Node,
    sections: SceneSectionSnapshot,
    pub solid: bool,
}

pub(super) fn capture_node(
    view: &Node,
    layers: u64,
    probe: &ReflectionProbe,
    has_panels: bool,
) -> ProbeScene {
    let mut scene = Node::new("SceneView3D", None);
    for name in [
        "model",
        "lod-fade-width",
        "lod-fade-distance",
        "lights",
        "imported-lights",
        "environment",
        "environment-sky",
        "environment-yaw",
        "environment-pitch",
        "environment-roll",
        "environment-horizon",
        "environment-intensity",
        "ambient-color",
        "ambient-intensity",
        "light-yaw",
        "light-elevation",
        "scene-background",
        "shadows",
        "shadow-map-size",
        "shadow-map-precision",
        "shadow-bias",
        "order-independent-transparency",
    ]
    .into_iter()
    .chain(
        probe
            .capture_skybox
            .then_some("environment-skybox")
            .into_iter()
            .chain(
                SKYBOX_PROPERTIES
                    .into_iter()
                    .filter(|_| probe.capture_skybox),
            ),
    ) {
        if let Some(value) = view.properties.get(name) {
            scene.write_input(name, value.to_input());
        }
    }
    if super::particles::particle_budget(view) > 0
        && let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
            view.properties.get("particle-emitters")
    {
        let follows = super::particles::FollowSources::new(emitters);
        let casts = |emitter: &xrack_runtime::scene3d::ParticleEmitter| {
            emitter.has_output()
                && emitter.layers & layers != 0
                && emitter.casts_reflections
                && (emitter.follow_emitter.is_empty() || follows.source(emitter).is_some())
        };
        let sources: std::collections::HashSet<_> = emitters
            .iter()
            .filter(|emitter| casts(emitter))
            .filter_map(|emitter| follows.source(emitter))
            .map(std::ptr::from_ref)
            .collect();
        let reflected: Arc<[_]> = emitters
            .iter()
            .filter(|emitter| casts(emitter) || sources.contains(&std::ptr::from_ref(*emitter)))
            .cloned()
            .collect();
        if !reflected.is_empty() {
            // Cubemap capture supports ordinary blending and weighted accumulation.
            // Linked-list transparency uses the weighted path on capture targets.
            if reflected
                .iter()
                .any(|emitter| casts(emitter) && emitter.model.is_none())
                && let Some(mode) = view.text("oit-method")
            {
                scene.write_input(
                    "order-independent-transparency",
                    matches!(mode, "weighted" | "linked-list"),
                );
            }
            for key in ["particle-time", "particle-budget"] {
                if let Some(value) = view.properties.get(key) {
                    scene.write_input(key, value.to_input());
                }
            }
            if let Some(xrack_runtime::PropertyRef::SceneParticleAffectors(affectors)) =
                view.properties.get("particle-affectors")
            {
                let mut all_layers = 0;
                let mut groups: std::collections::HashMap<&str, u64> =
                    std::collections::HashMap::new();
                for emitter in reflected.iter() {
                    let projected = emitter.layers & layers;
                    let active = if projected == 0 {
                        emitter.layers
                    } else {
                        projected
                    };
                    all_layers |= active;
                    if let Some(group) = emitter.particle_group() {
                        *groups.entry(group).or_default() |= active;
                    }
                }
                scene.write_input(
                    "particle-affectors",
                    xrack_runtime::PropertyValue::SceneParticleAffectors(
                        affectors
                            .iter()
                            .filter(|affector| {
                                let active =
                                    affector.particle_group().map_or(all_layers, |group| {
                                        groups.get(group).copied().unwrap_or(0)
                                    });
                                affector.active_for_layers(active)
                            })
                            .cloned()
                            .collect(),
                    ),
                );
            }
            scene.write_input(
                "particle-emitters",
                xrack_runtime::PropertyValue::SceneParticleEmitters(reflected),
            );
        }
    }
    if let Some(color) = probe.clear_color {
        scene.write_input("scene-background", color);
    }
    // Keep one texel per face when the explicit background supplies all
    // radiance. Roughness cannot change a constant, so no mip filter is needed.
    let solid = !has_panels
        && probe.clear_color.is_some()
        && !scene.properties.contains_key("particle-emitters")
        && SkyboxInput::from_node(&scene, EnvironmentInput::from_node(&scene).as_ref()).is_none()
        && match (
            scene.properties.get("model"),
            SceneCamera::reflection_face(probe.position, 0, layers),
        ) {
            (Some(xrack_runtime::PropertyRef::SceneObjects(model)), Some(face)) => model
                .render_geometry(&face, SceneLodFade::from_node(&scene))
                .iter()
                .all(|object| !object.casts_reflections || object.layers & layers == 0),
            _ => false,
        };
    if solid {
        scene.retain_properties(|name, _| name == "scene-background");
    }
    let sections = if !solid && probe.capture_sections {
        SceneCamera::reflection_sections(view, probe.position, layers)
    } else {
        SceneSectionSnapshot::default()
    };
    ProbeScene {
        node: scene,
        sections,
        solid,
    }
}

struct Filter {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl Filter {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack cubemap GGX prefilter"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("cube_direction.wgsl"),
                    "\n",
                    include_str!("reflection_filter.wgsl")
                )
                .into(),
            ),
        });
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("XRack cubemap GGX prefilter"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let layout = pipeline.get_bind_group_layout(0);
        Self {
            pipeline,
            layout,
            sampler,
        }
    }
}
