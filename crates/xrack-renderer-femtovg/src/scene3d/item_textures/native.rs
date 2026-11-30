//! GPU texture producers requested by named material and Image inputs.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
    sync::Arc,
};

use crate::Renderer;

use super::super::supersampling::{mip_count, mip_views};
use super::{ItemImage, ItemTextureView, chain_bytes};

/// The color storage used by a native texture source. Both variants sample as linear premultiplied color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneTextureFormat {
    Srgb8,
    Linear16Float,
}

impl SceneTextureFormat {
    fn wgpu(self) -> wgpu::TextureFormat {
        match self {
            Self::Srgb8 => wgpu::TextureFormat::Rgba8UnormSrgb,
            Self::Linear16Float => wgpu::TextureFormat::Rgba16Float,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneTextureDescriptor {
    pub size: [u32; 2],
    pub format: SceneTextureFormat,
    pub mipmaps: bool,
    /// Request storage usage for compute producers. Use a storage-capable format.
    pub storage: bool,
}

/// Borrowed destination for GPU work that fully initializes the base level.
pub struct SceneTextureContext<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub texture: &'a wgpu::Texture,
    pub target: &'a wgpu::TextureView,
    pub size: [u32; 2],
    pub format: wgpu::TextureFormat,
}

pub trait SceneTextureProvider: 'static {
    /// Resolve the texture extent and storage used for this revision.
    fn descriptor(&self) -> SceneTextureDescriptor;

    /// Record a complete texture update. Further work reading this texture is
    /// ordered after these commands on the renderer's queue.
    fn record(&self, context: SceneTextureContext<'_>) -> Result<(), String>;
}

pub(super) struct Producer {
    name: String,
    version: Cell<u64>,
    provider: Box<dyn SceneTextureProvider>,
}

thread_local! {
    static PROVIDERS: RefCell<BTreeMap<String, Weak<Producer>>> = const { RefCell::new(BTreeMap::new()) };
    static REVISION: Cell<u64> = const { Cell::new(0) };
}

fn next_revision() -> u64 {
    REVISION.with(|version| {
        let next = version.get().wrapping_add(1).max(1);
        version.set(next);
        next
    })
}

pub(crate) fn registry_revision() -> u64 {
    REVISION.with(Cell::get)
}

pub(super) fn has_providers() -> bool {
    PROVIDERS.with(|providers| !providers.borrow().is_empty())
}

pub(super) fn producer(reference: &str) -> Option<Rc<Producer>> {
    let name = reference.strip_prefix(xrack_runtime::NATIVE_TEXTURE_PREFIX)?;
    PROVIDERS.with(|providers| providers.borrow().get(name)?.upgrade())
}

/// Keep this handle alive on the rendering UI thread while the source is registered.
#[must_use]
pub struct SceneTextureRegistration(Rc<Producer>);

impl SceneTextureRegistration {
    /// Mark content or the descriptor dirty for the next frame requested by the application.
    pub fn invalidate(&self) {
        self.0.version.set(next_revision());
    }
}

impl Drop for SceneTextureRegistration {
    fn drop(&mut self) {
        let _ = PROVIDERS.try_with(|providers| {
            let mut providers = providers.borrow_mut();
            if providers
                .get(&self.0.name)
                .is_some_and(|entry| entry.as_ptr() == Rc::as_ptr(&self.0))
            {
                providers.remove(&self.0.name);
                let _ =
                    REVISION.try_with(|version| version.set(version.get().wrapping_add(1).max(1)));
            }
        });
    }
}

/// Register a texture referenced from .xr as `native:<name>`.
pub fn register_scene_texture(
    name: impl Into<String>,
    provider: impl SceneTextureProvider,
) -> Result<SceneTextureRegistration, String> {
    let name = name.into();
    if name.trim().is_empty() || name.starts_with(xrack_runtime::NATIVE_TEXTURE_PREFIX) {
        return Err("a GPU texture provider needs a name without the native: prefix".into());
    }
    PROVIDERS.with(|providers| {
        let mut providers = providers.borrow_mut();
        if providers.get(&name).and_then(Weak::upgrade).is_some() {
            return Err(format!(
                "GPU texture provider {name:?} is already registered"
            ));
        }
        let producer = Rc::new(Producer {
            name: name.clone(),
            version: Cell::new(next_revision()),
            provider: Box::new(provider),
        });
        providers.insert(name, Rc::downgrade(&producer));
        Ok(SceneTextureRegistration(producer))
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Plan {
    size: [u32; 2],
    format: wgpu::TextureFormat,
    mipmaps: u32,
    usage: wgpu::TextureUsages,
}

pub(super) struct Request {
    plan: Plan,
    spec: SceneTextureDescriptor,
    version: u64,
    display: bool,
}

impl Producer {
    pub(super) fn plan(
        &self,
        device: &wgpu::Device,
        previous: Option<&NativeTexture>,
        display: bool,
        budget: u64,
    ) -> Option<(Request, u64)> {
        let version = self.version.get();
        let spec = previous
            .filter(|entry| entry.version == version)
            .map_or_else(|| self.provider.descriptor(), |entry| entry.spec);
        let edge = (super::MAX_EDGE as u32).min(device.limits().max_texture_dimension_2d);
        if spec.size.into_iter().any(|size| size == 0 || size > edge) {
            return None;
        }
        let format = spec.format.wgpu();
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST;
        if spec.storage {
            usage |= wgpu::TextureUsages::STORAGE_BINDING;
        }
        if !format
            .guaranteed_format_features(device.features())
            .allowed_usages
            .contains(usage)
        {
            return None;
        }
        let display_bytes = if display {
            crate::transient_textures::bytes(spec.size)
        } else {
            0
        };
        let base_bytes = crate::transient_textures::render_bytes(spec.size, format) + display_bytes;
        if base_bytes > budget {
            return None;
        }
        let full_bytes = if spec.mipmaps {
            chain_bytes(spec.size, format) + display_bytes
        } else {
            base_bytes
        };
        let full_mips = spec.mipmaps && full_bytes <= budget;
        let bytes = if full_mips { full_bytes } else { base_bytes };
        let plan = Plan {
            size: spec.size,
            format,
            mipmaps: if full_mips { mip_count(spec.size) } else { 1 },
            usage,
        };
        Some((
            Request {
                plan,
                spec,
                version,
                display,
            },
            bytes,
        ))
    }
}

pub(super) struct NativeTexture {
    plan: Plan,
    spec: SceneTextureDescriptor,
    version: u64,
    texture: wgpu::Texture,
    image: ItemImage,
    levels: Vec<wgpu::TextureView>,
    display: Option<wgpu::Texture>,
}

impl NativeTexture {
    pub(super) fn update(
        renderer: &mut Renderer,
        producer: &Producer,
        Request {
            plan,
            spec,
            version,
            display,
        }: Request,
        previous: Option<Self>,
        next_allocation: &mut u64,
    ) -> Option<(Self, bool)> {
        let unchanged = previous
            .as_ref()
            .is_some_and(|old| old.version == version && old.plan == plan);
        let mut output = match previous {
            Some(old) if unchanged || old.plan == plan && !old.image.is_pinned() => old,
            _ => {
                let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("XRack native scene texture"),
                    size: wgpu::Extent3d {
                        width: plan.size[0],
                        height: plan.size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: plan.mipmaps,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: plan.format,
                    usage: plan.usage,
                    view_formats: &[],
                });
                let levels = mip_views(&texture);
                let image = ItemImage::new(&texture, next_allocation);
                renderer.scene3d.stats.item_texture_allocations += 1;
                Self {
                    plan,
                    spec,
                    version,
                    texture,
                    image,
                    levels,
                    display: None,
                }
            }
        };
        if !unchanged {
            let encoder = renderer.custom_encoder.get_or_insert_with(|| {
                renderer
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("XRack native scene texture producer"),
                    })
            });
            let result = producer.provider.record(SceneTextureContext {
                device: &renderer.device,
                queue: &renderer.queue,
                encoder,
                texture: &output.texture,
                target: output.levels.first()?,
                size: plan.size,
                format: plan.format,
            });
            if let Err(error) = result {
                tracing::warn!(provider = %producer.name, %error, "XRack native scene texture failed");
                return None;
            }
            output.version = version;
            output.spec = spec;
            renderer.scene3d.stats.item_texture_captures += 1;
            if plan.mipmaps > 1 {
                renderer
                    .scene3d
                    .postprocess
                    .area_filter(&renderer.device)
                    .resolve_mips(
                        &renderer.device,
                        encoder,
                        &output.levels,
                        plan.size,
                        plan.format,
                    );
                renderer.scene3d.stats.item_texture_mip_passes += u64::from(plan.mipmaps - 1);
            }
        } else {
            renderer.scene3d.stats.item_texture_reuses += 1;
        }
        let refresh_display = display && (!unchanged || output.display.is_none());
        if refresh_display {
            let texture = output.display.get_or_insert_with(|| {
                crate::transient_textures::create_render_texture(
                    &renderer.device,
                    plan.size,
                    wgpu::TextureFormat::Rgba8Unorm,
                    "XRack native texture display",
                )
            });
            let target = texture.create_view(&Default::default());
            let encoder = renderer.custom_encoder.get_or_insert_with(|| {
                renderer
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("XRack native scene texture display"),
                    })
            });
            renderer.scene3d.resolve_viewport_display(
                &renderer.device,
                encoder,
                (output.levels.first()?, &target),
            );
        }
        let removed_display = !display && output.display.take().is_some();
        Some((output, !unchanged || refresh_display || removed_display))
    }

