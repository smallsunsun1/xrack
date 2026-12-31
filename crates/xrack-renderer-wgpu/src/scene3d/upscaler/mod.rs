//! Per-renderer super resolution. A loaded library is not a rendered frame.
//! Count a DLSS frame only after NGX accepts the graphics commands.
use super::{FocusDepth, GpuPaintContext};
use crate::RenderQuality;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "windows")
))]
mod vulkan;

#[derive(Clone, Copy, PartialEq)]
enum Request {
    Auto,
    Native,
    Temporal,
    Dlss,
}
impl Request {
    fn environment() -> Self {
        match std::env::var("XRACK_UPSCALER").as_deref() {
            Ok("native" | "off") => Self::Native,
            Ok("temporal") => Self::Temporal,
            Ok("dlss") => Self::Dlss,
            Ok("auto") | Err(_) => Self::Auto,
            Ok(other) => {
                eprintln!("XRack: unknown upscaler {other}, using native resolution");
                Self::Native
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(u32)]
enum Profile {
    #[default]
    Quality = 0,
    Balanced = 1,
    Performance = 2,
}
impl Profile {
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "linux", target_os = "windows")
    ))]
    fn requested() -> Self {
        if Request::environment() != Request::Dlss {
            return Self::Quality;
        }
        match std::env::var("XRACK_DLSS_PROFILE").as_deref() {
            Ok("balanced") => Self::Balanced,
            Ok("performance") => Self::Performance,
            Err(_) | Ok("quality") => Self::Quality,
            Ok(v) => {
                eprintln!("Unknown DLSS profile {v}, using Quality");
                Self::Quality
            }
        }
    }
    fn raster(self, n: u32) -> u32 {
        match self {
            Self::Quality => n * 2 / 3,
            // Round the 58% extent to the nearest even pixel.
            Self::Balanced => (n * 29 + 50) / 100 * 2,
            Self::Performance => n / 2,
        }
        .max(1)
    }
}

#[test]
fn vendor_profile_extents_are_explicit() {
    let size = [3840, 2160];
    assert_eq!(size.map(|n| Profile::default().raster(n)), [2560, 1440]);
    assert_eq!(size.map(|n| Profile::Balanced.raster(n)), [2228, 1252]);
    assert_eq!(size.map(|n| Profile::Performance.raster(n)), [1920, 1080]);
}

#[derive(Default)]
pub(super) struct Upscaler {
    pub allow_postprocessing: bool,
    pub used: bool,
    pub used_rr: bool,
    logged: bool,
    pub prefix: Option<Box<[wgpu::CommandBuffer; 2]>>,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "linux", target_os = "windows")
    ))]
    bridge: Option<vulkan::Bridge>,
}

pub(super) struct RayGuides {
    pub reset: bool,
    pub light_motion: f32,
    pub normals: wgpu::TextureView,
    pub base: wgpu::TextureView,
    pub hits: wgpu::TextureView,
    pub view: [[f32; 4]; 4],
    pub projection: [[f32; 4]; 4],
}

pub(super) fn rr_requested() -> bool {
    static REQUEST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *REQUEST.get_or_init(|| {
        Request::environment() == Request::Dlss
            && std::env::var_os("XRACK_DLSS_RR").is_some_and(|v| v == "1")
    })
}

impl Upscaler {
    pub(super) fn finish_output(&mut self, _submitted: bool) {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        ))]
        if let Some(bridge) = self.bridge.as_mut() {
            bridge.finish_output(_submitted && self.prefix.is_none());
        }
    }
    pub(super) fn vendor_raster(&self, n: u32) -> u32 {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        ))]
        if let Some(bridge) = &self.bridge {
            return bridge.profile.raster(n);
        }
        Profile::Quality.raster(n)
    }
    pub fn rr_available(&self) -> bool {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        ))]
        {
            self.bridge
                .as_ref()
                .is_some_and(|b| !b.failed && b.supports_rr())
        }
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        )))]
        {
            false
        }
    }

    pub fn available(&self) -> bool {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        ))]
        {
            self.bridge.as_ref().is_some_and(|b| !b.failed)
        }
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        )))]
        {
            false
        }
    }
    pub fn start(
        &mut self,
        _device: &wgpu::Device,
        quality: RenderQuality,
        configured: bool,
    ) -> RenderQuality {
        let source = Request::environment();
        self.allow_postprocessing = matches!(source, Request::Temporal | Request::Dlss);
        if source == Request::Native {
            return RenderQuality::Native;
        }
        if source == Request::Temporal {
            return if configured {
                quality
            } else {
                RenderQuality::Quality
            };
        }
        if source == Request::Auto && configured {
            return quality;
        }
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        ))]
        {
            self.bridge = vulkan::Bridge::load(_device);
        }
        if self.available() {
            if rr_requested() && !self.rr_available() {
                eprintln!(
                    "XRack DLSS Ray Reconstruction unavailable, retaining engine denoising and Super Resolution"
                );
            }
            return RenderQuality::Quality;
        }
        if source == Request::Dlss {
            eprintln!(
                "XRack DLSS unavailable on this device or installation, using temporal reconstruction on eligible views"
            );
            return RenderQuality::Quality;
        }
        quality
    }
    pub fn resolve(
        &mut self,
        _ctx: &mut GpuPaintContext<'_>,
        _color: &wgpu::TextureView,
        _motion: &wgpu::TextureView,
        _depth: &FocusDepth,
        _jitter: [f32; 2],
        _reset: bool,
        _guides: Option<&RayGuides>,
    ) -> Option<wgpu::TextureView> {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        ))]
        {
            let bridge = self.bridge.as_mut()?;
            if let Some((output, native, rr)) =
                bridge.record(_ctx, _color, _motion, _depth, _jitter, _reset, _guides)
            {
                let tail = _ctx
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("XRack post-DLSS commands"),
                    });
                let before = std::mem::replace(_ctx.encoder, tail).finish();
                debug_assert!(self.prefix.is_none());
                self.prefix = crate::viewport_gpu_timing::deferred::native_prefix(
                    _ctx.encoder,
                    [before, native],
                );
                self.used = true;
                self.used_rr = rr;
                if !self.logged {
                    self.logged = true;
                    if std::env::var_os("XRACK_GPU_CAPABILITIES").is_some()
                        || std::env::var_os("XRACK_RT_STATS").is_some()
                    {
                        eprintln!(
                            "XRack DLSS {} active: {}x{} -> {}x{}",
                            if rr {
                                "Ray Reconstruction"
                            } else {
                                "Super Resolution"
                            },
                            _color.texture().width(),
                            _color.texture().height(),
                            _ctx.size[0],
                            _ctx.size[1]
                        );
                    }
                }
                return Some(output);
            }
            bridge.failed = true;
            eprintln!("XRack NGX evaluation unavailable, using temporal reconstruction");
        }
        None
    }
}

/// Forward the complete feature request, including native ray queries, to the
/// same device creation callback that negotiates Vulkan queues and extensions.
pub(super) async fn request_device(
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
    compute: bool,
) -> Result<crate::rdg::DeviceQueues, wgpu::RequestDeviceError> {
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "linux", target_os = "windows")
    ))]
    let extensions = matches!(Request::environment(), Request::Auto | Request::Dlss)
        .then(|| vulkan::extensions(adapter))
        .flatten()
        .unwrap_or_default();
    #[cfg(not(all(
        target_arch = "x86_64",
        any(target_os = "linux", target_os = "windows")
    )))]
    let extensions = [];
    crate::rdg::request(adapter, desc, compute, &extensions).await
}
