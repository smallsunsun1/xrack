//! Vulkan interop with the native/ngx bridge. Only the renderer
//! owns these images. No handles to an application-supplied target escape.
use super::{FocusDepth, GpuPaintContext};
use ash::vk::Handle;
use libloading::Library;
use std::{ffi::c_void, path::PathBuf};
use wgpu::{self as w, hal::api::Vulkan};

#[derive(Clone, Copy)]
#[repr(C)]
struct Image {
    image: u64,
    view: u64,
}
impl Image {
    fn new(view: &w::TextureView) -> Option<Self> {
        // SAFETY: Views are single-mip renderer-owned resources and live
        // through submission. Release each HAL guard before taking another.
        unsafe {
            let image = view.texture().as_hal::<Vulkan>()?.raw_handle().as_raw();
            let view = view.as_hal::<Vulkan>()?.raw_handle().as_raw();
            Some(Self { image, view })
        }
    }
}
#[derive(Clone, Copy)]
#[repr(C)]
struct Frame {
    command: u64,
    color: Image,
    depth: Image,
    motion: Image,
    output: Image,
    size: [u32; 2],
    target: [u32; 2],
    jitter: [f32; 2],
    reset: u32,
    reverse: u32,
}
const _: () = assert!(std::mem::size_of::<Frame>() == 104);
#[repr(C)]
struct Extensions {
    instance: *const *const std::ffi::c_char,
    device: *const *const std::ffi::c_char,
    instance_count: u32,
    device_count: u32,
}
type Start = unsafe extern "C" fn(u64, u64, u64, *const c_void, *const Extensions) -> *mut c_void;
type Record = unsafe extern "C" fn(*mut c_void, *const Frame) -> i32;
type Stop = unsafe extern "C" fn(*mut c_void);
type SelectProfile = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type SupportsRr = unsafe extern "C" fn(*mut c_void) -> i32;
type RecordRr = unsafe extern "C" fn(*mut c_void, *mut RayFrame) -> i32;
#[repr(C)]
struct RayFrame {
    frame: Frame,
    diffuse: Image,
    specular: Image,
    normals: Image,
    distance: Image,
    view: [[f32; 4]; 4],
    projection: [[f32; 4]; 4],
}
const _: () = assert!(std::mem::size_of::<RayFrame>() == 296);

pub(super) struct Bridge {
    _library: Library,
    handle: usize,
    device: w::Device,
    record: Record,
    rr: Option<RecordRr>,
    last_rr: bool,
    pub(super) profile: super::Profile,
    stop: Stop,
    resources: Option<Surfaces>,
    pub failed: bool,
}

fn data_dir() -> Option<PathBuf> {
    let mut path = std::env::var_os(if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "HOME"
    })
    .map(PathBuf::from)?;
    if !path.is_absolute() {
        return None;
    }
    path.push("XRack");
    path.push("NGX");
    std::fs::create_dir_all(&path).ok()?;
    Some(path)
}
fn plugin_file() -> Option<PathBuf> {
    let file = std::env::current_exe()
        .ok()?
        .with_file_name(libloading::library_filename("xrack_ngx"));
    file.is_file().then_some(file)
}

/// wgpu may not request the NVIDIA interoperability extensions itself.
/// Offer only device-supported names and preserve all wgpu requirements.
/// The SDK checks the final enabled lists again before initialization.
pub(super) fn open(
    adapter: &w::Adapter,
    desc: &w::DeviceDescriptor<'_>,
) -> Option<(w::Device, w::Queue)> {
    let info = adapter.get_info();
    if info.backend != w::Backend::Vulkan || info.vendor != 0x10de {
        return None;
    }
    plugin_file()?;
    // SAFETY: The HAL device originates from this adapter, with the exact
    // requested limits and features. The callback only adds supported
    // extensions, leaving the feature chain and queue configuration alone.
    unsafe {
        let hal = adapter.as_hal::<Vulkan>()?;
        let extra = [
            c"VK_KHR_push_descriptor",
            c"VK_KHR_get_memory_requirements2",
            c"VK_NVX_binary_import",
            c"VK_NVX_image_view_handle",
        ]
        .into_iter()
        .filter(|name| hal.physical_device_capabilities().supports_extension(name))
        .collect::<Vec<_>>();
        let open = hal
            .open_with_callback(
                desc.required_features,
                &desc.required_limits,
                &desc.memory_hints,
                Some(Box::new(move |args| {
                    for name in extra {
                        if !args.extensions.contains(&name) {
                            args.extensions.push(name);
                        }
                    }
                })),
            )
            .ok()?;
        adapter.create_device_from_hal::<Vulkan>(open, desc).ok()
    }
}

