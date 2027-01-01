//! Camera-facing sprites evaluated from emitter uniforms and GPU instance indices.
use crate::viewport_gpu_timing::RecordedRenderPass;
use std::sync::Arc;
use std::{
    collections::{HashMap, VecDeque},
    ops::Deref,
};
use xrack_painter::renderer::programs::DevicePrograms as _;

use xrack_runtime::scene_effect::{CapturePipelineState, CaptureRenderables};
use xrack_runtime::{
    Node, ViewportParticleEmitterStats,
    scene3d::{
        CaptureMaterial, MAX_PARTICLE_AFFECTORS, MAX_PARTICLE_EMITTERS, MAX_PARTICLES,
        MAX_SCENE_LIGHTS, Mesh3D, ParticleAffector, ParticleBlend, ParticleEmitter,
        ParticleFadeEffect, ParticleFollowPlan, ParticleMotion, ParticleSample, ParticleSortMode,
        SceneCamera, SceneGeometry, TrailTexcoordMode,
    },
};

use super::multisampling::SampleCount;
use super::{
    append_floats, buffer,
    lighting::{LightBuffers, LightSet},
    linear_rgb,
    linked_transparency::{PARTICLE_LIGHT_BINDING, PARTICLE_TRAIL_BINDING},
    particle_affectors::{AffectorBindings, AffectorBuffers},
    particle_follow::{CHILDREN_PER_JOB, FOLLOW_BINDING, FollowGenerator, FollowInputs, JOB_BYTES},
    particle_instances::{ModelInputs, ModelInstanceGenerator},
    particle_meshes::{MeshSurfaceBuffers, SurfaceBinding},
    particle_sort::{ParticleSorter, SORT_BINDING, SortInputs},
    particle_textures::{SpriteBinding, SpriteTextures},
    particle_tracks::{EmissionTrackBuffers, TRACK_BINDING, particles_shader},
    particle_trails::{TrailGenerator, TrailInputs},
    pipeline::ColorOutput,
};

const VIEW_BYTES: usize = 160 + super::SECTION_UNIFORM_BYTES;
const VIEW_CACHE_CAPACITY: usize = 32;
// Every emitter occupies fourteen aligned vec4 slots in the shader.
const EMITTER_BYTES: usize = 256;
const MOTION_BYTES: usize = 208;
const TRAIL_BYTES: usize = 48;
const POSE_BYTES: usize = 80;
pub(super) const POSE_BINDING: u32 = 9;
const SCENE_DEPTH_BINDING: u32 = 12;
const DEPTH_PROJECTION_BINDING: u32 = 13;
pub(super) const VIEW_BINDING: u32 = 14;

/// Sample the lower-resolution, jittered opaque depth while compositing
/// display-resolution billboards and ribbons. No full-size depth copy.
pub(super) struct DisplayDepth<'a> {
    source: &'a super::FocusDepth,
    params: wgpu::Buffer,
}

impl<'a> DisplayDepth<'a> {
    pub fn new(
        device: &wgpu::Device,
        source: &'a super::FocusDepth,
        size: [u32; 2],
        jitter: [f32; 2],
        reverse: bool,
    ) -> Self {
        let mut bytes = Vec::with_capacity(32);
        append_floats(
            &mut bytes,
            [
                1. / size[0] as f32,
                1. / size[1] as f32,
                jitter[0],
                jitter[1],
                f32::from(reverse),
                0.,
                0.,
                0.,
            ],
        );
        let params = buffer(
            device,
            "Particle display projection",
            &bytes,
            wgpu::BufferUsages::UNIFORM,
        );
        Self { source, params }
    }

    fn bindings(&self, device: &wgpu::Device, pipeline: &wgpu::RenderPipeline) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Particle display depth"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.source.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.params.as_entire_binding(),
                },
            ],
        })
    }
}

fn intersection_shader(source: &str) -> String {
    let mut output = source
        .replacen(
            "return 1.0; // XRack particle intersection fade",
            "return sample_intersection(position, distance);",
            1,
        )
        .replacen(
            "return center; // XRack particle depth contact",
            "return emitter_motion(emitter,center,velocity,age).center;",
            1,
        )
        .replacen(
            "let source = original; // XRack sprite depth contact",
            "let source = contact_sprite(original);",
            1,
        );
    output.push('\n');
    output.push_str(include_str!("particle_contact.wgsl"));
    output.push_str(include_str!("particle_response.wgsl"));
    output
}

fn display_depth_shader(source: &str, multi: bool) -> String {
    let mut output = source.replacen(
        "return 1.0; // XRack particle intersection fade",
        "return display_coverage(position);",
        1,
    );
    let (depth, samples) = if multi {
        (
            "texture_depth_multisampled_2d",
            "textureNumSamples(display_depth)",
        )
    } else {
        ("texture_depth_2d", "1u")
    };
    output.push('\n');
    output.push_str(
        &include_str!("particle_display.wgsl")
            .replace("DEPTH_TYPE", depth)
            .replace("SAMPLE_COUNT", samples),
    );
    output
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn contact_arcs_rebound_slide_release_and_land_on_lower_support()
-> Result<(), Box<dyn std::error::Error>> {
    use wgpu::util::DeviceExt as _;
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(crate::GpuSelection::from_env()?.select(&instance, None))?;
    let (device, queue) =
        crate::rdg::ComputeModule::test_device(&adapter, wgpu::Features::empty())?;
    let edge = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("End of particle platform"),
        contents: &1.5f32.to_le_bytes(),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let errors = super::ray::native::probe_pair(
        &device,
        &queue,
        concat!(
            include_str!("particle_response.wgsl"),
            r#"
@group(0) @binding(0) var<storage,read> edge:f32;
@group(0) @binding(1) var<storage,read_write> failures:vec2u;
fn contact_plane(p:vec3f) -> vec4f {
    if p.z < -1. { return vec4f(0.); }
    return vec4f(0.,1.,0.,select(0.,1.,p.z > 1. && p.x >= edge));
}
fn sample_arc(t:f32, z:f32, loss:f32, count:f32) -> ContactMotion {
    return contact_motion(vec3f(t,1.1-t*t,z),vec3f(1.,0.,0.),vec3f(0.,-2.,0.),
                          t,vec4f(.1,.5,loss,count));
}
fn wrong(p:ContactMotion, expected:vec4f) -> bool {
    return !all(abs(vec4f(p.center.xy,p.velocity_offset.xy)-expected)<vec4f(.004));
}
@compute @workgroup_size(1)
fn main(){
    // The first hit occurs at one second, the second at two seconds.
    var a=0u;
    var b=0u;
    if wrong(sample_arc(.5,0.,0.,3.),vec4f(.5,.85,0.,0.)) {a |= 1u;}
    if wrong(sample_arc(1.5,0.,0.,3.),vec4f(1.5,.35,0.,3.)) {a |= 2u;}
    if wrong(sample_arc(2.2,0.,0.,3.),vec4f(2.2,.16,0.,4.5)) {a |= 4u;}
    if wrong(sample_arc(2.2,0.,.5,1.),vec4f(1.55,.1,-.75,4.4)) {a |= 8u;}
    if wrong(sample_arc(3.,0.,1.,0.),vec4f(1.,.1,-1.,6.)) {a |= 16u;}
    if wrong(sample_arc(2.,2.,0.,0.),vec4f(2.,-.15,0.,3.)) {b |= 1u;}
    if wrong(sample_arc(2.75,2.,0.,0.),vec4f(2.75,-.9,0.,5.5)) {b |= 2u;}
    if wrong(sample_arc(2.,-2.,0.,3.),vec4f(2.,-2.9,0.,0.)) {b |= 4u;}
    // No attachment for launches behind the surface, even moving further down.
    if wrong(contact_motion(vec3f(0.,-2.,0.),vec3f(0.),vec3f(0.,-2.,0.),1.,
           vec4f(.1,.5,0.,3.)),vec4f(0.,-2.,0.,0.)) {b |= 8u;}
    // A tangent launch has no linear normal velocity. The first impact
    // is at t=0 even when the quadratic has a zero discriminant.
    let rest=vec4f(.125,.5,0.,3.);
    if wrong(contact_motion(vec3f(1.,-.875,0.),vec3f(1.,0.,0.),vec3f(0.,-2.,0.),1.,rest),
             vec4f(1.,.125,0.,2.)) {b |= 16u;}
    if wrong(contact_motion(vec3f(2.,-3.875,2.),vec3f(1.,0.,0.),vec3f(0.,-2.,0.),2.,rest),
             vec4f(2.,-.125,0.,3.)) {b |= 32u;}
    // A particle moving away from the same surface must be free to leave.
    if wrong(contact_motion(vec3f(0.,.375,0.),vec3f(0.,1.,0.),vec3f(0.,-2.,0.),.5,rest),
             vec4f(0.,.375,0.,0.)) {b |= 64u;}
    failures=vec2u(a,b);
}
"#
        ),
        wgpu::BindGroupEntry {
            binding: 0,
            resource: edge.as_entire_binding(),
        },
        1,
    )?;
    assert_eq!(errors, [0, 0], "contact and finite-platform result masks");
    Ok(())
}

#[test]
fn contact_particles_validate_without_changing_the_depth_buffer_contract() {
    use wgpu::naga::{front::wgsl, valid};
    for (tracked, oriented, sorted) in [(false, false, false), (true, true, true)] {
        let source =
            intersection_shader(&particles_shader(tracked, oriented, sorted, false, false));
        let module = wgsl::parse_str(&source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
        valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::all())
            .validate(&module)
            .unwrap();
        let stride = module.types.iter().find_map(|(_, ty)| match &ty.inner {
            wgpu::naga::TypeInner::Struct { span, .. } if ty.name.as_deref() == Some("Emitter") => {
                Some(*span as usize)
            }
            _ => None,
        });
        assert_eq!(stride, Some(EMITTER_BYTES));
    }
}

#[test]
fn display_sprites_validate_for_single_and_multisample_depth() {
    use wgpu::naga::{front::wgsl, valid};
    for multi in [false, true] {
        let source =
            display_depth_shader(&particles_shader(false, false, false, false, false), multi);
        let module = wgsl::parse_str(&source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
        valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::all())
            .validate(&module)
            .unwrap();
        let stages: Vec<_> = module
            .global_variables
            .iter()
            .filter_map(|(_, v)| v.binding.as_ref())
            .filter(|v| v.group == 1)
            .map(|v| v.binding)
            .collect();
        assert_eq!(stages, [0, 1]);
    }
}

pub(super) struct ParticleDepth {
    pixels: wgpu::Buffer,
    projection: wgpu::Buffer,
}

impl ParticleDepth {
    pub fn parameters(
        camera: SceneCamera,
        [width, height]: [u32; 2],
        clear: f32,
    ) -> Option<[[f32; 4]; 3]> {
        let inverse = camera.inverse_clip_rows()?;
        let row = camera.depth_row();
        let linear_depth: [f32; 4] = std::array::from_fn(|column| {
            (0..4)
                .map(|index| f64::from(row[index]) * f64::from(inverse[index][column]))
                .sum::<f64>() as f32
        });
        if !linear_depth.iter().all(|value| value.is_finite()) {
            return None;
        }
        Some([
            linear_depth,
            inverse[3],
            [
                width as f32,
                clear,
                (width as f32).recip(),
                (height as f32).recip(),
            ],
        ])
    }

    pub fn new(device: &wgpu::Device, pixels: wgpu::Buffer, parameters: [[f32; 4]; 3]) -> Self {
        let mut bytes = Vec::with_capacity(size_of_val(&parameters));
        append_floats(&mut bytes, parameters.into_iter().flatten());
        let projection = buffer(
            device,
            "XRack particle depth projection",
            &bytes,
            wgpu::BufferUsages::UNIFORM,
        );
        Self { pixels, projection }
    }
}

fn vertex_entry(
    mesh: bool,
    spatial: bool,
    tinted: bool,
    affected: bool,
    trail: bool,
) -> &'static str {
    const ENTRIES: [[&str; 4]; 3] = [
        [
            "vertex_sprite",
            "vertex_tinted",
            "vertex_affected",
            "vertex_affected_tinted",
        ],
        [
            "vertex_spatial",
            "vertex_spatial_tinted",
            "vertex_spatial_affected",
            "vertex_spatial_affected_tinted",
        ],
        [
            "vertex_mesh",
            "vertex_mesh_tinted",
            "vertex_mesh_affected",
            "vertex_mesh_affected_tinted",
        ],
    ];
    const TRAILS: [[&str; 4]; 3] = [
        [
            "vertex_trail",
            "vertex_trail_tinted",
            "vertex_trail_affected",
            "vertex_trail_affected_tinted",
        ],
        [
            "vertex_spatial_trail",
            "vertex_spatial_trail_tinted",
            "vertex_spatial_trail_affected",
            "vertex_spatial_trail_affected_tinted",
        ],
        [
            "vertex_mesh_trail",
            "vertex_mesh_trail_tinted",
            "vertex_mesh_trail_affected",
            "vertex_mesh_trail_affected_tinted",
        ],
    ];
    let geometry = if mesh { 2 } else { usize::from(spatial) };
    let entries = if trail { &TRAILS } else { &ENTRIES };
    entries[geometry][2 * usize::from(affected) + usize::from(tinted)]
}

