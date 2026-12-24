//! Retain the two independent texture runs of an integral, translated panel.
//! Only the UI thread owns the scene snapshot and atlas leases. The worker
//! sees immutable geometry and a current-frame texture table.
use crate::{
    DisplayList, PaintFrame, Rect, Renderer, canvas_transform, primitive::Primitive,
    rectangle::Solid,
};
use std::{collections::HashMap, rc::Rc};
use xrack_layout::{LayoutNode, TextMeasurer};
use xrack_painter::renderer::FrozenQuads;
use xrack_runtime::{ItemKind, Node, PropertyId as Prop};

const ROOT_LIMIT: usize = 64;
const RUN_BYTES: usize = 256 * 1024;

#[derive(Default)]
pub(crate) struct Cache {
    epoch: u64,
    panels: HashMap<u64, Panel>,
    pub(super) record_ends: Option<Vec<usize>>,
}

impl Cache {
    pub fn begin_frame(&mut self, replaced: bool) {
        self.epoch = self.epoch.wrapping_add(1);
        self.panels
            .retain(|_, p| !replaced && self.epoch.wrapping_sub(p.seen) <= 30);
    }
}

struct Panel {
    seen: u64,
    style: Style,
    children: Vec<Leaf>,
    // Image and text runs retain independent atlas generations.
    runs: [Option<Run>; 2],
}

struct Style {
    theme: crate::Palette,
    fonts: Rc<()>,
    scale: f32,
    viewport_masks: bool,
}

struct Leaf {
    source: Node,
    local: Rect,
    direction: Option<xrack_runtime::LayoutDirection>,
    enabled: bool,
}

struct Run {
    quads: FrozenQuads,
    atlas: Rc<()>,
    regions: u8,
    origin: [f32; 2],
}

#[derive(Default)]
struct Dirty {
    images: bool,
    labels: bool,
    // (label ordinal, direct child index)
    edits: Vec<(usize, usize)>,
    label_count: usize,
    count: u64,
}

impl Leaf {
    fn placement(layout: &LayoutNode, parent: Rect, scale: f32) -> Option<Rect> {
        let b = layout.bounds;
        (layout.visible
            && !layout.allows_overflow()
            && layout.local_transform().is_identity()
            && layout.table_pane_clip().is_none()
            && !layout.has_ancestor_clip_chain()
            && layout.clip.intersect(b) == b
            && b.intersect(parent) == b
            && b.width > 0.
            && b.height > 0.
            && crate::pixel_aligned(b, scale))
        .then(|| Rect::new(b.x - parent.x, b.y - parent.y, b.width, b.height))
    }
}

impl Panel {
    // Reordering the two materials is safe only where their coverage cannot
    // meet. Within either run the original child order remains unchanged.
    fn disjoint(&self) -> bool {
        let mut images = 0;
        for image in self
            .children
            .iter()
            .filter(|l| l.source.kind == ItemKind::Image)
        {
            images += 1;
            for label in self
                .children
                .iter()
                .filter(|l| l.source.kind != ItemKind::Image)
            {
                let area = image.local.inset(-1.).intersect(label.local);
                if area.width > 0. && area.height > 0. {
                    return false;
                }
            }
        }
        images >= 2 && self.children.len() - images >= 2
    }

    fn update(&mut self, node: &Node, layout: &LayoutNode, style: Style) -> Option<Dirty> {
        let fresh = self.children.is_empty();
        let mut dirty = Dirty::default();
        let mut geometry = fresh;
        if !fresh && (node.children.len() != self.children.len() || self.style.scale != style.scale)
        {
            return None;
        }
        dirty.labels = self.style.theme != style.theme
            || !Rc::ptr_eq(&self.style.fonts, &style.fonts)
            || self.style.viewport_masks != style.viewport_masks;
        for (i, (child, placed)) in node.children.iter().zip(&layout.children).enumerate() {
            if !matches!(
                child.kind,
                ItemKind::Image | ItemKind::Text | ItemKind::Label
            ) || !child.children.is_empty()
                || child.scene_texture_only()
            {
                return None;
            }
            let local = Leaf::placement(placed, layout.bounds, style.scale)?;
            let direction = placed.layout_direction_override();
            let enabled = placed.enabled;
            let image = child.kind == ItemKind::Image;
            let ordinal = dirty.label_count;
            if !image {
                dirty.label_count += 1;
            }
            if fresh {
                self.children.push(Leaf {
                    source: child.clone(),
                    local,
                    enabled,
                    direction,
                });
                continue;
            }
            let old = &mut self.children[i];
            if old.source.kind != child.kind {
                return None;
            }
            let moved = old.local != local;
            geometry |= moved;
            let layout_changed = moved || old.direction != direction || old.enabled != enabled;
            let changed =
                layout_changed || super::retained_geometry::paint_changed(&old.source, child);
            if changed {
                dirty.count += 1;
                if image {
                    dirty.images = true;
                } else if layout_changed || !text_only(&old.source, child) {
                    dirty.labels = true;
                } else {
                    dirty.edits.push((ordinal, i));
                }
                old.local = local;
                old.direction = direction;
                old.enabled = enabled;
            }
            if !old.source.shares_storage_with(child) {
                old.source = child.clone();
            }
        }
        if geometry && !self.disjoint() {
            return None;
        }
        if dirty.images {
            self.runs[0] = None;
        }
        if dirty.labels {
            self.runs[1] = None;
        }
        self.style = style;
        Some(dirty)
    }
}