impl Bridge {
    pub(super) fn supports_rr(&self) -> bool {
        self.rr.is_some()
    }
    pub(super) fn load(device: &w::Device) -> Option<Self> {
        let file = plugin_file()?;
        // SAFETY: Load only the application's own versioned NGX bridge
        // adjacent to the executable. No project paths or UI input.
        unsafe {
            let hal = device.as_hal::<Vulkan>()?;
            let instance = hal.shared_instance().raw_instance();
            let physical = hal.raw_physical_device();
            if instance.get_physical_device_properties(physical).vendor_id != 0x10de {
                return None;
            }
            let library = Library::new(file).ok()?;
            let start = *library.get::<Start>(b"xrack_dlss_start_v1").ok()?;
            let record = *library.get::<Record>(b"xrack_dlss_record_v1").ok()?;
            let stop = *library.get::<Stop>(b"xrack_dlss_stop_v1").ok()?;
            let folder = data_dir()?;
            #[cfg(windows)]
            let text = std::os::windows::ffi::OsStrExt::encode_wide(folder.as_os_str())
                .chain([0u16])
                .collect::<Vec<_>>();
            #[cfg(not(windows))]
            let text = folder
                .to_str()?
                .chars()
                .map(u32::from)
                .chain([0])
                .collect::<Vec<_>>();
            let names =
                |list: &[&std::ffi::CStr]| list.iter().map(|s| s.as_ptr()).collect::<Vec<_>>();
            let ie = names(hal.shared_instance().extensions());
            let de = names(hal.enabled_device_extensions());
            let extensions = Extensions {
                instance: ie.as_ptr(),
                device: de.as_ptr(),
                instance_count: ie.len() as u32,
                device_count: de.len() as u32,
            };
            let context = start(
                instance.handle().as_raw(),
                physical.as_raw(),
                hal.raw_device().handle().as_raw(),
                text.as_ptr().cast(),
                &extensions,
            );
            if context.is_null() {
                return None;
            }
            let mut profile = super::Profile::requested();
            if profile != super::Profile::Quality
                && !library
                    .get::<SelectProfile>(b"xrack_dlss_profile_v1")
                    .is_ok_and(|select| select(context, profile as u32) == 1)
            {
                eprintln!("XRack NGX bridge cannot select {profile:?}, using Quality");
                profile = super::Profile::Quality;
            }
            let rr = if super::rr_requested()
                && library
                    .get::<SupportsRr>(b"xrack_rr_available_v1")
                    .is_ok_and(|available| available(context) == 1)
            {
                library
                    .get::<RecordRr>(b"xrack_rr_record_v1")
                    .ok()
                    .map(|f| *f)
            } else {
                None
            };
            Some(Self {
                rr,
                last_rr: false,
                profile,
                _library: library,
                device: device.clone(),
                handle: context as usize,
                record,
                stop,
                resources: None,
                failed: false,
            })
        }
    }