pub(super) const PARTICLE_INPUTS: [&str; 4] = [
    "particle-emitters",
    "particle-affectors",
    "particle-time",
    "particle-budget",
];

pub(super) fn particle_budget(node: &Node) -> u32 {
    node.field(xrack_runtime::fields::scene_view_3d::PARTICLE_BUDGET)
        .unwrap_or(i64::from(MAX_PARTICLES))
        .clamp(0, i64::from(MAX_PARTICLES)) as u32
}

pub(super) fn has_active_emitters(node: &Node) -> bool {
    matches!(
        node.field(xrack_runtime::fields::scene_view_3d::PARTICLE_EMITTERS),
        Some(emitters) if emitters.iter().any(|emitter| emitter.max_particles != 0)
    ) && particle_budget(node) != 0
}

/// Standalone sprites have their own instance stream. A mesh particle,
/// a hierarchy-scoped emitter, or an affector can inspect live scene data.
pub(super) fn needs_live_geometry(node: &Node) -> bool {
    if particle_budget(node) == 0 {
        return false;
    }
    let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
        node.properties.get("particle-emitters")
    else {
        return false;
    };
    if !emitters.iter().any(|emitter| emitter.max_particles != 0) {
        return false;
    }
    emitters
        .iter()
        .any(|e| e.node_rank() != 0 || e.model.is_some() || !e.follow_emitter.is_empty())
        || matches!(node.properties.get("particle-affectors"),Some(xrack_runtime::PropertyRef::SceneParticleAffectors(a)) if !a.is_empty())
}

pub(super) struct FollowSources<'a> {
    emitters: &'a [ParticleEmitter],
    ids: Option<HashMap<&'a str, Option<&'a ParticleEmitter>>>,
}

impl<'a> FollowSources<'a> {
    pub(super) fn new(emitters: &'a [ParticleEmitter]) -> Self {
        let ids = (emitters.len() > MAX_PARTICLE_EMITTERS
            && emitters
                .iter()
                .any(|emitter| !emitter.follow_emitter.is_empty()))
        .then(|| {
            let mut ids = HashMap::new();
            for emitter in emitters
                .iter()
                .filter(|emitter| !emitter.emitter_id.is_empty())
            {
                ids.entry(emitter.emitter_id.as_ref())
                    .and_modify(|source| *source = None)
                    .or_insert(Some(emitter));
            }
            ids
        });
        Self { emitters, ids }
    }

    pub(super) fn source(&self, emitter: &ParticleEmitter) -> Option<&'a ParticleEmitter> {
        if let Some(ids) = &self.ids {
            ids.get(emitter.follow_emitter.as_ref())
                .copied()
                .flatten()
                .filter(|source| source.follow_emitter.is_empty())
        } else {
            emitter.follow_source(self.emitters)
        }
    }
}

pub(super) struct ParticleDraw<'a> {
    pub candidates: u32,
    emitters: Vec<(DrawEmitter<'a>, ParticleSample, Option<usize>)>,
    followers: Vec<(&'a ParticleEmitter, ParticleFollowPlan, bool)>,
    affectors: &'a [ParticleAffector],
    node: &'a Node,
}

enum DrawEmitter<'a> {
    Source(&'a ParticleEmitter),
    Override(Box<ParticleEmitter>),
}

impl Deref for DrawEmitter<'_> {
    type Target = ParticleEmitter;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Source(emitter) => emitter,
            Self::Override(emitter) => emitter,
        }
    }
}

impl<'a> ParticleDraw<'a> {
    pub fn sample(
        node: &'a Node,
        camera: &SceneCamera,
        geometry: Option<&SceneGeometry>,
    ) -> Option<Self> {
        Self::sample_filtered(
            node,
            camera,
            geometry,
            CaptureRenderables::All,
            true,
            &mut [],
        )
    }

    pub fn sample_viewport(
        node: &'a Node,
        camera: &SceneCamera,
        geometry: Option<&SceneGeometry>,
        work: &mut [ViewportParticleEmitterStats],
    ) -> Option<Self> {
        Self::sample_filtered(node, camera, geometry, CaptureRenderables::All, false, work)
    }