fn text_only(old: &Node, new: &Node) -> bool {
    old.properties.len() == new.properties.len()
        && old
            .properties
            .entries()
            .all(|(key, v)| key.id() == Some(Prop::TEXT) || new.properties.get(key) == Some(v))
}

impl Run {
    fn edit(
        &mut self,
        renderer: &mut Renderer,
        node: &Node,
        layout: &LayoutNode,
        dirty: &Dirty,
        style: &Style,
        origin: [f32; 2],
    ) -> bool {
        if dirty.edits.is_empty() {
            return true;
        }
        let offset = [origin[0] - self.origin[0], origin[1] - self.origin[1]];
        for &(ordinal, i) in &dirty.edits {
            let Some((id, quads)) = renderer.replacement_label(
                &node.children[i],
                &layout.children[i],
                style.theme,
                style.scale,
            ) else {
                return false;
            };
            if self.quads.atlas() != Some(id)
                || !self
                    .quads
                    .replace_label(ordinal, &quads, style.scale, offset)
            {
                return false;
            }
        }
        // Prepare newly requested tiles together before this draw. Every
        // changed label has finished reserving its slots by this point.
        if renderer.glyph_masks.has_pending() {
            renderer.display_batch_stats.mixed_mask_passes += 1;
            if dirty.label_count >= 16 {
                renderer.glyph_masks.prime_shared_phases(&renderer.text);
            }
            if !renderer.glyph_masks.prepare(&mut renderer.canvas) {
                return false;
            }
        }
        self.regions = crate::glyph_masks::GlyphMasks::run_regions(&self.quads);
        renderer.display_batch_stats.mixed_label_edits += dirty.edits.len() as u64;
        true
    }

    fn valid(&self, renderer: &mut Renderer, glyphs: bool) -> bool {
        let Some(id) = self.quads.atlas() else {
            return false;
        };
        if renderer.canvas.get_image(id).is_none() {
            return false;
        }
        if glyphs {
            renderer
                .glyph_masks
                .retain_run(id, &self.atlas, self.regions)
        } else {
            renderer.images.retain_source_atlas(&self.atlas) == Some(id)
        }
    }
}

