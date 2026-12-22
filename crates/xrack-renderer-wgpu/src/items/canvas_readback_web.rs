//! Synchronous browser readback through an offscreen canvas.

use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    OffscreenCanvas, OffscreenCanvasRenderingContext2d, WebGl2RenderingContext as Gl,
    WebGlFramebuffer,
};

use crate::RenderDevice;

pub(super) struct ReadbackSurface {
    surface: wgpu::Surface<'static>,
    pixels: ReadbackPixels,
    size: [u32; 2],
}

enum ReadbackPixels {
    WebGpu {
        source: OffscreenCanvas,
        copy: OffscreenCanvasRenderingContext2d,
    },
    WebGl(Gl),
}

impl ReadbackSurface {
    pub(super) fn new(gpu: RenderDevice) -> Result<(Self, RenderDevice), String> {
        if gpu.adapter_info().backend == wgpu::Backend::BrowserWebGpu {
            match Self::webgpu(&gpu) {
                Ok(surface) => return Ok((surface, gpu)),
                Err(error) => tracing::debug!(%error, "Canvas WebGPU readback unavailable"),
            }
        }
        if !wgpu::Instance::enabled_backend_features().contains(wgpu::Backends::GL) {
            return Err("WebGPU readback failed and WebGL 2 was not compiled in".into());
        }
        Self::webgl()
    }

    fn webgpu(gpu: &RenderDevice) -> Result<Self, String> {
        let source = OffscreenCanvas::new(1, 1).map_err(js_error)?;
        let surface = gpu
            .instance
            .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(source.clone()))
            .map_err(|error| error.to_string())?;
        let destination = OffscreenCanvas::new(1, 1).map_err(js_error)?;
        let options = js_sys::Object::new();
        js_sys::Reflect::set(
            &options,
            &JsValue::from_str("willReadFrequently"),
            &JsValue::TRUE,
        )
        .map_err(js_error)?;
        let copy = destination
            .get_context_with_context_options("2d", &options)
            .map_err(js_error)?
            .ok_or("Canvas WebGPU readback requires an offscreen 2D context")?
            .dyn_into::<OffscreenCanvasRenderingContext2d>()
            .map_err(|_| "invalid Canvas offscreen 2D context")?;
        Ok(Self {
            surface,
            pixels: ReadbackPixels::WebGpu { source, copy },
            size: [0; 2],
        })
    }

    fn webgl() -> Result<(Self, RenderDevice), String> {
        let canvas = web_sys::OffscreenCanvas::new(1, 1).map_err(js_error)?;
        let options = js_sys::Object::new();
        for (name, enable) in [
            ("alpha", true),
            ("premultipliedAlpha", true),
            ("preserveDrawingBuffer", true),
            ("antialias", false),
        ] {
            js_sys::Reflect::set(
                &options,
                &JsValue::from_str(name),
                &JsValue::from_bool(enable),
            )
            .map_err(js_error)?;
        }
        let context = canvas
            .get_context_with_context_options("webgl2", &options)
            .map_err(js_error)?
            .ok_or("synchronous Canvas rendering requires WebGL 2")?
            .dyn_into::<Gl>()
            .map_err(|_| "invalid Canvas WebGL context")?;
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::GL;
        let instance = wgpu::Instance::new(descriptor);
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas))
            .map_err(|error| error.to_string())?;

        // wgpu-core returns both the WebGL adapter and device in the first
        // poll. A pending request cannot be awaited inside a sync callback.
        let gpu = {
            let mut request = pin!(RenderDevice::request(instance, Some(&surface)));
            match request
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
            {
                Poll::Ready(result) => result?,
                Poll::Pending => return Err("Canvas WebGL initialization is pending".into()),
            }
        };
        Ok((
            Self {
                surface,
                pixels: ReadbackPixels::WebGl(context),
                size: [0; 2],
            },
            gpu,
        ))
    }

    pub(super) fn frame(
        &mut self,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        size: [u32; 2],
    ) -> Result<wgpu::SurfaceTexture, String> {
        let [width, height] = size;
        if self.size != size {
            let mut config = self
                .surface
                .get_default_config(adapter, width, height)
                .ok_or("no Canvas readback surface configuration")?;
            let capabilities = self.surface.get_capabilities(adapter);
            let linear_rgba = wgpu::TextureFormat::Rgba8Unorm;
            config.format = if capabilities.formats.contains(&linear_rgba) {
                linear_rgba
            } else if matches!(self.pixels, ReadbackPixels::WebGpu { .. })
                && capabilities
                    .formats
                    .contains(&wgpu::TextureFormat::Bgra8Unorm)
            {
                wgpu::TextureFormat::Bgra8Unorm
            } else {
                return Err("Canvas readback has no linear 8-bit surface format".into());
            };
            if let ReadbackPixels::WebGpu { copy, .. } = &self.pixels {
                config.alpha_mode = wgpu::CompositeAlphaMode::PreMultiplied;
                copy.canvas().set_width(width);
                copy.canvas().set_height(height);
                copy.set_global_composite_operation("copy")
                    .map_err(js_error)?;
            }
            self.surface.configure(device, &config);
            self.size = size;
        }
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Ok(frame),
            error => Err(format!("cannot acquire Canvas readback surface: {error:?}")),
        }
    }

    pub(super) fn is_lost(&self) -> bool {
        matches!(&self.pixels, ReadbackPixels::WebGl(context) if context.is_context_lost())
    }

    pub(super) fn rgba(&self) -> Result<Vec<u8>, String> {
        let [width, height] = self.size;
        match &self.pixels {
            ReadbackPixels::WebGpu { source, copy } => {
                // Reading the drawing buffer synchronizes earlier GPU writes.
                // ImageData is straight RGBA; return premultiplied bytes like
                // the native and WebGL readback paths.
                copy.draw_image_with_offscreen_canvas(source, 0.0, 0.0)
                    .map_err(js_error)?;
                let mut rgba = copy
                    .get_image_data(0.0, 0.0, width.into(), height.into())
                    .map_err(js_error)?
                    .data()
                    .0;
                for pixel in rgba.chunks_exact_mut(4) {
                    let alpha = u16::from(pixel[3]);
                    for channel in &mut pixel[..3] {
                        *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
                    }
                }
                Ok(rgba)
            }
            ReadbackPixels::WebGl(context) => read_webgl(context, width, height),
        }
    }
}