    fn sample_filtered(
        node: &'a Node,
        camera: &SceneCamera,
        geometry: Option<&SceneGeometry>,
        renderables: CaptureRenderables,
        reflection: bool,
        work: &mut [ViewportParticleEmitterStats],
    ) -> Option<Self> {
        let budget = particle_budget(node);
        if budget == 0 || !renderables.includes_3d() {
            return None;
        }
        let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
            node.properties.get("particle-emitters")
        else {
            return None;
        };
        let viewport_time = node.number("particle-time").unwrap_or(0.0);
        let mut active = Vec::new();
        let mut followers = Vec::new();
        let mut remaining = budget;
        let mut admitted = 0;
        let sources = FollowSources::new(emitters);
        for (index, emitter) in emitters.iter().enumerate() {
            if !emitter.has_output()
                || !emitter.visible_in(geometry)
                || emitter.layers & camera.layer_mask() == 0
                || reflection && !emitter.casts_reflections
            {
                continue;
            }
            let time = emitter.time_in_viewport(viewport_time);
            let follow = if emitter.follow_emitter.is_empty() {
                None
            } else {
                let Some(source) = sources
                    .source(emitter)
                    .filter(|source| source.visible_in(geometry))
                else {
                    continue;
                };
                Some((
                    source,
                    emitter.plan_follow(source, time, remaining),
                    emitter.follows_surface(),
                ))
            };
            let follows = follow.as_ref().map(|_| followers.len());
            let samples = follow
                .as_ref()
                .into_iter()
                .flat_map(|(_, plan, _)| {
                    plan.groups
                        .iter()
                        .flat_map(|group| group.jobs.iter().map(|job| job.child))
                })
                .chain(emitter.samples(time, remaining * u32::from(follows.is_none())));
            let before = remaining;
            for sample in samples {
                if renderables != CaptureRenderables::All
                    && !emitter.model.as_ref().map_or_else(
                        || renderables.includes(true),
                        |model| {
                            let fading = model_fading(emitter, &sample);
                            model.meshes.iter().any(|mesh| {
                                renderables.includes(false)
                                    && !fading
                                    && (mesh.has_opaque_parts()
                                        || mesh.has_depth_writing_transmission())
                                    || renderables.includes(true)
                                        && (fading || !mesh.blended_parts().is_empty())
                            })
                        },
                    )
                {
                    continue;
                }
                remaining -= sample.count;
                active.push((DrawEmitter::Source(emitter), sample, follows));
            }
            if let Some(record) = work.get_mut(index) {
                record.candidates = before - remaining;
            }
            if remaining < before {
                admitted += 1;
                if let Some(follow) = follow {
                    followers.push(follow);
                }
            }
            if remaining == 0 || admitted == MAX_PARTICLE_EMITTERS {
                break;
            }
        }
        let affectors = match node.properties.get("particle-affectors") {
            Some(xrack_runtime::PropertyRef::SceneParticleAffectors(affectors)) => {
                affectors.as_ref()
            }
            _ => &[],
        };
        (!active.is_empty()).then_some(Self {
            candidates: budget - remaining,
            emitters: active,
            followers,
            affectors,
            node,
        })
    }

    pub fn sample_with_capture_material(
        node: &'a Node,
        camera: &SceneCamera,
        geometry: Option<&SceneGeometry>,
        filter: CaptureRenderables,
        material: Option<&Arc<CaptureMaterial>>,
    ) -> Option<Self> {
        let mut draw = Self::sample_filtered(node, camera, geometry, filter, false, &mut [])?;
        if let Some(material) = material {
            draw.emitters.retain_mut(|(emitter, sample, _)| {
                let Some(model) = &emitter.model else {
                    return true;
                };
                let filter = if model_fading(emitter, sample) {
                    if !filter.includes(true) {
                        return false;
                    }
                    CaptureRenderables::All
                } else {
                    filter
                };
                let meshes: Arc<[_]> = model
                    .meshes
                    .iter()
                    .filter_map(|mesh| material.project(mesh, filter))
                    .collect();
                if meshes.is_empty() {
                    return false;
                }
                let mut projected = (**emitter).clone();
                if let Some(model) = &mut projected.model {
                    model.meshes = meshes;
                }
                *emitter = DrawEmitter::Override(Box::new(projected));
                true
            });
        }
        (!draw.emitters.is_empty()).then_some(draw)
    }

    /// Soft intersections, mesh particles and specialized blend equations
    /// require the original scene attachments and ordering.
    pub fn can_overlay(&self) -> bool {
        self.emitters.iter().all(|(e, _, _)| {
            e.model.is_none()
                && e.depth_fade_distance == 0.
                && e.depth_collision_radius == 0.
                && e.blend == ParticleBlend::SourceOver
        })
    }

    pub fn has_source_over(&self) -> bool {
        self.emitters.iter().any(|(emitter, _, _)| {
            emitter.model.is_none() && emitter.blend == ParticleBlend::SourceOver
        })
    }

    pub fn has_custom_blend(&self) -> bool {
        self.emitters.iter().any(|(emitter, _, _)| {
            emitter.model.is_none() && emitter.blend != ParticleBlend::SourceOver
        })
    }

    pub fn needs_view(&self, weighted: bool) -> bool {
        self.emitters.iter().any(|(emitter, sample, _)| {
            emitter.model.as_ref().is_none_or(|model| {
                !weighted
                    && emitter.sort == ParticleSortMode::Distance
                    && (model_fading(emitter, sample)
                        || model
                            .meshes
                            .iter()
                            .any(|mesh| !mesh.blended_parts().is_empty()))
            })
        })
    }

    /// Whether a soft sprite is active and whether it uses direct blending.
    pub fn depth_fade(&self, weighted: bool) -> Option<bool> {
        self.emitters
            .iter()
            .filter(|(emitter, _, _)| {
                emitter.model.is_none()
                    && (emitter.depth_fade_distance > 0.0 || emitter.depth_collision_radius > 0.)
            })
            .map(|(emitter, _, _)| !weighted || emitter.blend != ParticleBlend::SourceOver)
            .reduce(|direct, next| direct || next)
    }

    pub fn model_meshes(&self) -> impl Iterator<Item = &Mesh3D> {
        self.emitters
            .iter()
            .filter_map(|(emitter, _, _)| emitter.model.as_ref())
            .flat_map(|model| model.meshes.iter())
    }

    pub fn has_model_transparency(&self) -> bool {
        self.emitters.iter().any(|(emitter, sample, _)| {
            emitter.model.as_ref().is_some_and(|model| {
                model_fading(emitter, sample)
                    || model
                        .meshes
                        .iter()
                        .any(|mesh| !mesh.blended_parts().is_empty())
            })
        })
    }

    pub fn model_meshes_with_fading(&self) -> impl Iterator<Item = (&Mesh3D, bool)> {
        self.emitters
            .iter()
            .filter_map(|(emitter, sample, _)| {
                Some((emitter.model.as_ref()?, model_fading(emitter, sample)))
            })
            .flat_map(|(model, fading)| model.meshes.iter().map(move |mesh| (mesh, fading)))
    }

    pub fn model_transmission(&self, renderables: CaptureRenderables) -> Option<(f32, bool, bool)> {
        self.model_meshes_with_fading()
            .filter_map(|(mesh, fading)| {
                super::instances::mesh_transmission(mesh, renderables, fading)
            })
            .reduce(|a, b| (a.0.max(b.0), a.1 || b.1, a.2 || b.2))
    }
}

fn model_fading(emitter: &ParticleEmitter, sample: &ParticleSample) -> bool {
    let (first, last) = if emitter.reversed { (1, 0) } else { (0, 1) };
    emitter.color.0 as u8 != 255
        || emitter.color_variation[3] > 0.0
        || emitter.color_table.is_some()
        || (emitter.fade_effects[first] == ParticleFadeEffect::Opacity
            && emitter.fade[first] > sample.youngest_age)
        || (emitter.fade_effects[last] == ParticleFadeEffect::Opacity
            && emitter.fade[last] > 0.0
            && sample.oldest_age().next_up() >= emitter.shortest_lifetime() - emitter.fade[last])
}

#[derive(Default)]
struct Material {
    sprite: Option<SpriteBinding>,
    color_table: Option<SpriteBinding>,
    lighting: Option<wgpu::Buffer>,
    blend: ParticleBlend,
    sort: ParticleSortMode,
    mesh: Option<SurfaceBinding>,
    track: Option<wgpu::Buffer>,
    follow: Option<wgpu::Buffer>,
    trail_segments: u32,
    prepare_trail: bool,
    repeat_trail: bool,
    model: Option<Arc<[Mesh3D]>>,
    fading: bool,
    casts_shadow: bool,
}

impl Material {
    fn matches(&self, other: &Self) -> bool {
        let identity =
            |binding: &Option<SpriteBinding>| binding.as_ref().map(|texture| texture.identity);
        self.blend == other.blend
            && self.lighting == other.lighting
            && self.sort == other.sort
            && self.trail_segments == other.trail_segments
            && self.prepare_trail == other.prepare_trail
            && self.repeat_trail == other.repeat_trail
            && self.fading == other.fading
            && self.casts_shadow == other.casts_shadow
            && match (&self.model, &other.model) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
            && self.mesh.as_ref().map(|mesh| mesh.key) == other.mesh.as_ref().map(|mesh| mesh.key)
            && self.track == other.track
            && self.follow == other.follow
            && identity(&self.sprite) == identity(&other.sprite)
            && identity(&self.color_table) == identity(&other.color_table)
    }
}

struct Batch {
    bytes: Vec<u8>,
    motion: Vec<u8>,
    trails: Vec<u8>,
    pose_settings: Vec<u8>,
    material: Material,
    instances: u32,
    slots: usize,
    affected: bool,
    depth_fade: bool,
    collision: bool,
    shadow_bounds: Option<[[f32; 3]; 2]>,
    shadow_ranks: Vec<u16>,
}