    pub(super) fn record(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        color: &w::TextureView,
        vectors: &w::TextureView,
        depth: &FocusDepth,
        jitter: [f32; 2],
        reset: bool,
        guides: Option<&super::RayGuides>,
    ) -> Option<(w::TextureView, w::CommandBuffer, bool)> {
        let size = [color.texture().width(), color.texture().height()];
        let target = ctx.size;
        let reverse = depth.camera.reverse_depth();
        if self.failed
            || color.texture().format() != w::TextureFormat::Rgba16Float
            || [vectors, &depth.view]
                .iter()
                .any(|v| [v.texture().width(), v.texture().height()] != size)
        {
            return None;
        }
        let key = (size, target, depth.multisampled, reverse);
        if self.resources.as_ref().is_some_and(|s| s.key != key) {
            // Feature sizes are immutable. Retire GPU work before recreation.
            self.device.poll(w::PollType::wait_indefinitely()).ok()?;
            self.release();
            *self = Self::load(ctx.device)?;
        }
        let s = self
            .resources
            .get_or_insert_with(|| Surfaces::new(ctx.device, key));
        s.prepare(ctx, vectors, &depth.view);
        let guides = guides.filter(|g| {
            self.rr.is_some()
                && [&g.base, &g.normals, &g.hits].iter().all(|v| {
                    let t = v.texture();
                    [t.width(), t.height()] == size && t.format() == w::TextureFormat::Rgba16Float
                })
        });
        let mut frame = Frame {
            command: 0,
            color: Image::new(color)?,
            depth: Image::new(&s.depth)?,
            motion: Image::new(&s.motion)?,
            output: Image::new(&s.output)?,
            size,
            target,
            jitter,
            reset: u32::from(reset || self.last_rr != guides.is_some()),
            reverse: u32::from(reverse),
        };
        let transition = |texture, state| w::TextureTransition {
            texture,
            selector: None,
            state,
        };
        ctx.encoder.transition_resources(
            std::iter::empty(),
            [
                transition(color.texture(), w::TextureUses::RESOURCE),
                transition(s.depth.texture(), w::TextureUses::RESOURCE),
                transition(s.motion.texture(), w::TextureUses::RESOURCE),
                transition(s.output.texture(), w::TextureUses::STORAGE_WRITE_ONLY),
            ]
            .into_iter(),
        );
        let mut ray_frame = if let Some(g) = guides {
            let aux = s
                .guides
                .get_or_insert_with(|| GuidePass::new(ctx.device, size));
            aux.prepare(ctx, g);
            ctx.encoder.transition_resources(
                std::iter::empty(),
                [&aux.diffuse, &aux.specular, &g.normals, &aux.distance]
                    .into_iter()
                    .map(|v| transition(v.texture(), w::TextureUses::RESOURCE)),
            );
            Some(RayFrame {
                frame,
                diffuse: Image::new(&aux.diffuse)?,
                specular: Image::new(&aux.specular)?,
                normals: Image::new(&g.normals)?,
                distance: Image::new(&aux.distance)?,
                view: g.view,
                projection: g.projection,
            })
        } else {
            None
        };
        // SAFETY: Only raw Vulkan commands go on this encoder. The wgpu
        // prefix above tracks the inputs and transitions them before NGX.
        // Its output remains live through the dependent sampled read. The
        // caller submits all three buffers consecutively on the same queue.
        let mut native = ctx
            .device
            .create_command_encoder(&w::CommandEncoderDescriptor {
                label: Some("XRack NGX evaluation"),
            });
        let mut used_rr = false;
        let ok = unsafe {
            native.as_hal_mut::<Vulkan, _, _>(|cmd| {
                let Some(cmd) = cmd else {
                    return false;
                };
                frame.command = cmd.raw_handle().as_raw();
                if let (Some(record), Some(ray)) = (self.rr, ray_frame.as_mut()) {
                    ray.frame.command = frame.command;
                    if record(self.handle as *mut c_void, ray) == 1 {
                        used_rr = true;
                        return true;
                    }
                    self.rr = None;
                    frame.reset = 1;
                    eprintln!("XRack NGX RR evaluation failed, switching to Super Resolution");
                }
                (self.record)(self.handle as *mut c_void, &frame) == 1
            })
        };
        self.last_rr = used_rr;
        ok.then(|| (s.output.clone(), native.finish(), used_rr))
    }
    fn release(&mut self) {
        if self.handle != 0 {
            // SAFETY: Device is idle. The library is retained until after stop.
            unsafe {
                (self.stop)(self.handle as *mut c_void);
            }
            self.handle = 0;
        }
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        if self.handle != 0 {
            let _ = self.device.poll(w::PollType::wait_indefinitely());
            self.release();
        }
    }
}

