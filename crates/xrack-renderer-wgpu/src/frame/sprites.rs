//! Retain one homogeneous sprite run across adjacent frames.
//! The normal painter remains responsible for clipping, blending and order.
use crate::{CanvasTransform, Rect, Renderer, image::QuadBounds, primitive::Primitive};
use xrack_layout::LayoutNode;
use xrack_painter::{ImageId, Quad};
use xrack_runtime::{ImageRendering, ItemKind, Node, SharedNodeIdentity};

const MIN: usize = 32;
const MAX: usize = 16384;

struct Slot {
    node: SharedNodeIdentity,
    bounds: Rect,
    clip: Rect,
    in_layout: bool,
}

#[derive(Default)]
pub(crate) struct Cache {
    source: Option<ImageId>,
    slots: Vec<Slot>,
    quads: Vec<Quad>,
    used: bool,
    transform: Option<[f32; 6]>,
}

impl Cache {
    pub fn begin_frame(&mut self, replaced: bool) {
        if replaced || !self.used {
            self.source = None;
            self.slots.clear();
            self.quads.clear();
        }
        self.used = false;
    }
}

impl Renderer {
    pub(crate) fn paint_sprite_group(
        &mut self,
        group: &Node,
        layout: &LayoutNode,
        clip: Rect,
        transform: CanvasTransform,
        scale: f32,
    ) -> Result<bool, String> {
        let count = group.children.len();
        if self.sprites.used
            || !(MIN..=MAX).contains(&count)
            || group.children[0].kind != ItemKind::Sprite2D
            || layout.paint_entry_count() != count
            || layout.children.len() != count
        {
            return Ok(false);
        }
        let mut cache = std::mem::take(&mut self.sprites);
        if !self.collect_sprites(&mut cache, group, layout, clip, transform, scale)? {
            // A late rejection must not publish a partially patched run.
            return Ok(false);
        }
        let Some(texture) = cache.source else {
            return Ok(false);
        };
        self.draw_image_batch_with_uv_axes(texture, &cache.quads, &[]);
        cache.used = true;
        self.sprites = cache;
        Ok(true)
    }

    fn collect_sprites(
        &mut self,
        cache: &mut Cache,
        group: &Node,
        layout: &LayoutNode,
        clip: Rect,
        transform: CanvasTransform,
        scale: f32,
    ) -> Result<bool, String> {
        let signature = transform.coefficients();
        if cache.transform != Some(signature) {
            cache.source = None;
            cache.transform = Some(signature);
        }
        let mut texture = None;
        let mut reused = 0;
        let mut count = 0;
        for (path, node, placed) in layout.paint_entries(group) {
            if node.kind != ItemKind::Sprite2D
                || !placed.visible
                || !placed.local_transform().is_identity()
                || placed.table_pane_clip().is_some()
                || placed.allows_overflow()
                || node.scene_texture_only()
                || node.opacity() != 1.
            {
                return Ok(false);
            }
            let in_layout = path.in_layout(group);
            // Always resolve the first sprite. It renews this exact image's
            // lifetime and detects a replaced texture or a changed canvas.
            if texture.is_some()
                && cache.source == texture
                && let Some(slot) = cache.slots.get(count)
                && slot.bounds == placed.bounds
                && slot.clip == placed.clip
                && slot.in_layout == in_layout
                && slot.node.matches(node)
            {
                reused += 1;
                count += 1;
                continue;
            }
            let Some(
                item @ Primitive::Image {
                    presentation,
                    quad: Some(QuadBounds::Aligned(_)),
                    ..
                },
            ) = self.display_image(node, placed, in_layout, scale, transform, false)
            else {
                return Ok(false);
            };
            if presentation.rendering != ImageRendering::Pixelated {
                return Ok(false);
            }
            let Some((image, quad)) = self.prepare_image_quad(&item, clip, transform)? else {
                return Ok(false);
            };
            if *texture.get_or_insert(image) != image {
                return Ok(false);
            }
            let slot = Slot {
                node: node.snapshot_identity(),
                bounds: placed.bounds,
                clip: placed.clip,
                in_layout,
            };
            if count < cache.slots.len() {
                cache.slots[count] = slot;
                cache.quads[count] = quad;
            } else {
                cache.slots.push(slot);
                cache.quads.push(quad);
            }
            count += 1;
        }
        if count != group.children.len() {
            return Ok(false);
        }
        cache.slots.truncate(count);
        cache.quads.truncate(count);
        cache.source = texture;
        self.display_batch_stats.reused_sprite_quads += reused;
        self.display_batch_stats.prepared_sprite_quads += count as u64 - reused;
        Ok(true)
    }
}