impl Renderer {
    pub(crate) fn paint_mixed_tree(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &[usize],
        frame: PaintFrame<'_>,
        parent: &mut DisplayList<'_>,
    ) -> Result<bool, String> {
        let b = layout.bounds;
        let scale = frame.scale;
        if !matches!(scale, 1. | 2.)
            || node.children.len() > 256
            || !matches!(
                node.children[0].kind,
                ItemKind::Image | ItemKind::Text | ItemKind::Label
            )
            || node.children.len() != layout.children.len()
            || layout.clip.intersect(b) != b
            || !layout.local_transform().is_identity()
            || layout.table_pane_clip().is_some()
            || layout.child_clip_shape().is_some()
            || node.opacity() != 1.
            || node.is_item_delegate()
            || node.boolean("__canvas-device-coverage", false)
            || !crate::rectangle::plain_surface(node, layout)
            || !crate::pixel_aligned(b, scale)
            || xrack_layout::corner_radii(node, b) != [0.; 4]
            || !layout.child_paint_order().eq(0..node.children.len())
        {
            return Ok(false);
        }
        let bg = if node.properties.contains_key(Prop::BACKGROUND) {
            let Some(color) = node.color(Prop::BACKGROUND).filter(|c| c.0 & 255 == 255) else {
                return Ok(false);
            };
            Some(Solid::aligned_fill(b, color))
        } else {
            None
        };
        let physical = b.scaled(scale);
        let bounds = [physical.x, physical.y, physical.width, physical.height];
        if self.canvas.unclipped_marker(bounds).is_none() {
            return Ok(false);
        }
        let Some(fonts) = self.text.typography_revision() else {
            return Ok(false);
        };
        let style = Style {
            scale,
            fonts,
            theme: frame.theme,
            viewport_masks: parent.viewport_label_masks,
        };
        let key = self.geometry_root(layout, path).key;
        let cache = &mut self.mixed_trees;
        let mut panel = match cache.panels.remove(&key) {
            Some(panel) => panel,
            None if cache.panels.len() < ROOT_LIMIT => Panel {
                seen: cache.epoch,
                style: Style {
                    fonts: style.fonts.clone(),
                    ..style
                },
                children: Vec::with_capacity(node.children.len()),
                runs: [None, None],
            },
            None => return Ok(false),
        };
        let Some(dirty) = panel.update(node, layout, style) else {
            return Ok(false);
        };
        panel.seen = cache.epoch;
        let transform = canvas_transform(&self.canvas);
        // Flush earlier siblings before renewing the atlas leases. All
        // validation precedes the first panel draw so fallback is atomic.
        if !parent.is_empty() {
            parent.submit(self)?;
        }
        let origin = [physical.x, physical.y];
        let mut missing = 0u64;
        let mut bytes = 0;
        for (index, run) in panel.runs.iter_mut().enumerate() {
            if let Some(saved) = run
                && saved.valid(self, index != 0)
                && (index == 0 || saved.edit(self, node, layout, &dirty, &panel.style, origin))
            {
                bytes += saved.quads.bytes();
            } else {
                *run = None;
                missing |= 1 << index;
            }
        }
        let mut work = [None, None];
        if missing != 0 {
            for (child, placed) in node.children.iter().zip(&layout.children) {
                let index = usize::from(child.kind != ItemKind::Image);
                if missing & (1 << index) == 0 {
                    continue;
                }
                let item = if index == 0 {
                    let Some(item) =
                        self.display_image(child, placed, false, scale, transform, false)
                    else {
                        return Ok(false);
                    };
                    if !matches!(&item, Primitive::Image{asset,quad:Some(crate::image::QuadBounds::Aligned(_)),..} if asset.frame_count()==1)
                    {
                        return Ok(false);
                    }
                    item
                } else {
                    let Some(item) = self.display_label(child, placed, frame.theme, scale) else {
                        return Ok(false);
                    };
                    item
                };
                let list =
                    work[index].get_or_insert_with(|| DisplayList::new(self, layout.clip, scale));
                list.viewport_label_masks = parent.viewport_label_masks;
                list.push(item);
            }
        }
        if let Some(bg) = bg {
            self.draw_primitive(Primitive::Rectangle(bg))?;
        }
        for (index, slot) in panel.runs.iter_mut().enumerate() {
            let glyphs = index != 0;
            if let Some(run) = slot {
                // Atlas replacements happen at frame boundaries. The source
                // atlas was pinned before submitting this group.
                let offset = [origin[0] - run.origin[0], origin[1] - run.origin[1]];
                let run_key = key.rotate_left(17) ^ (index as u64 + 1);
                self.canvas.replay_quads(&run.quads, run_key, offset);
                if glyphs {
                    self.display_batch_stats.mixed_labels += 1;
                } else {
                    self.display_batch_stats.mixed_images += 1;
                }
                continue;
            }
            if let Some(list) = &mut work[index] {
                let primer = glyphs && dirty.label_count >= 16 && !self.glyph_masks.has_pending();
                if glyphs && list.viewport_label_masks {
                    self.prime_mixed_labels(list);
                }
                let marker = self.canvas.unclipped_marker(bounds);
                self.mixed_trees.record_ends =
                    glyphs.then(|| Vec::with_capacity(dirty.label_count));
                let result = list.submit(self);
                let ends = self.mixed_trees.record_ends.take();
                result?;
                if primer && self.glyph_masks.has_pending() {
                    self.glyph_masks.prime_shared_phases(&self.text);
                }
                if let Some(start) = marker
                    && let Some(mut quads) = self.canvas.freeze_quads(start, glyphs)
                    && bytes + quads.bytes() <= RUN_BYTES
                    && let Some(id) = quads.atlas()
                    && let Some(atlas) = if glyphs {
                        self.glyph_masks.run_revision(id)
                    } else {
                        self.images.source_atlas_key(id)
                    }
                {
                    if let Some(ends) = ends
                        && ends.len() == dirty.label_count
                    {
                        quads.index_labels(&ends);
                    }
                    bytes += quads.bytes();
                    *slot = Some(Run {
                        regions: if glyphs {
                            crate::glyph_masks::GlyphMasks::run_regions(&quads)
                        } else {
                            0
                        },
                        quads,
                        atlas,
                        origin,
                    });
                }
            }
        }
        self.display_batch_stats.mixed_replays += u64::from(missing == 0 && dirty.edits.is_empty());
        self.display_batch_stats.mixed_dirty_items += dirty.count;
        self.mixed_trees.panels.insert(key, panel);
        Ok(true)
    }
}