impl Batch {
    fn new(material: Material) -> Self {
        Self {
            bytes: Vec::new(),
            motion: Vec::new(),
            trails: Vec::new(),
            pose_settings: Vec::new(),
            material,
            instances: 0,
            slots: 0,
            affected: false,
            depth_fade: false,
            collision: false,
            shadow_bounds: None,
            shadow_ranks: Vec::new(),
        }
    }

    fn push(&mut self, emitter: &ParticleEmitter, sample: ParticleSample, mask: u32) {
        let offset = sample
            .follow_offset
            .map_or(0, |start| start as i32 - self.instances as i32);
        self.instances += sample.count;
        self.affected |= mask != 0;
        self.collision |= emitter.depth_collision_radius > 0.;
        self.depth_fade |= emitter.depth_fade_distance > 0.0 || self.collision;
        if self.material.casts_shadow && !self.shadow_ranks.contains(&emitter.section_rank()) {
            self.shadow_ranks.push(emitter.section_rank());
        }
        let world_oriented = emitter.model.is_none() && !emitter.sprite_billboard;
        if emitter.model.is_some() || world_oriented {
            self.pose_settings.resize(self.slots * POSE_BYTES, 0);
            let shadow = if emitter
                .model
                .as_ref()
                .is_some_and(|model| model.receives_shadow)
            {
                2.0
            } else {
                0.0
            };
            for ([x, y, z], flags) in emitter.rotation.into_iter().zip([0.0, 0.0, shadow, 0.0]) {
                append_floats(&mut self.pose_settings, [x, y, z, flags]);
            }
            append_floats(&mut self.pose_settings, emitter.alignment);
        } else if !self.pose_settings.is_empty() {
            self.pose_settings.resize((self.slots + 1) * POSE_BYTES, 0);
        }
        if let Some(trail) = emitter.trail {
            append_floats(
                &mut self.trails,
                [trail.duration, trail.end_scale, trail.fade, trail.eol_fade],
            );
            let [mode, multiplier] = if self.material.sprite.is_some() {
                [trail.texcoord_mode as u32 as f32, trail.texcoord_multiplier]
            } else {
                [0.0, 1.0]
            };
            append_floats(
                &mut self.trails,
                [trail.length, trail.length_variation, mode, multiplier],
            );
            append_floats(
                &mut self.trails,
                [
                    trail.length_delta_min,
                    trail.scale_multiplier,
                    trail.alpha_retention,
                    0.0,
                ],
            );
        }
        let default_motion = ParticleMotion::default();
        let motion = emitter
            .motion
            .as_ref()
            .or_else(|| sample.birth_frame.map(|_| &default_motion));
        if let Some(motion) = motion {
            self.motion.resize(self.slots * MOTION_BYTES, 0);
            append_floats(&mut self.motion, motion.shape.axes.into_iter().flatten());
            for column in [
                motion.shape.weights,
                motion.axis_speed,
                motion.right_cosine,
                motion.up_variation,
                motion.target,
                motion.target_spread,
            ] {
                append_floats(&mut self.motion, column);
            }
            let mut modes = motion.modes;
            let mut rows = if let Some(clock) = sample.loop_clock {
                modes[3] = 3;
                clock.words()
            } else if self.material.track.is_some() {
                modes[3] = 2;
                sample.birth_clock.map(|clock| [0, 0, 0, clock.to_bits()])
            } else {
                let placement = sample.birth_frame.or(motion.placement);
                modes[3] = u32::from(placement.is_some());
                placement
                    .unwrap_or_default()
                    .map(|row| row.map(f32::to_bits))
            };
            if modes[3] >= 2 {
                // The loop clock uses XY, the linear clock uses W. These Z
                // lanes are free only for tracks, never placement matrices.
                rows[0][2] = emitter.inherit_velocity.to_bits();
                rows[1][2] = emitter.teleport_limit.to_bits();
            }
            for value in modes.into_iter().chain(rows.into_iter().flatten()) {
                self.motion.extend_from_slice(&value.to_ne_bytes());
            }
        } else if !self.motion.is_empty() {
            self.motion.resize((self.slots + 1) * MOTION_BYTES, 0);
        }
        self.slots += 1;
        let bytes = &mut self.bytes;
        let [x, y, z] = if sample.birth_frame.is_some() {
            [0.0; 3]
        } else {
            emitter.position
        };
        append_floats(bytes, [x, y, z, 0.5 * emitter.size[0]]);
        let [x, y, z] = emitter.velocity;
        append_floats(bytes, [x, y, z, 0.5 * emitter.size[1]]);
        let [x, y, z] = emitter.velocity_spread;
        append_floats(bytes, [x, y, z, emitter.lifetime as f32]);
        let [x, y, z] = emitter.gravity;
        append_floats(bytes, [x, y, z, emitter.intensity]);
        let [red, green, blue, opacity] =
            emitter.color.0.to_be_bytes().map(|c| f32::from(c) / 255.0);
        // RGB jitter operates on authored sRGB channels. Unvaried RGB can be
        // converted once while preparing the draw instead of in every vertex.
        let [r, g, b] = if emitter.color_variation[..3]
            .iter()
            .any(|&channel| channel > 0.0)
        {
            [red, green, blue]
        } else {
            linear_rgb(emitter.color).map(|c| c as f32 * emitter.intensity)
        };
        append_floats(bytes, [r, g, b, opacity]);
        let [fade_in, fade_out] = emitter.fade;
        append_floats(
            bytes,
            [sample.interval, sample.youngest_age, fade_in, fade_out],
        );
        let flags = u32::from(world_oriented)
            | (u32::from(emitter.unified_color_variation) << 1)
            | ((emitter.fade_effects[0] as u32) << 2)
            | ((emitter.fade_effects[1] as u32) << 4);
        for value in [
            self.instances,
            sample.latest_id,
            flags
                | (u32::from(sample.continuous) << 6)
                | (u32::from(emitter.reversed) << 7)
                | (u32::from(sample.follow_offset.is_some() && emitter.follows_surface()) << 8)
                | (u32::from(emitter.section_rank()) << 16),
            emitter.seed ^ sample.seed_salt,
        ] {
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
        if let Some((texture, sprite)) = self.material.sprite.as_ref().zip(emitter.sprite.as_ref())
        {
            let [width, height] = texture.size.map(|value| value as f32);
            let frames = sprite.frames as f32;
            let [columns, rows] = sprite.grid.map(|n| n as f32);
            let aspect = (width / columns) / (height / rows);
            append_floats(
                bytes,
                [
                    frames,
                    sprite.duration,
                    sprite.duration_variation,
                    sprite.frame_offset as f32,
                ],
            );
            append_floats(bytes, [columns, rows, sprite.first_frame as f32, aspect]);
            for value in [
                sprite.playback as u32,
                u32::from(sprite.interpolate),
                u32::from(sprite.random_start),
                mask,
            ] {
                bytes.extend_from_slice(&value.to_ne_bytes());
            }
        } else {
            bytes.resize(bytes.len() + 44, 0);
            bytes.extend_from_slice(&mask.to_ne_bytes());
        }
        append_floats(
            bytes,
            [
                emitter.lifetime_variation,
                0.5 * emitter.size_variation,
                emitter
                    .end_size_variation
                    .map_or(-1.0, |variation| 0.5 * variation),
                emitter.depth_bias,
            ],
        );
        let billboard = if emitter.model.is_none() && emitter.sprite_billboard {
            emitter.rotation.map(|angles| angles[2])
        } else {
            [0.0; 4]
        };
        append_floats(bytes, billboard);
        append_floats(bytes, emitter.color_variation);
        let [offset_x, offset_y] = emitter.sprite_offset;
        append_floats(
            bytes,
            [
                emitter.depth_fade_distance,
                offset_x,
                offset_y,
                offset as f32,
            ],
        );
        append_floats(
            bytes,
            [
                emitter.depth_collision_radius,
                emitter.depth_restitution,
                emitter.smoke_density,
                emitter.light_anisotropy,
            ],
        );
        append_floats(
            bytes,
            [
                emitter.depth_friction,
                emitter.depth_bounces as f32,
                0.0,
                0.0,
            ],
        );
    }

    fn upload(mut self, device: &wgpu::Device) -> GpuParticleBatch {
        self.bytes.resize(MAX_PARTICLE_EMITTERS * EMITTER_BYTES, 0);
        GpuParticleBatch {
            uniforms: buffer(
                device,
                "XRack 3D emitter uniforms",
                &self.bytes,
                wgpu::BufferUsages::UNIFORM,
            ),
            motion: (!self.motion.is_empty()).then(|| {
                self.motion.resize(MAX_PARTICLE_EMITTERS * MOTION_BYTES, 0);
                buffer(
                    device,
                    "XRack particle motion uniforms",
                    &self.motion,
                    wgpu::BufferUsages::UNIFORM,
                )
            }),
            trails: (self.material.trail_segments != 0).then(|| {
                self.trails.resize(MAX_PARTICLE_EMITTERS * TRAIL_BYTES, 0);
                let header = u32::from(!self.pose_settings.is_empty() || self.collision);
                for value in [self.material.trail_segments, header, 0, 0] {
                    self.trails.extend_from_slice(&value.to_ne_bytes());
                }
                buffer(
                    device,
                    "XRack particle trails",
                    &self.trails,
                    wgpu::BufferUsages::UNIFORM,
                )
            }),
            pose_settings: (!self.pose_settings.is_empty()).then(|| {
                self.pose_settings
                    .resize(MAX_PARTICLE_EMITTERS * POSE_BYTES, 0);
                buffer(
                    device,
                    "XRack 3D particle orientation",
                    &self.pose_settings,
                    wgpu::BufferUsages::UNIFORM,
                )
            }),
            material: self.material,
            trail_path: None,
            order: None,
            instances: self.instances,
            affected: self.affected,
            depth_fade: self.depth_fade,
            collision: self.collision,
            shadow_bounds: self.shadow_bounds,
            shadow_ranks: self.shadow_ranks,
        }
    }
}

pub(super) struct GpuParticleBatch {
    uniforms: wgpu::Buffer,
    motion: Option<wgpu::Buffer>,
    trails: Option<wgpu::Buffer>,
    pose_settings: Option<wgpu::Buffer>,
    material: Material,
    trail_path: Option<wgpu::Buffer>,
    order: Option<wgpu::Buffer>,
    pub instances: u32,
    affected: bool,
    depth_fade: bool,
    collision: bool,
    shadow_bounds: Option<[[f32; 3]; 2]>,
    shadow_ranks: Vec<u16>,
}

impl GpuParticleBatch {
    fn prepare_trail_path(
        &mut self,
        generator: &mut TrailGenerator,
        (device, encoder): (&wgpu::Device, &mut wgpu::CommandEncoder),
        slot: &mut usize,
        affectors: Option<&AffectorBindings>,
    ) {
        let Some(settings) = self.trails.as_ref().filter(|_| self.material.prepare_trail) else {
            return;
        };
        self.trail_path = generator.prepare(
            device,
            encoder,
            *slot,
            TrailInputs {
                emitters: &self.uniforms,
                settings,
                motion: self.motion.as_ref(),
                surface: self.material.mesh.as_ref().map(|surface| &surface.buffer),
                track: self.material.track.as_ref(),
                follow: self.material.follow.as_ref(),
                affectors: affectors.filter(|_| self.affected),
                instances: self.instances,
                segments: self.material.trail_segments,
                needs_velocity: self.pose_settings.is_some() || self.collision,
            },
        );
        *slot += usize::from(self.trail_path.is_some());
    }

