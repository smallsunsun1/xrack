//! Retain ordered sprite runs across adjacent frames.
//! The normal painter remains responsible for clipping, blending and order.
use crate::{CanvasTransform, Rect, Renderer, image::QuadBounds, primitive::Primitive};
use xrack_layout::LayoutNode;
use xrack_painter::{ImageId, Quad};
use xrack_runtime::{ImageRendering, ItemKind, Node, SharedNodeIdentity};

const MIN: usize = 32;
const MAX: usize = 16384;

struct Slot {
    source: ImageId,
    node: SharedNodeIdentity,
    bounds: Rect,
    clip: Rect,
    in_layout: bool,
}

#[derive(Default)]
pub(crate) struct Cache {
    runs: Vec<Run>,
    next: usize,
    retained: usize,
}

#[derive(Default)]
struct Run {
    spans: Vec<(usize, ImageId)>,
    slots: Vec<Slot>,
    quads: Vec<Quad>,
    placement: Option<([f32; 6], Rect, f32)>,
}

impl Cache {
    pub(crate) fn candidate(group: &Node, layout: &LayoutNode) -> bool {
        let count = group.children.len();
        (MIN..=MAX).contains(&count)
            && group.children[0].kind == ItemKind::Sprite2D
            && layout.paint_entry_count() == count
            && layout.children.len() == count
    }

    pub fn begin_frame(&mut self, replaced: bool) {
        self.runs.truncate(if replaced { 0 } else { self.next });
        self.next = 0;
        self.retained = 0;
    }

    // Paint order is only a reuse hint. Each layer resolves its first image
    // and compares individual identities, clips, bounds and transforms.
    // Charge one shared budget so a scrolling level cannot grow it per layer.
    fn take_run(&mut self, count: usize) -> Option<(usize, Run)> {
        if self.next >= MAX / MIN || count > MAX - self.retained {
            return None;
        }
        let index = self.next;
        self.next += 1;
        if index == self.runs.len() {
            self.runs.push(Run::default());
        }
        let mut run = std::mem::take(&mut self.runs[index]);
        if run.slots.capacity() > count * 2
            || run.quads.capacity() > count * 2
            || run.spans.capacity() > count * 2
        {
            // Release the memory of a formerly large layer after a split.
            run = Run::default();
        }
        Some((index, run))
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
        if !Cache::candidate(group, layout) {
            return Ok(false);
        }
        let Some((index, mut cache)) = self.sprites.take_run(count) else {
            return Ok(false);
        };
        if !self.collect_sprites(&mut cache, group, layout, clip, transform, scale)? {
            // A late rejection must not publish a partially patched run.
            return Ok(false);
        }
        // A change of texture ends the current contiguous run. Never sort
        // translucent sprites by image or move them past an overlapping quad.
        for (i, &(start, texture)) in cache.spans.iter().enumerate() {
            let end = cache.spans.get(i + 1).map_or(count, |s| s.0);
            self.draw_image_batch_with_uv_axes(texture, &cache.quads[start..end], &[]);
        }
        self.display_batch_stats.sprite_texture_runs += cache.spans.len() as u64;
        self.sprites.retained += count;
        self.sprites.runs[index] = cache;
        Ok(true)
    }

    fn collect_sprites(
        &mut self,
        cache: &mut Run,
        group: &Node,
        layout: &LayoutNode,
        clip: Rect,
        transform: CanvasTransform,
        scale: f32,
    ) -> Result<bool, String> {
        // The outer clip can change independently of each child's local
        // bounds, for example when a parent panel is resized.
        let signature = (transform.coefficients(), clip, scale);
        if cache.placement != Some(signature) {
            cache.slots.clear();
            cache.quads.clear();
            cache.placement = Some(signature);
        }
        cache.spans.clear();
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
            // Resolve the first sprite of each run. A retained quad can
            // only follow an image whose lease was renewed in this paint.
            if let Some(active) = texture
                && let Some(slot) = cache.slots.get(count)
                && slot.source == active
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
            if texture != Some(image) {
                cache.spans.push((count, image));
                texture = Some(image);
            }
            let slot = Slot {
                source: image,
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
        self.display_batch_stats.reused_sprite_quads += reused;
        self.display_batch_stats.prepared_sprite_quads += count as u64 - reused;
        Ok(true)
    }
}

#[test]
fn layer_budget_resets_after_damage_and_canvas_replacement() {
    let mut cache = Cache::default();
    let (first, _) = cache.take_run(MAX - MIN).unwrap();
    assert_eq!(first, 0);
    cache.retained = MAX - MIN;
    assert!(cache.take_run(MIN + 1).is_none());
    assert_eq!(cache.take_run(MIN).unwrap().0, 1);
    cache.retained = MAX;
    assert!(cache.take_run(MIN).is_none());
    cache.begin_frame(false);
    assert_eq!(cache.take_run(MAX).unwrap().0, 0);
    cache.begin_frame(false);
    assert_eq!(cache.runs.len(), 1);
    cache.begin_frame(false);
    assert!(cache.runs.is_empty());
    let _ = cache.take_run(MIN);
    cache.begin_frame(true);
    assert!(cache.runs.is_empty());
}