    pub(super) fn material_view(&self) -> ItemTextureView {
        ItemTextureView {
            view: self.image.view.clone(),
            color_texture: self.display.as_ref().unwrap_or(&self.texture).clone(),
            linear_premultiplied: true,
            base_view: self.levels.first().cloned(),
            allocation: self.image.allocation,
            revision: self.version,
            readers: Arc::downgrade(&self.image.readers),
            capture: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderDevice;

    #[test]
    fn dirty_native_texture_keeps_the_previous_allocation_pinned_by_a_capture() -> Result<(), String>
    {
        struct EmptyTexture;
        impl SceneTextureProvider for EmptyTexture {
            fn descriptor(&self) -> SceneTextureDescriptor {
                SceneTextureDescriptor {
                    size: [4, 4],
                    format: SceneTextureFormat::Srgb8,
                    mipmaps: false,
                    storage: false,
                }
            }
            fn record(&self, ctx: SceneTextureContext<'_>) -> Result<(), String> {
                drop(crate::viewport_gpu_timing::render_pass(
                    ctx.encoder,
                    &wgpu::RenderPassDescriptor {
                        label: Some("test initialized native texture"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: ctx.target,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    },
                ));
                Ok(())
            }
        }

        let gpu = pollster::block_on(RenderDevice::request(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        let mut renderer = Renderer::with_device(gpu)?;
        let registration = register_scene_texture("native-pin-test", EmptyTexture)?;
        let producer = &registration.0;
        let mut allocations = 0;
        let (request, _) = producer
            .plan(&renderer.device, None, false, 4096)
            .ok_or("missing texture plan")?;
        let (first, _) =
            NativeTexture::update(&mut renderer, producer, request, None, &mut allocations)
                .ok_or("native texture was not prepared")?;
        let original = first.texture.clone();
        let views = BTreeMap::from([("native:native-pin-test".into(), first.material_view())]);
        let pinned = super::super::FrozenItemTextures::new(&views);

        registration.invalidate();
        let (request, _) = producer
            .plan(&renderer.device, Some(&first), false, 4096)
            .ok_or("missing texture plan")?;
        let (second, _) = NativeTexture::update(
            &mut renderer,
            producer,
            request,
            Some(first),
            &mut allocations,
        )
        .ok_or("native texture update failed")?;
        assert_ne!(second.texture, original);
        assert_eq!(
            pinned.views["native:native-pin-test"].color_texture,
            original
        );
        assert_eq!(allocations, 2);
        Ok(())
    }
}