    fn prepare_order(
        &mut self,
        sorter: &mut ParticleSorter,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        slot: &mut usize,
        view: Option<&wgpu::Buffer>,
        affectors: Option<&AffectorBindings>,
    ) {
        self.order = sorter.order(
            device,
            encoder,
            *slot,
            SortInputs {
                mode: self.material.sort,
                emitters: &self.uniforms,
                view,
                motion: self.motion.as_ref(),
                surface: self.material.mesh.as_ref().map(|surface| &surface.buffer),
                track: self.material.track.as_ref(),
                follow: self.material.follow.as_ref(),
                affectors: affectors.filter(|_| self.affected),
                count: self.instances,
                model: self.material.model.is_some(),
            },
        );
        *slot += usize::from(self.order.is_some());
    }

    pub fn trail_segments(&self) -> u64 {
        u64::from(self.instances) * u64::from(self.material.trail_segments)
    }
}

#[derive(Default)]
pub(super) struct ParticleBatches {
    pub direct: Vec<GpuParticleBatch>,
    pub weighted: Vec<GpuParticleBatch>,
    pub affectors: Option<AffectorBindings>,
    pub models: Vec<ModelParticleBatch>,
    order_slots: usize,
}

pub(super) struct ModelParticleBatch {
    pub meshes: Arc<[Mesh3D]>,
    pub fading: bool,
    pub instances: wgpu::Buffer,
    pub count: u32,
    pub shadow_bounds: Option<[[f32; 3]; 2]>,
    pub shadow_ranks: Vec<u16>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Composite {
    Direct(ParticleBlend),
    Weighted,
}

impl Composite {
    fn blend_state(self) -> wgpu::BlendState {
        use wgpu::BlendFactor::{Dst, One, OneMinusSrc, OneMinusSrcAlpha, Zero};
        let (src_factor, dst_factor) = match self {
            Self::Direct(ParticleBlend::Additive) => (One, One),
            Self::Direct(ParticleBlend::Screen) => (One, OneMinusSrc),
            Self::Direct(ParticleBlend::Multiply) => (Dst, OneMinusSrcAlpha),
            _ => return wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        };
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor,
                dst_factor,
                operation: wgpu::BlendOperation::Add,
            },
            // A multiply filter only modifies existing scene color. Emissive
            // sprites also need coverage when the scene is composed over 2D.
            alpha: if matches!(self, Self::Direct(ParticleBlend::Multiply)) {
                wgpu::BlendComponent {
                    src_factor: Zero,
                    dst_factor: One,
                    operation: wgpu::BlendOperation::Add,
                }
            } else {
                wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING.alpha
            },
        }
    }

    fn fragment(self, textured: bool, trail: bool) -> &'static str {
        if trail {
            return match (self, textured) {
                (Self::Weighted, false) => "fragment_trail_weighted",
                (Self::Weighted, true) => "fragment_trail_texture_weighted",
                (Self::Direct(ParticleBlend::Screen | ParticleBlend::Multiply), false) => {
                    "fragment_trail_bounded"
                }
                (Self::Direct(ParticleBlend::Screen | ParticleBlend::Multiply), true) => {
                    "fragment_trail_texture_bounded"
                }
                (Self::Direct(_), false) => "fragment_trail",
                (Self::Direct(_), true) => "fragment_trail_texture",
            };
        }
        match (self, textured) {
            (Self::Weighted, false) => "fragment_weighted",
            (Self::Weighted, true) => "fragment_texture_weighted",
            (Self::Direct(ParticleBlend::Screen | ParticleBlend::Multiply), false) => {
                "fragment_bounded"
            }
            (Self::Direct(ParticleBlend::Screen | ParticleBlend::Multiply), true) => {
                "fragment_texture_bounded"
            }
            (Self::Direct(_), false) => "fragment_sprite",
            (Self::Direct(_), true) => "fragment_texture",
        }
    }
}

// Only touched combinations allocate a shader. A dense 4×3×32×8 table
// creates several large array temporaries during debug Wasm initialization.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ParticleShaderKey {
    follows: bool,
    mesh_targets: bool,
    prepared: bool,
    repeats: bool,
    tracked: bool,
    oriented: bool,
    sorted: bool,
    soft: bool,
    lit: bool,
    output: usize,
}

type ParticlePipelineKey = (
    [bool; 22],
    SampleCount,
    Composite,
    CapturePipelineState,
    super::wireframe::RasterMode,
    Option<wgpu::TextureFormat>,
    wgpu::TextureFormat,
);

#[derive(Default)]
pub(super) struct ParticlePipelines {
    shaders: HashMap<ParticleShaderKey, wgpu::ShaderModule>,
    variants: HashMap<ParticlePipelineKey, wgpu::RenderPipeline>,
    sampler: Option<wgpu::Sampler>,
    repeat_sampler: Option<wgpu::Sampler>,
    textures: SpriteTextures,
    mesh_surfaces: MeshSurfaceBuffers,
    tracks: EmissionTrackBuffers,
    affectors: AffectorBuffers,
    model_instances: ModelInstanceGenerator,
    sprite_lights: LightBuffers,
    trail_paths: TrailGenerator,
    follower_origins: FollowGenerator,
    sorter: ParticleSorter,
    views: VecDeque<(Vec<u8>, wgpu::Buffer)>,
    view_uploads: u64,
}

impl ParticlePipelines {
    pub fn view(
        &mut self,
        device: &wgpu::Device,
        camera: SceneCamera,
        weight_scale: f32,
    ) -> wgpu::Buffer {
        let mut header = Vec::with_capacity(VIEW_BYTES);
        append_floats(&mut header, camera.clip_rows().into_iter().flatten());
        append_floats(&mut header, camera.depth_row());
        let [sx, sy, _, _] = camera.clip_lens();
        append_floats(
            &mut header,
            [
                sx,
                sy,
                weight_scale,
                f32::from(u8::from(camera.has_custom_projection())),
            ],
        );
        let lateral = camera.custom_view_clip_rows().map(|rows| {
            [0, 1].map(|axis| [rows[0][axis], rows[1][axis], rows[2][axis], rows[3][axis]])
        });
        append_floats(
            &mut header,
            lateral.unwrap_or([[0.0; 4]; 2]).into_iter().flatten(),
        );
        append_floats(
            &mut header,
            camera
                .particle_billboard_axes()
                .into_iter()
                .flat_map(|[x, y, z]| [x, y, z, 0.0]),
        );
        super::append_section_planes(&mut header, camera.sections(), |plane| plane);
        let entry = self
            .views
            .iter()
            .position(|(key, _)| *key == header)
            .and_then(|index| self.views.remove(index))
            .unwrap_or_else(|| {
                self.view_uploads += 1;
                let view = buffer(
                    device,
                    "XRack particle view",
                    &header,
                    wgpu::BufferUsages::UNIFORM,
                );
                (header, view)
            });
        let view = entry.1.clone();
        self.views.truncate(VIEW_CACHE_CAPACITY - 1);
        self.views.push_front(entry);
        view
    }

