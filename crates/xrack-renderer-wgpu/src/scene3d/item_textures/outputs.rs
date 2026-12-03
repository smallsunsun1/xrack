//! Publish viewport capture attachments through the window texture graph.

use std::sync::Weak;

use xrack_runtime::scene_effect::CaptureAttachment;

use super::super::{HDR_FORMAT, color_capture::CapturedTexture};
use super::{ItemTextureView, MAX_EDGE};
use crate::{Renderer, transient_textures};

pub(super) struct PublishedCapture {
    raw: CapturedTexture,
    attachment: CaptureAttachment,
    allocation: u64,
    converted: Option<wgpu::TextureView>,
    display: Option<wgpu::Texture>,
}

impl PublishedCapture {
    pub(super) fn prepare(
        renderer: &mut Renderer,
        raw: CapturedTexture,
        attachment: CaptureAttachment,
        (display, sampled, budget): (bool, bool, u64),
        previous: Option<Self>,
        next_allocation: &mut u64,
    ) -> Option<(Self, bool, u64)> {
        let texture = raw.view.texture();
        let size = [texture.width(), texture.height()];
        if size.into_iter().any(|edge| edge > MAX_EDGE as u32) {
            return None;
        }
        let convert = (sampled || display)
            && (attachment == CaptureAttachment::Depth
                || !texture
                    .format()
                    .guaranteed_format_features(renderer.device.features())
                    .flags
                    .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE));
        let bytes = (if convert {
            transient_textures::render_bytes(size, HDR_FORMAT)
        } else {
            0
        }) + if display {
            transient_textures::bytes(size)
        } else {
            0
        };
        if bytes > budget {
            return None;
        }
        let stable = previous.filter(|entry| {
            entry.raw.allocation == raw.allocation
                && entry.attachment == attachment
                && entry.converted.is_some() == convert
        });
        let unchanged = stable
            .as_ref()
            .is_some_and(|entry| entry.raw.revision == raw.revision);
        let (allocation, mut converted, mut image) = stable.map_or_else(
            || {
                *next_allocation = next_allocation.wrapping_add(1).max(1);
                (*next_allocation, None, None)
            },
            |entry| (entry.allocation, entry.converted, entry.display),
        );
        if convert && (!unchanged || converted.is_none()) {
            renderer.scene3d.stats.scene_capture_sample_resolves += 1;
            let target = converted.get_or_insert_with(|| {
                transient_textures::create_render_texture(
                    &renderer.device,
                    size,
                    HDR_FORMAT,
                    "XRack published capture sample",
                )
                .create_view(&Default::default())
            });
            let encoder = renderer.custom_encoder.get_or_insert_with(|| {
                renderer
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("XRack published scene capture"),
                    })
            });
            let filter = renderer.scene3d.postprocess.area_filter(&renderer.device);
            if attachment == CaptureAttachment::Depth {
                filter.export_depth(&renderer.device, encoder, (&raw.view, target));
            } else {
                filter.resolve(
                    &renderer.device,
                    encoder,
                    (&raw.view, target),
                    size,
                    HDR_FORMAT,
                );
            }
        }
        let paint = display && (!unchanged || image.is_none());
        if paint {
            let destination = image.get_or_insert_with(|| {
                transient_textures::create_render_texture(
                    &renderer.device,
                    size,
                    wgpu::TextureFormat::Rgba8Unorm,
                    "XRack published capture display",
                )
            });
            let target = destination.create_view(&Default::default());
            let encoder = renderer.custom_encoder.get_or_insert_with(|| {
                renderer
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("XRack scene capture display"),
                    })
            });
            if attachment == CaptureAttachment::Color {
                renderer.scene3d.resolve_viewport_display(
                    &renderer.device,
                    encoder,
                    (raw.render_view(), &target),
                );
            } else {
                let input = if attachment == CaptureAttachment::Depth {
                    converted.as_ref()?
                } else {
                    &raw.view
                };
                renderer
                    .scene3d
                    .postprocess
                    .area_filter(&renderer.device)
                    .display_capture_data(
                        &renderer.device,
                        encoder,
                        (input, &target),
                        attachment == CaptureAttachment::NormalRoughness,
                    );
            }
        }
        let removed_display = !display && image.take().is_some();
        Some((
            Self {
                raw,
                allocation,
                attachment,
                converted,
                display: image,
            },
            !unchanged || paint || removed_display,
            bytes,
        ))
    }

    pub(super) fn material_view(&self) -> ItemTextureView {
        let view = self.converted.as_ref().unwrap_or(&self.raw.view);
        ItemTextureView {
            view: view.clone(),
            color_texture: self.display.as_ref().unwrap_or(view.texture()).clone(),
            linear_premultiplied: true,
            base_view: if self.converted.is_none() {
                self.raw
                    .mip_views
                    .as_ref()
                    .and_then(|levels| levels.first().cloned())
            } else {
                None
            },
            allocation: self.allocation,
            revision: self.raw.revision,
            readers: Weak::new(),
            capture: Some((self.attachment, self.raw.clone())),
        }
    }
}