fn read_webgl(context: &Gl, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let row_bytes = width as usize * 4;
    let mut rgba = vec![0; row_bytes * height as usize];
    // wgpu's WebGL present can leave its source framebuffer bound for
    // reads. Select the browser drawing buffer and restore wgpu's binding.
    let previous = context
        .get_parameter(Gl::READ_FRAMEBUFFER_BINDING)
        .map_err(js_error)?;
    let previous = if previous.is_null() {
        None
    } else {
        Some(
            previous
                .dyn_into::<WebGlFramebuffer>()
                .map_err(|_| "invalid Canvas WebGL read framebuffer")?,
        )
    };
    context.bind_framebuffer(Gl::READ_FRAMEBUFFER, None);
    let read = context.read_pixels_with_opt_u8_array(
        0,
        0,
        width as i32,
        height as i32,
        Gl::RGBA,
        Gl::UNSIGNED_BYTE,
        Some(&mut rgba),
    );
    context.bind_framebuffer(Gl::READ_FRAMEBUFFER, previous.as_ref());
    read.map_err(js_error)?;
    let error = context.get_error();
    if error != Gl::NO_ERROR {
        return Err(format!("Canvas WebGL readPixels failed with 0x{error:x}"));
    }
    // The default framebuffer reads bottom to top. TextureData2D uses
    // the same top-left origin for browser and native Canvas operations.
    for row in 0..height as usize / 2 {
        let bottom = (height as usize - 1 - row) * row_bytes;
        let (top, bottom) = rgba.split_at_mut(bottom);
        top[row * row_bytes..(row + 1) * row_bytes].swap_with_slice(&mut bottom[..row_bytes]);
    }
    Ok(rgba)
}

fn js_error(error: JsValue) -> String {
    error.as_string().unwrap_or_else(|| format!("{error:?}"))
}