    fn prepare_follow(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        (slot, source, plan, surface_directions): (
            usize,
            &ParticleEmitter,
            &ParticleFollowPlan,
            bool,
        ),
        affectors: &[&ParticleAffector],
    ) -> Option<wgpu::Buffer> {
        let origins =
            self.follower_origins
                .allocate(device, slot, plan.count, surface_directions)?;
        let mesh = match &source.mesh {
            Some(surface) => Some(self.mesh_surfaces.get(device, surface)?),
            None => None,
        };
        let mut trajectory = source.clone();
        trajectory.model = None;
        trajectory.trail = None;
        trajectory.sprite_billboard = true;
        let mask = (1 << affectors.len()) - 1;
        let fields = (!affectors.is_empty()).then(|| {
            self.affectors
                .get(device, encoder, &mut self.mesh_surfaces, affectors)
        });
        let mut groups = plan.groups.as_slice();
        while let Some(first) = groups.first() {
            let tracks_birth = |sample: &ParticleSample| {
                !source.emission_track.is_empty() && sample.birth_frame.is_none()
            };
            let tracked = tracks_birth(&first.source);
            let count = groups
                .iter()
                .take(MAX_PARTICLE_EMITTERS)
                .take_while(|group| tracks_birth(&group.source) == tracked)
                .count();
            let (chunk, next) = groups.split_at(count);
            let mut batch = Batch::new(Material {
                track: if tracked {
                    Some(self.tracks.get(device, &source.emission_track)?)
                } else {
                    None
                },
                ..Default::default()
            });
            let mut jobs = Vec::with_capacity(
                chunk.iter().map(|group| group.jobs.len()).sum::<usize>() * JOB_BYTES as usize,
            );
            for group in chunk {
                let base = batch.instances;
                batch.push(&trajectory, group.source, mask);
                for job in &group.jobs {
                    let child = job.child;
                    let target = child.follow_offset?;
                    for first in (0..child.count).step_by(CHILDREN_PER_JOB as usize) {
                        let count = (child.count - first).min(CHILDREN_PER_JOB);
                        for value in [base + job.source_index, count, target + first, 0] {
                            jobs.extend_from_slice(&value.to_ne_bytes());
                        }
                        let first_age =
                            job.source_age - (child.count - 1 - first) as f32 * job.source_step;
                        append_floats(&mut jobs, [first_age, job.source_step, 0.0, 0.0]);
                    }
                }
            }
            let batch = batch.upload(device);
            if !self.follower_origins.write(
                device,
                encoder,
                &origins,
                FollowInputs {
                    emitters: &batch.uniforms,
                    motion: batch.motion.as_ref(),
                    track: batch.material.track.as_ref(),
                    surface: mesh.as_ref().map(|surface| &surface.buffer),
                    affectors: fields.as_ref(),
                    jobs: &jobs,
                    surface_directions,
                },
            ) {
                return None;
            }
            groups = next;
        }
        Some(origins)
    }

    pub fn prepare(
        &mut self,
        draw: &ParticleDraw<'_>,
        (device, queue, encoder): (&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder),
        (layer_mask, view, geometry): (u64, Option<&wgpu::Buffer>, Option<&SceneGeometry>),
        (weighted, shadows): (bool, bool),
    ) -> ParticleBatches {
        let mut direct: Vec<Batch> = Vec::new();
        let mut oit: Vec<Batch> = Vec::new();
        let mut models: Vec<Batch> = Vec::new();
        let mut prepared_lights = HashMap::new();
        let matches =
            |affector: &ParticleAffector, emitter: &ParticleEmitter, sample: &ParticleSample| {
                affector.matches_emitter(emitter, layer_mask)
                    && affector.position_age[3] <= emitter.maximum_effect_age(sample)
            };
        let follow_layers = |source: &ParticleEmitter| {
            if source.layers & layer_mask != 0 {
                layer_mask
            } else {
                source.layers
            }
        };
        let selected: Vec<_> = draw
            .affectors
            .iter()
            .filter(|affector| affector.visible_in(geometry))
            .filter(|affector| {
                draw.emitters
                    .iter()
                    .any(|(emitter, sample, _)| matches(affector, emitter, sample))
                    || draw.followers.iter().any(|(source, _, _)| {
                        affector.matches_emitter(source, follow_layers(source))
                    })
            })
            .take(MAX_PARTICLE_AFFECTORS)
            .collect();
        let follows: Vec<_> = draw
            .followers
            .iter()
            .enumerate()
            .map(|(slot, (source, plan, surface_directions))| {
                let layers = follow_layers(source);
                let fields: Vec<_> = selected
                    .iter()
                    .copied()
                    .filter(|affector| affector.matches_emitter(source, layers))
                    .collect();
                let origins = self.prepare_follow(
                    device,
                    encoder,
                    (slot, source, plan, *surface_directions),
                    &fields,
                );
                let bounds = if origins.is_some()
                    && shadows
                    && draw.emitters.iter().any(|(emitter, _, index)| {
                        *index == Some(slot)
                            && emitter
                                .model
                                .as_ref()
                                .is_some_and(|model| model.casts_shadow)
                    }) {
                    source.follow_origin_bounds(plan, fields.iter().copied())
                } else {
                    None
                };
                (origins, bounds)
            })
            .collect();
        for (emitter, sample, follower) in &draw.emitters {
            let emitter = emitter.deref();
            let sample = *sample;
            let (follow, origin) = if let Some(index) = follower {
                let (Some(buffer), bounds) = &follows[*index] else {
                    continue;
                };
                (Some(buffer.clone()), *bounds)
            } else {
                (None, None)
            };
            let mesh = if let Some(surface) = &emitter.mesh {
                let Some(binding) = self.mesh_surfaces.get(device, surface) else {
                    continue;
                };
                Some(binding)
            } else {
                None
            };
            let sprite = emitter
                .sprite
                .as_ref()
                .filter(|_| emitter.model.is_none())
                .and_then(|sprite| self.textures.get(device, queue, &sprite.image));
            let prepare_trail = emitter.trail.is_some_and(|trail| {
                trail.length >= 0.0
                    || trail.length_delta_min > 0.0
                    || sprite.is_some()
                        && (trail.texcoord_mode != TrailTexcoordMode::Stretch
                            || trail.texcoord_multiplier != 1.0)
            });
            let repeat_trail = sprite.is_some()
                && emitter.trail.is_some_and(|trail| {
                    matches!(
                        trail.texcoord_mode,
                        TrailTexcoordMode::Absolute | TrailTexcoordMode::Relative
                    ) || trail.texcoord_multiplier != 1.0
                });
            let color_table = emitter
                .color_table
                .as_ref()
                .and_then(|image| self.textures.get(device, queue, image));
            let lighting = emitter.lights.as_ref().map(|lights| {
                let layers = emitter.layers & layer_mask;
                let node_rank = emitter.node_rank();
                let directional_phase = emitter.light_anisotropy != 0.;
                prepared_lights
                    .entry((Arc::as_ptr(lights), layers, node_rank, directional_phase))
                    .or_insert_with(|| {
                        self.sprite_lights.get(
                            device,
                            LightSet::for_particles(
                                draw.node,
                                lights,
                                geometry,
                                layers,
                                node_rank,
                                directional_phase,
                            ),
                            [0; MAX_SCENE_LIGHTS],
                        )
                    })
                    .clone()
            });
            let track = if emitter.emission_track.is_empty() || sample.birth_frame.is_some() {
                None
            } else {
                if device.limits().max_storage_buffers_per_shader_stage
                    < 1 + u32::from(mesh.is_some()) + u32::from(follow.is_some())
                {
                    continue;
                }
                let Some(keys) = self.tracks.get(device, &emitter.emission_track) else {
                    continue;
                };
                Some(keys)
            };
            let accumulation =
                weighted && emitter.model.is_none() && emitter.blend == ParticleBlend::SourceOver;
            let fading = emitter.model.is_some() && model_fading(emitter, &sample);
            let sort = if accumulation
                || emitter.model.as_ref().is_some_and(|model| {
                    weighted
                        || (!fading
                            && model
                                .meshes
                                .iter()
                                .all(|mesh| mesh.blended_parts().is_empty()))
                }) {
                ParticleSortMode::None
            } else {
                emitter.sort
            };
            let material = Material {
                sprite,
                track,
                follow,
                color_table,
                lighting,
                blend: emitter.blend,
                sort,
                mesh,
                trail_segments: emitter.trail.map_or(0, |trail| trail.segments),
                prepare_trail,
                repeat_trail,
                model: emitter.model.as_ref().map(|model| model.meshes.clone()),
                fading,
                casts_shadow: shadows
                    && emitter
                        .model
                        .as_ref()
                        .is_some_and(|model| model.casts_shadow),
            };
            let batches = if emitter.model.is_some() {
                &mut models
            } else if accumulation {
                &mut oit
            } else {
                &mut direct
            };
            // Ordinary blending retains emitter order. Weighted blending can
            // combine all emitters with the same texture bindings.
            let index = if accumulation {
                batches.iter().position(|batch| {
                    batch.slots < MAX_PARTICLE_EMITTERS && batch.material.matches(&material)
                })
            } else {
                batches.len().checked_sub(1).filter(|&index| {
                    batches[index].slots < MAX_PARTICLE_EMITTERS
                        && batches[index].material.matches(&material)
                })
            };
            let index = index.unwrap_or_else(|| {
                batches.push(Batch::new(material));
                batches.len() - 1
            });
            let mask = selected
                .iter()
                .enumerate()
                .fold(0, |mask, (index, affector)| {
                    mask | (u32::from(matches(affector, emitter, &sample)) << index)
                });
            let batch = &mut batches[index];
            if batch.material.casts_shadow
                && let Some(bounds) = emitter.shadow_bounds(
                    &sample,
                    origin,
                    selected.iter().enumerate().filter_map(|(index, affector)| {
                        (mask & (1 << index) != 0).then_some(*affector)
                    }),
                )
            {
                batch.shadow_bounds = Some(batch.shadow_bounds.map_or(bounds, |previous| {
                    [
                        std::array::from_fn(|axis| previous[0][axis].min(bounds[0][axis])),
                        std::array::from_fn(|axis| previous[1][axis].max(bounds[1][axis])),
                    ]
                }));
            }
            batch.push(emitter, sample, mask);
        }
        let has_affectors = direct
            .iter()
            .chain(&oit)
            .chain(&models)
            .any(|batch| batch.affected);
        let affectors = has_affectors.then(|| {
            self.affectors
                .get(device, encoder, &mut self.mesh_surfaces, &selected)
        });
        let mut sort_slot = 0;
        let mut computed = Vec::with_capacity(models.len());
        for batch in models {
            let mut batch = batch.upload(device);
            batch.prepare_order(
                &mut self.sorter,
                device,
                encoder,
                &mut sort_slot,
                view,
                affectors.as_ref(),
            );
            let (Some(meshes), Some(settings)) = (batch.material.model, batch.pose_settings) else {
                continue;
            };
            let tint = batch.material.color_table.as_ref().map(|color| {
                (
                    &color.view,
                    particle_sampler(&mut self.sampler, device, false),
                )
            });
            let input = ModelInputs {
                emitters: &batch.uniforms,
                motion: batch.motion.as_ref(),
                surface: batch.material.mesh.as_ref().map(|surface| &surface.buffer),
                track: batch.material.track.as_ref(),
                follow: batch.material.follow.as_ref(),
                affectors: affectors.as_ref().filter(|_| batch.affected),
                settings: &settings,
                order: batch.order.as_ref(),
                tint,
                count: batch.instances,
            };
            if let Some(instances) =
                self.model_instances
                    .write(device, encoder, computed.len(), input)
            {
                computed.push(ModelParticleBatch {
                    meshes,
                    fading: batch.material.fading,
                    instances,
                    count: batch.instances,
                    shadow_bounds: batch.shadow_bounds,
                    shadow_ranks: batch.shadow_ranks,
                });
            }
        }
        let mut trail_slot = 0;
        let mut upload = |batch: Batch| {
            let mut batch = batch.upload(device);
            batch.prepare_trail_path(
                &mut self.trail_paths,
                (device, encoder),
                &mut trail_slot,
                affectors.as_ref(),
            );
            batch.prepare_order(
                &mut self.sorter,
                device,
                encoder,
                &mut sort_slot,
                view,
                affectors.as_ref(),
            );
            batch
        };
        ParticleBatches {
            direct: direct.into_iter().map(&mut upload).collect(),
            weighted: oit.into_iter().map(upload).collect(),
            affectors,
            models: computed,
            order_slots: sort_slot,
        }
    }

