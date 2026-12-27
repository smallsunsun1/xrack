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
#[derive(Default)]
pub(super) struct Upscaler {
    pub allow_postprocessing: bool,
    pub used: bool,
    logged: bool,
    pub prefix: Option<Box<[wgpu::CommandBuffer; 2]>>,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "linux", target_os = "windows")
    ))]
    bridge: Option<vulkan::Bridge>,
}

impl Upscaler {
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
    ) -> Option<wgpu::TextureView> {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        ))]
        {
            let bridge = self.bridge.as_mut()?;
            if let Some((output, native)) =
                bridge.record(_ctx, _color, _motion, _depth, _jitter, _reset)
            {
                let tail = _ctx
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("XRack post-DLSS commands"),
                    });
                let before = std::mem::replace(_ctx.encoder, tail).finish();
                debug_assert!(self.prefix.is_none());
                self.prefix = Some(Box::new([before, native]));
                self.used = true;
                if !self.logged {
                    self.logged = true;
                    if std::env::var_os("XRACK_GPU_CAPABILITIES").is_some()
                        || std::env::var_os("XRACK_RT_STATS").is_some()
                    {
                        eprintln!(
                            "XRack DLSS Super Resolution active: {}x{} -> {}x{}",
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

/// Vulkan extension negotiation has to precede device creation. A missing
/// bridge never changes wgpu's normal device request.
pub(super) async fn request_device(
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
) -> Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError> {
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "linux", target_os = "windows")
    ))]
    if matches!(Request::environment(), Request::Auto | Request::Dlss)
        && let Some(pair) = vulkan::open(adapter, desc)
    {
        return Ok(pair);
    }
    adapter.request_device(desc).await
}