type Key = ([u32; 2], [u32; 2], bool, bool);
struct Surfaces {
    guides: Option<GuidePass>,
    key: Key,
    output: w::TextureView,
    motion: w::TextureView,
    depth: w::TextureView,
    prepass: w::RenderPipeline,
}
impl Surfaces {
    fn new(device: &w::Device, key: Key) -> Self {
        let (size, target, multi, _) = key;
        let make =
            |[width, height]: [u32; 2], format: w::TextureFormat, usage: w::TextureUsages| {
                device
                    .create_texture(&w::TextureDescriptor {
                        label: Some("NGX surface"),
                        size: w::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                        format,
                        usage: usage | w::TextureUsages::TEXTURE_BINDING,
                        dimension: w::TextureDimension::D2,
                        mip_level_count: 1,
                        sample_count: 1,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
        let motion = make(
            size,
            w::TextureFormat::Rg16Float,
            w::TextureUsages::RENDER_ATTACHMENT,
        );
        let depth = make(
            size,
            w::TextureFormat::R32Float,
            w::TextureUsages::RENDER_ATTACHMENT,
        );
        let output = make(
            target,
            w::TextureFormat::Rgba16Float,
            w::TextureUsages::STORAGE_BINDING,
        );
        let source = PREPASS.replace(
            "DEPTH",
            if multi {
                "texture_depth_multisampled_2d"
            } else {
                "texture_depth_2d"
            },
        );
        let module = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("NGX motion and depth"),
            source: w::ShaderSource::Wgsl(source.into()),
        });
        let prepass = device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("NGX prepare"),
            layout: None,
            vertex: w::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(w::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[
                    Some(w::TextureFormat::R32Float.into()),
                    Some(w::TextureFormat::Rg16Float.into()),
                ],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            guides: None,
            key,
            motion,
            depth,
            output,
            prepass,
        }
    }
    fn prepare(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        motion: &w::TextureView,
        depth: &w::TextureView,
    ) {
        let bind = ctx.device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("NGX inputs"),
            layout: &self.prepass.get_bind_group_layout(0),
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: w::BindingResource::TextureView(depth),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::TextureView(motion),
                },
            ],
        });
        let colors = [&self.depth, &self.motion].map(|view| {
            Some(w::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                    store: w::StoreOp::Store,
                },
            })
        });
        let mut pass = crate::viewport_gpu_timing::render_pass(
            ctx.encoder,
            &w::RenderPassDescriptor {
                label: Some("NGX motion and depth"),
                color_attachments: &colors,
                ..Default::default()
            },
        );
        pass.set_pipeline(&self.prepass);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
}
const PREPASS: &str = r#"
@group(0) @binding(0) var z: DEPTH;
@group(0) @binding(1) var velocity: texture_2d<f32>;
@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
    return vec4f(f32((i<<1u)&2u)*2.-1.,f32(i&2u)*2.-1.,0.,1.);
}
struct Inputs { @location(0) depth:f32, @location(1) motion:vec2f }
@fragment fn fragment(@builtin(position) p:vec4f)->Inputs{
    let at=vec2i(p.xy);
    let m=textureLoad(velocity,at,0);
    let pixels=m.xy*vec2f(textureDimensions(velocity));
    return Inputs(textureLoad(z,at,0),select(pixels,vec2f(0.),m.z < -60.));
}
"#;

struct GuidePass {
    pipeline: w::RenderPipeline,
    diffuse: w::TextureView,
    specular: w::TextureView,
    distance: w::TextureView,
}
impl GuidePass {
    fn new(device: &w::Device, [width, height]: [u32; 2]) -> Self {
        let make = |format| {
            device
                .create_texture(&w::TextureDescriptor {
                    label: Some("XRack RR guide"),
                    size: w::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: w::TextureDimension::D2,
                    format,
                    usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let hdr = w::TextureFormat::Rgba16Float;
        let distance = w::TextureFormat::R32Float;
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("NGX reflectance guides"),
            source: w::ShaderSource::Wgsl(GUIDES.into()),
        });
        let pipeline = device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("NGX reflectance and distance"),
            layout: None,
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(hdr.into()), Some(hdr.into()), Some(distance.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            diffuse: make(hdr),
            specular: make(hdr),
            distance: make(distance),
        }
    }

    fn prepare(&self, ctx: &mut GpuPaintContext<'_>, guides: &super::RayGuides) {
        let entries =
            [(0, &guides.base), (1, &guides.hits)].map(|(binding, view)| w::BindGroupEntry {
                binding,
                resource: w::BindingResource::TextureView(view),
            });
        let group = ctx.device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("RR guide inputs"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let colors = [&self.diffuse, &self.specular, &self.distance].map(|view| {
            Some(w::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                    store: w::StoreOp::Store,
                },
            })
        });
        let mut pass = crate::viewport_gpu_timing::render_pass(
            ctx.encoder,
            &w::RenderPassDescriptor {
                label: Some("XRack RR material guides"),
                color_attachments: &colors,
                ..Default::default()
            },
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

const GUIDES: &str = r#"
@group(0) @binding(0) var base:texture_2d<f32>;
@group(0) @binding(1) var hits:texture_2d<f32>;
@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
    return vec4f(f32((i<<1u)&2u)*2.-1.,f32(i&2u)*2.-1.,0.,1.);
}
struct Outputs { @location(0) diffuse:vec4f, @location(1) specular:vec4f, @location(2) distance:f32 }
@fragment fn fragment(@builtin(position) p:vec4f)->Outputs{
    let at=vec2i(p.xy);
    let mat=clamp(textureLoad(base,at,0),vec4f(0.),vec4f(1.));
    let hit=textureLoad(hits,at,0);
    let f0=mix(vec3f(0.04),mat.rgb,mat.a);
    return Outputs(vec4f(mat.rgb*(1.-mat.a),1.),vec4f(f0,1.),max(hit.w,0.));
}
"#;

#[test]
fn ray_reconstruction_guide_shader() -> Result<(), Box<dyn std::error::Error>> {
    use wgpu::naga::{front::wgsl, valid};
    let module = wgsl::parse_str(GUIDES)?;
    valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::empty())
        .validate(&module)?;
    Ok(())
}