    pub fn reflection_view(
        &mut self,
        (device, encoder): (&wgpu::Device, &mut wgpu::CommandEncoder),
        batches: &mut ParticleBatches,
        camera: SceneCamera,
        weight_scale: f32,
    ) -> Option<wgpu::Buffer> {
        if batches.direct.is_empty() && batches.weighted.is_empty() {
            return None;
        }
        let view = self.view(device, camera, weight_scale);
        // Keep the age orders prepared for this step live until all faces are drawn.
        let mut slot = batches.order_slots;
        for batch in &mut batches.direct {
            if batch.material.sort == ParticleSortMode::Distance {
                batch.prepare_order(
                    &mut self.sorter,
                    device,
                    encoder,
                    &mut slot,
                    Some(&view),
                    batches.affectors.as_ref(),
                );
            }
        }
        Some(view)
    }

    pub fn sort_dispatches(&self) -> u64 {
        self.sorter.dispatches
    }

    pub fn view_uploads(&self) -> u64 {
        self.view_uploads
    }

    pub fn texture_uploads(&self) -> u64 {
        self.textures.uploads
    }

    pub fn trail_work(&self) -> (u64, u64) {
        (self.trail_paths.dispatches, self.trail_paths.allocations)
    }

    pub fn lighting_uploads(&self) -> u64 {
        self.sprite_lights.uploads
    }

    pub fn mesh_uploads(&self) -> u64 {
        self.mesh_surfaces.uploads
    }

    pub fn track_uploads(&self) -> u64 {
        self.tracks.uploads
    }

    pub fn affector_uploads(&self) -> u64 {
        self.affectors.uploads
    }

    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        pass: &mut RecordedRenderPass<'_>,
        batches: &[GpuParticleBatch],
        output: ColorOutput,
        (weighted, linked): (
            bool,
            Option<(
                &super::linked_transparency::LinkedFrame<'_>,
                &wgpu::TextureView,
            )>,
        ),
        (view, affectors, scene_depth, section, display): (
            &wgpu::Buffer,
            Option<&AffectorBindings>,
            Option<&ParticleDepth>,
            bool,
            Option<&DisplayDepth<'_>>,
        ),
    ) {
        if batches.is_empty() {
            return;
        }
        let wireframe = output.raster == super::wireframe::RasterMode::ShaderLine;
        let linked_samples = linked.map(|_| {
            super::linked_transparency::LinkedSamples::from_multisampling(output.multisampling())
        });
        let display_msaa = display.is_some_and(|depth| depth.source.multisampled);
        let shader_slot = if display.is_some() {
            debug_assert!(!wireframe && linked.is_none() && !weighted && scene_depth.is_none());
            6 + usize::from(display_msaa)
        } else {
            usize::from(wireframe) + linked_samples.map_or(0, |samples| 2 + 2 * samples.slot())
        };
        for batch in batches {
            let prepared = batch.trail_path.is_some();
            let repeat = prepared && batch.material.repeat_trail;
            let follow = batch.material.follow.as_ref().filter(|_| !prepared);
            let affectors = affectors.filter(|_| !prepared && batch.affected);
            let mesh_targets = AffectorBindings::has_mesh(affectors);
            let tracked = !prepared && batch.material.track.is_some();
            let oriented = batch.pose_settings.is_some();
            let sorted = batch.order.is_some();
            let soft = scene_depth.filter(|_| batch.depth_fade);
            let lighting = batch.material.lighting.as_ref();
            let key = ParticleShaderKey {
                follows: follow.is_some(),
                mesh_targets,
                prepared,
                repeats: repeat,
                tracked,
                oriented,
                sorted,
                soft: soft.is_some(),
                lit: lighting.is_some(),
                output: shader_slot,
            };
            let shader = self.shaders.entry(key).or_insert_with(|| {
                let source = particles_shader(tracked, oriented, sorted, follow.is_some(), mesh_targets);
                let source = if prepared {
                    let mut path = source.into_owned();
                    if repeat {
                        path = path.replacen("const REPEAT_RIBBON: bool = false;", "const REPEAT_RIBBON: bool = true;", 1);
                    }
                    path.push('\n');
                    path.push_str(&include_str!("particle_trail_render.wgsl")
                        .replace("XRACK_TRAIL_BINDING", &PARTICLE_TRAIL_BINDING.to_string())
                        .replace("XRACK_TRAIL_HEADER_ROWS","trails.segment_count.y"));
                    std::borrow::Cow::Owned(path)
                } else {
                    source
                };
                let source = if lighting.is_some() {
                    let mut lit = source.replacen(
                        "return color; // XRack particle lighting",
                        "return color * particle_irradiance(world,phase);",
                        1,
                    );
                    lit.push('\n');
                    lit.push_str(include_str!("light_eval.wgsl"));
                    lit.push_str(&format!("\n@group(0) @binding({PARTICLE_LIGHT_BINDING}) var<uniform> lighting: Lighting;\n"));
                    lit.push_str(
                        r#"
fn particle_irradiance(world: vec3<f32>,phase:f32) -> vec3<f32> {
    var irradiance = lighting.ambient.rgb;
    let cluster_bits = cluster_mask(world, u32(lighting.settings.x));
    for (var index = next_light(cluster_bits, 0u, u32(lighting.settings.x)); index < u32(lighting.settings.x); index = next_light(cluster_bits, index + 1u, u32(lighting.settings.x))) {
        let light = incident_light(lighting.lights[index],world);
        var weight=1.;
        if phase!=0. {
            // Henyey-Greenstein phase relative to isotropic scattering.
            let cosine=clamp(dot(light.axis,view.view_depth.xyz),-1.,1.);
            let d=max(.0001,1.+phase*phase-2.*phase*cosine);
            weight=(1.-phase*phase)/(d*sqrt(d));
        }
        irradiance += light.radiance*weight;
    }
    return min(irradiance, vec3<f32>(1000000.0));
}
"#,
                    );
                    std::borrow::Cow::Owned(lit)
                } else {
                    source
                };
                let source = if display.is_some() {
                    std::borrow::Cow::Owned(display_depth_shader(&source,display_msaa))
                } else if soft.is_some() {
                    std::borrow::Cow::Owned(intersection_shader(&source))
                } else {
                    source
                };
                let source = if wireframe {
                    std::borrow::Cow::Owned(super::wireframe::particles(&source))
                } else {
                    source
                };
                let source = if let Some(samples) = linked_samples {
                    std::borrow::Cow::Owned(super::linked_transparency::capture_shader(
                        &source, samples,
                    ))
                } else {
                    source
                };
                device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("XRack 3D sprites"),
                    source: crate::rdg::shader_values::source(device, wgpu::ShaderSource::Wgsl(source)),
                })
            });
            let textured = batch.material.sprite.is_some();
            let tinted = batch.material.color_table.is_some();
            let spatial = !prepared && batch.motion.is_some();
            let mesh = !prepared && batch.material.mesh.is_some();
            let trail = batch.trails.is_some();
            let composite = if weighted {
                Composite::Weighted
            } else {
                Composite::Direct(if output.pipeline_state.blend.is_some() {
                    ParticleBlend::SourceOver
                } else {
                    batch.material.blend
                })
            };
            let key = (
                [
                    textured,
                    tinted,
                    spatial,
                    mesh,
                    affectors.is_some(),
                    trail,
                    output.hdr && !weighted,
                    output.stenciled(),
                    output.reverse_depth,
                    linked.is_some(),
                    tracked,
                    oriented,
                    sorted,
                    soft.is_some(),
                    lighting.is_some(),
                    prepared,
                    repeat,
                    follow.is_some(),
                    mesh_targets,
                    section,
                    display.is_some(),
                    display_msaa,
                ],
                output.sample_count,
                composite,
                super::pipeline::fixed_state(output.pipeline_state),
                output.raster,
                if weighted {
                    None
                } else {
                    output.format_override
                },
                output.depth_format(),
            );
            let pipeline = self.variants.entry(key).or_insert_with(|| {
                let fragment_constants = [
                    ("PARTICLE_SECTION", f64::from(section)),
                    ("XR_LINKED_REVERSE_DEPTH", f64::from(output.reverse_depth)),
                ];
                let ordinary = [Some(wgpu::ColorTargetState {
                    format: output.format(),
                    blend: output.pipeline_state.blend.map_or_else(
                        || Some(composite.blend_state()),
                        super::pipeline::override_blend,
                    ),
                    write_mask: super::pipeline::color_writes(output.pipeline_state),
                })];
                device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("XRack 3D particle sprites"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: shader,
                        entry_point: Some(if prepared {
                            if tinted {
                                "vertex_prepared_trail_tinted"
                            } else {
                                "vertex_prepared_trail"
                            }
                        } else {
                            vertex_entry(mesh, spatial, tinted, affectors.is_some(), trail)
                        }),
                        compilation_options: wgpu::PipelineCompilationOptions {
                            constants: &[
                                ("TEXTURED", f64::from(textured)),
                                ("PARTICLE_SECTION", f64::from(section)),
                            ],
                            ..Default::default()
                        },
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: shader,
                        entry_point: Some(composite.fragment(textured, trail)),
                        compilation_options: wgpu::PipelineCompilationOptions {
                            constants: &fragment_constants[..1 + usize::from(linked.is_some())],
                            ..Default::default()
                        },
                        targets: if weighted {
                            &super::pipeline::WEIGHTED_TARGETS
                        } else {
                            &ordinary
                        },
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleStrip,
                        polygon_mode: output.raster.polygon_mode(),
                        cull_mode: output
                            .pipeline_state
                            .cull
                            .and_then(super::pipeline::culled_face),
                        ..Default::default()
                    },
                    depth_stencil: display.is_none().then(|| wgpu::DepthStencilState {
                        format: output.depth_format(),
                        depth_write_enabled: Some(
                            output.pipeline_state.depth_write.unwrap_or(false),
                        ),
                        depth_compare: Some(super::pipeline::depth_compare(
                            output.pipeline_state,
                            wgpu::CompareFunction::Less,
                            output.reverse_depth,
                        )),
                        stencil: super::pipeline::stencil_state(output.pipeline_state),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: output.samples(),
                        ..Default::default()
                    },
                    multiview_mask: None,
                    cache: None,
                })
            });
            let mut entries = Vec::with_capacity(
                5 + usize::from(spatial)
                    + usize::from(mesh)
                    + usize::from(affectors.is_some())
                    + usize::from(trail)
                    + usize::from(tracked)
                    + usize::from(oriented)
                    + usize::from(sorted)
                    + 2 * usize::from(soft.is_some())
                    + usize::from(lighting.is_some())
                    + usize::from(prepared),
            );
            entries.extend([
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: batch.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: VIEW_BINDING,
                    resource: view.as_entire_binding(),
                },
            ]);
            if let Some(motion) = batch.motion.as_ref().filter(|_| spatial) {
                entries.push(wgpu::BindGroupEntry {
                    binding: 4,
                    resource: motion.as_entire_binding(),
                });
            }
            if let Some(mesh) = batch.material.mesh.as_ref().filter(|_| mesh) {
                entries.push(wgpu::BindGroupEntry {
                    binding: 5,
                    resource: mesh.buffer.as_entire_binding(),
                });
            }
            if let Some(keys) = batch.material.track.as_ref().filter(|_| tracked) {
                entries.push(wgpu::BindGroupEntry {
                    binding: TRACK_BINDING,
                    resource: keys.as_entire_binding(),
                });
            }
            if let Some(affectors) = affectors {
                entries.extend(affectors.entries());
            }
            if let Some(trails) = &batch.trails {
                entries.push(wgpu::BindGroupEntry {
                    binding: 7,
                    resource: trails.as_entire_binding(),
                });
            }
            if let Some(order) = &batch.order {
                entries.push(wgpu::BindGroupEntry {
                    binding: SORT_BINDING,
                    resource: order.as_entire_binding(),
                });
            }
            if let Some(poses) = &batch.pose_settings {
                entries.push(wgpu::BindGroupEntry {
                    binding: POSE_BINDING,
                    resource: poses.as_entire_binding(),
                });
            }
            if textured || tinted {
                let store = if repeat {
                    &mut self.repeat_sampler
                } else {
                    &mut self.sampler
                };
                let sampler = particle_sampler(store, device, repeat);
                entries.push(wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                });
                if let Some(sprite) = &batch.material.sprite {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&sprite.view),
                    });
                }
                if let Some(color_table) = &batch.material.color_table {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&color_table.view),
                    });
                }
            }
            if let Some((frame, depth)) = linked {
                entries.extend(frame.capture_entries(depth));
            }
            if let Some(depth) = soft {
                entries.extend([
                    wgpu::BindGroupEntry {
                        binding: SCENE_DEPTH_BINDING,
                        resource: depth.pixels.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: DEPTH_PROJECTION_BINDING,
                        resource: depth.projection.as_entire_binding(),
                    },
                ]);
            }
            if let Some(lighting) = lighting {
                entries.push(wgpu::BindGroupEntry {
                    binding: PARTICLE_LIGHT_BINDING,
                    resource: lighting.as_entire_binding(),
                });
            }
            if let Some(follow) = follow {
                entries.push(wgpu::BindGroupEntry {
                    binding: FOLLOW_BINDING,
                    resource: follow.as_entire_binding(),
                });
            }
            if let Some(path) = &batch.trail_path {
                entries.push(wgpu::BindGroupEntry {
                    binding: PARTICLE_TRAIL_BINDING,
                    resource: path.as_entire_binding(),
                });
            }
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("XRack 3D emitter bindings"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            if let Some(depth) = display {
                let visibility = depth.bindings(device, pipeline);
                pass.set_bind_group(1, &visibility, &[]);
            }
            let vertices = if trail {
                2 * (batch.material.trail_segments + 1)
            } else {
                4
            };
            pass.draw(0..vertices, 0..batch.instances);
        }
    }
}

fn particle_sampler<'a>(
    sampler: &'a mut Option<wgpu::Sampler>,
    device: &wgpu::Device,
    repeat_v: bool,
) -> &'a wgpu::Sampler {
    sampler.get_or_insert_with(|| {
        device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("XRack particle sheet sampler"),
            address_mode_v: if repeat_v {
                wgpu::AddressMode::Repeat
            } else {
                wgpu::AddressMode::ClampToEdge
            },
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        })
    })
}
