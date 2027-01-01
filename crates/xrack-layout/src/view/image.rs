use crate::{Rect, Size};
use xrack_runtime::ItemKind;
use xrack_runtime::{
    ImageFit, ImageHorizontalAlignment as Horizontal, ImageRendering, ImageTileMode,
    ImageVerticalAlignment as Vertical, NineSlice, Node,
};

/// The visible part of an image in integer source pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl ImageRegion {
    pub fn full([width, height]: [u32; 2]) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    pub fn for_node(node: &Node, size: [u32; 2]) -> Self {
        let region = Self::clipped_source(node, size);
        if node.kind == ItemKind::Sprite2D {
            ImageAtlas::new(region, node)
                .and_then(|atlas| {
                    atlas.frame(
                        node.int("frame-index")
                            .unwrap_or(0)
                            .max(0)
                            .min(atlas.last_frame()),
                    )
                })
                .unwrap_or_else(|| Self::full([0, 0]))
        } else {
            region
        }
    }

    fn clipped_source(node: &Node, size: [u32; 2]) -> Self {
        fn axis(start: Option<i64>, extent: Option<i64>, limit: u32) -> (u32, u32) {
            let start = start.unwrap_or(0);
            let limit = i64::from(limit);
            let end = extent.map_or(limit, |extent| start.saturating_add(extent.max(0)));
            let start = start.clamp(0, limit);
            (start as u32, (end.clamp(start, limit) - start) as u32)
        }
        let atlas = if matches!(node.kind, ItemKind::Sprite2D | ItemKind::TileMap2D) {
            Self::atlas_source(node, size)
        } else {
            Self::full(size)
        };
        let (x, width) = axis(
            node.int("source-clip-x"),
            node.int("source-clip-width"),
            atlas.width,
        );
        let (y, height) = axis(
            node.int("source-clip-y"),
            node.int("source-clip-height"),
            atlas.height,
        );
        Self {
            x: atlas.x + x,
            y: atlas.y + y,
            width,
            height,
        }
    }

    fn atlas_source(node: &Node, size: [u32; 2]) -> Self {
        let Some([x, y, w, h]) = node
            .image_asset("source")
            .and_then(|image| image.sampling_region())
        else {
            return Self::full(size);
        };
        let axis = |start: f32, span: f32, limit: u32| {
            // Use complete texels in a viewport of a larger backing image.
            let first = (start.ceil() as u32).min(limit);
            let last = ((f64::from(start) + f64::from(span)).floor() as u32).min(limit);
            (first, last.saturating_sub(first))
        };
        let (x, width) = axis(x, w, size[0]);
        let (y, height) = axis(y, h, size[1]);
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn size(self) -> [u32; 2] {
        [self.width, self.height]
    }

    pub fn logical_size(self) -> Size {
        Size::new(self.width as f32, self.height as f32)
    }

    /// Preserve edge bands that survive the clip. If an axis shows only one
    /// border band, that band becomes the flexible region on that axis.
    pub fn clipped_edges(self, [width, height]: [u32; 2], edges: NineSlice) -> NineSlice {
        fn axis(start: u32, extent: u32, limit: u32, before: u32, after: u32) -> [u32; 2] {
            let first = before.saturating_sub(start).min(extent);
            let last = start
                .saturating_add(extent)
                .saturating_sub(limit.saturating_sub(after))
                .min(extent);
            if first.saturating_add(last) >= extent {
                [0, 0]
            } else {
                [first, last]
            }
        }
        let [left, right] = axis(self.x, self.width, width, edges.left, edges.right);
        let [top, bottom] = axis(self.y, self.height, height, edges.top, edges.bottom);
        NineSlice {
            left,
            right,
            top,
            bottom,
        }
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ImageAtlas {
    origin: [u32; 2],
    count: [u64; 2],
    pitch: [u64; 2],
    size: [u32; 2],
}

impl ImageAtlas {
    pub fn for_node(node: &Node, size: [u32; 2]) -> Option<Self> {
        Self::new(ImageRegion::clipped_source(node, size), node)
    }

    fn new(region: ImageRegion, node: &Node) -> Option<Self> {
        let grid = |count, gap, extent| {
            let count = u64::from(u32::try_from(node.int(count).unwrap_or(1)).ok()?);
            let gap = u64::from(u32::try_from(node.int(gap).unwrap_or(0).max(0)).ok()?);
            let used = gap * count.checked_sub(1)?;
            let cell = u64::from(extent).checked_sub(used)? / count;
            (cell > 0).then_some((count, cell + gap, cell as u32))
        };
        let (columns, pitch_x, width) = grid("frame-columns", "frame-spacing-x", region.width)?;
        let (rows, pitch_y, height) = grid("frame-rows", "frame-spacing-y", region.height)?;
        Some(Self {
            origin: [region.x, region.y],
            count: [columns, rows],
            pitch: [pitch_x, pitch_y],
            size: [width, height],
        })
    }

    fn last_frame(&self) -> i64 {
        i64::try_from(self.count[0] * self.count[1] - 1).unwrap_or(i64::MAX)
    }

    pub fn frame(&self, index: i64) -> Option<ImageRegion> {
        let index = u64::try_from(index).ok()?;
        let [columns, rows] = self.count;
        if index >= columns * rows {
            return None;
        }
        Some(ImageRegion {
            x: self.origin[0] + (index % columns * self.pitch[0]) as u32,
            y: self.origin[1] + (index / columns * self.pitch[1]) as u32,
            width: self.size[0],
            height: self.size[1],
        })
    }
}

/// Presentation options shared by atlas regions, animations and full images.
#[derive(Clone, Copy)]
pub struct ImagePresentation {
    pub region: ImageRegion,
    pub modes: [ImageTileMode; 2],
    pub rendering: ImageRendering,
    pub antialiasing: bool,
    #[doc(hidden)]
    pub premultiply_alpha: bool,
    #[doc(hidden)]
    pub sprite: bool,
    #[doc(hidden)]
    pub flip: [bool; 2],
    fit: ImageFit,
    alignment: [f32; 2],
    source_window: Option<[f64; 4]>,
    canvas_placement: Option<CanvasImagePlacement>,
}

#[derive(Clone, Copy)]
enum CanvasImagePlacement {
    Clipped(Rect),
    Rebased { pattern: Rect, visible: Rect },
}

impl ImagePresentation {
    pub fn whole(size: [u32; 2], fit: ImageFit) -> Self {
        Self {
            region: ImageRegion::full(size),
            modes: [ImageTileMode::Stretch; 2],
            rendering: ImageRendering::Smooth,
            antialiasing: true,
            premultiply_alpha: false,
            sprite: false,
            flip: [false; 2],
            fit,
            alignment: [0.5; 2],
            source_window: None,
            canvas_placement: None,
        }
    }

    pub fn for_node(node: &Node, size: [u32; 2], in_layout: bool) -> Self {
        let mut presentation = Self::for_whole_node(node, size, in_layout);
        presentation.antialiasing = !(node.boolean("__canvas-no-antialias", false)
            || presentation.sprite && presentation.rendering == ImageRendering::Pixelated);
        presentation.premultiply_alpha = presentation.rendering == ImageRendering::Smooth
            && node.boolean("__canvas-image", false);
        if node.properties.contains_key("__canvas-source-x") {
            let [x, y, w, h] = [
                "__canvas-source-x",
                "__canvas-source-y",
                "__canvas-source-w",
                "__canvas-source-h",
            ]
            .map(|name| node.number(name).unwrap_or(f64::NAN));
            let clipped_axis = |start: f64, extent: f64, limit: u32| {
                let left = start.max(0.0);
                let right = (start + extent).min(f64::from(limit));
                if start.is_finite() && extent.is_finite() && right > left {
                    let first = left.floor() as u32;
                    (first, right.ceil() as u32 - first)
                } else {
                    (0, 0)
                }
            };
            let (x0, width) = clipped_axis(x, w, size[0]);
            let (y0, height) = clipped_axis(y, h, size[1]);
            presentation.region = ImageRegion {
                x: x0,
                y: y0,
                width,
                height,
            };
            presentation.source_window = Some([x, y, w, h]);
            return presentation;
        }
        presentation.region = ImageRegion::for_node(node, size);
        presentation.modes = [
            node.image_tile_mode("horizontal-tile-mode"),
            node.image_tile_mode("vertical-tile-mode"),
        ];
        presentation
    }

    /// Prepare an image whose caller has established that it has no source crop or tiling.
    #[doc(hidden)]
    pub fn for_whole_node(node: &Node, size: [u32; 2], in_layout: bool) -> Self {
        let horizontal = match node.properties.get("horizontal-alignment") {
            Some(xrack_runtime::PropertyRef::ImageHorizontalAlignment(value)) => Some(*value),
            _ => None,
        };
        let vertical = match node.properties.get("vertical-alignment") {
            Some(xrack_runtime::PropertyRef::ImageVerticalAlignment(value)) => Some(*value),
            _ => None,
        };
        let rendering = match node.properties.get("image-rendering") {
            Some(xrack_runtime::PropertyRef::ImageRendering(rendering)) => *rendering,
            _ if node.kind == ItemKind::Sprite2D => ImageRendering::Pixelated,
            _ => ImageRendering::Smooth,
        };
        let mut presentation = Self::whole_with_style(
            size,
            node.image_fit("image-fit").unwrap_or(
                if in_layout || node.kind == ItemKind::MediaPlayer {
                    ImageFit::Contain
                } else {
                    ImageFit::Fill
                },
            ),
            rendering,
            horizontal,
            vertical,
        );
        if node.kind == ItemKind::Sprite2D {
            presentation.sprite = true;
            presentation.flip = [node.boolean("flip-x", false), node.boolean("flip-y", false)];
        }
        presentation
    }

    /// Assemble whole-image presentation from properties already read by a caller.
    #[doc(hidden)]
    pub fn whole_with_style(
        size: [u32; 2],
        fit: ImageFit,
        rendering: ImageRendering,
        horizontal: Option<Horizontal>,
        vertical: Option<Vertical>,
    ) -> Self {
        let x = match horizontal {
            Some(Horizontal::Left) => 0.0,
            Some(Horizontal::Right) => 1.0,
            _ => 0.5,
        };
        let y = match vertical {
            Some(Vertical::Top) => 0.0,
            Some(Vertical::Bottom) => 1.0,
            _ => 0.5,
        };
        Self {
            region: ImageRegion::full(size),
            modes: [ImageTileMode::Stretch; 2],
            rendering,
            antialiasing: true,
            premultiply_alpha: false,
            sprite: false,
            flip: [false; 2],
            fit,
            alignment: [x, y],
            source_window: None,
            canvas_placement: None,
        }
    }

    /// Map a subrectangle of the uploaded source to the drawing bounds.
    /// Use hard geometry so adjacent windows cover each pixel exactly once.
    #[doc(hidden)]
    pub fn with_sampling_window(mut self, size: [u32; 2], window: [f32; 4]) -> Self {
        if self.sprite {
            // Sprite frames were selected within complete texels of this window.
            return self;
        }
        self.region = ImageRegion::full(size);
        self.source_window = Some(window.map(f64::from));
        self.antialiasing = false;
        self
    }

    #[doc(hidden)]
    pub fn with_visible_clip(mut self, bounds: Rect) -> Self {
        self.canvas_placement = Some(CanvasImagePlacement::Clipped(bounds));
        self
    }

    /// Preserve nearest-texel boundaries when only a fraction of one texel
    /// spans the viewport. Keep the coverage and the sampling map separate.
    #[doc(hidden)]
    pub fn with_canvas_sampling(mut self, [x, y, w, h]: [f64; 4], clip: Rect) -> Self {
        self.canvas_placement = Some(CanvasImagePlacement::Clipped(clip));
        if self.rendering != ImageRendering::Pixelated
            || self.fit != ImageFit::Fill
            || self.modes != [ImageTileMode::Stretch; 2]
            || self.region.size().contains(&0)
        {
            return self;
        }
        let region = self.region;
        let [sx, sy, sw, sh] = self
            .source_window
            .unwrap_or_else(|| [region.x, region.y, region.width, region.height].map(f64::from));
        let horizontal = CanvasImageAxis::new(
            [x, w],
            [sx, sw],
            [region.x, region.width],
            [clip.x, clip.width],
        );
        let vertical = CanvasImageAxis::new(
            [y, h],
            [sy, sh],
            [region.y, region.height],
            [clip.y, clip.height],
        );
        if let (Some(horizontal), Some(vertical)) = (horizontal, vertical)
            && (horizontal.rebased || vertical.rebased)
        {
            self.region = ImageRegion {
                x: horizontal.first,
                y: vertical.first,
                width: horizontal.count,
                height: vertical.count,
            };
            self.canvas_placement = Some(CanvasImagePlacement::Rebased {
                pattern: Rect::new(
                    horizontal.origin as f32,
                    vertical.origin as f32,
                    horizontal.extent as f32,
                    vertical.extent as f32,
                ),
                visible: Rect::new(
                    horizontal.visible[0] as f32,
                    vertical.visible[0] as f32,
                    horizontal.visible[1] as f32,
                    vertical.visible[1] as f32,
                ),
            });
        }
        self
    }

    #[doc(hidden)]
    pub fn clip_visible(self, visible: Rect) -> Rect {
        match self.canvas_placement {
            Some(
                CanvasImagePlacement::Clipped(clip)
                | CanvasImagePlacement::Rebased { visible: clip, .. },
            ) => visible.intersect(clip),
            None => visible,
        }
    }

    pub fn placement(self, bounds: Rect) -> ImagePlacement {
        if let Some(CanvasImagePlacement::Rebased { pattern, visible }) = self.canvas_placement {
            return ImagePlacement {
                pattern,
                visible,
                repeat: [false; 2],
            };
        }
        if let Some([sx, sy, sw, sh]) = self.source_window {
            if self.region.width == 0 || self.region.height == 0 {
                return ImagePlacement {
                    pattern: bounds,
                    visible: Rect::default(),
                    repeat: [false; 2],
                };
            }
            let region = self.region;
            let fx = f64::from(bounds.width) / sw;
            let fy = f64::from(bounds.height) / sh;
            let map = |x: f64, y: f64, w: f64, h: f64| {
                Rect::new(
                    (x - sx).mul_add(fx, f64::from(bounds.x)) as f32,
                    (y - sy).mul_add(fy, f64::from(bounds.y)) as f32,
                    (w * fx) as f32,
                    (h * fy) as f32,
                )
            };
            let [x, y, w, h] = [region.x, region.y, region.width, region.height].map(f64::from);
            let (left, top) = (x.max(sx), y.max(sy));
            let (right, bottom) = ((x + w).min(sx + sw), (y + h).min(sy + sh));
            return ImagePlacement {
                pattern: map(x, y, w, h),
                visible: self.clip_visible(
                    map(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
                        .intersect(bounds),
                ),
                repeat: [false; 2],
            };
        }
        let source = self.region.logical_size();
        let mut pattern = fitted_rect(bounds, source, self.fit, self.alignment);
        let repeat = self.modes.map(|mode| mode != ImageTileMode::Stretch);
        let mut visible = pattern.intersect(bounds);
        if repeat[0] {
            pattern.x = bounds.x;
            pattern.width = tile_extent(bounds.width, source.width, self.modes[0]);
            visible.x = bounds.x;
            visible.width = bounds.width;
        }
        if repeat[1] {
            pattern.y = bounds.y;
            pattern.height = tile_extent(bounds.height, source.height, self.modes[1]);
            visible.y = bounds.y;
            visible.height = bounds.height;
        }
        ImagePlacement {
            pattern,
            visible: self.clip_visible(visible),
            repeat,
        }
    }
}

struct CanvasImageAxis {
    first: u32,
    count: u32,
    origin: f64,
    extent: f64,
    visible: [f64; 2],
    rebased: bool,
}

impl CanvasImageAxis {
    fn new(
        [position, length]: [f64; 2],
        [source, source_length]: [f64; 2],
        [first, count]: [u32; 2],
        [clip_start, clip_length]: [f32; 2],
    ) -> Option<Self> {
        let texel = length / source_length;
        if !(texel > 0.0 && texel.is_finite()) {
            return None;
        }
        let first_offset = f64::from(first) - source;
        let origin = first_offset.mul_add(texel, position);
        let end = (first_offset + f64::from(count)).mul_add(texel, position);
        let clip_length = f64::from(clip_length);
        let clip_start = f64::from(clip_start);
        let left = origin.max(position).max(clip_start);
        let right = end.min(position + length).min(clip_start + clip_length);
        if right <= left || !right.is_finite() || !left.is_finite() {
            return None;
        }
        let visible = [left, right - left];
        let mut axis = Self {
            first,
            count,
            origin,
            extent: f64::from(count) * texel,
            visible,
            rebased: false,
        };
        if texel > clip_length * 256.0 {
            let index = |edge| (((edge - origin) / texel) as u32).min(count - 1);
            let begin = index(left);
            let last = index(right);
            // There is at most one boundary in the viewport. Move the
            // other boundaries away while preserving this boundary in f64.
            let spacing = clip_length * 2.0;
            let anchor = if begin == last {
                left + visible[1] * 0.5 - spacing * 0.5
            } else {
                (first_offset + f64::from(last)).mul_add(texel, position) - spacing
            };
            axis.first += begin;
            axis.count = last - begin + 1;
            axis.origin = anchor;
            axis.extent = spacing * f64::from(axis.count);
            axis.rebased = true;
        }
        Some(axis)
    }
}

pub struct ImagePlacement {
    pub pattern: Rect,
    pub visible: Rect,
    pub repeat: [bool; 2],
}

pub fn tile_extent(available: f32, natural: f32, mode: ImageTileMode) -> f32 {
    match mode {
        ImageTileMode::Stretch => available,
        ImageTileMode::Repeat => natural,
        ImageTileMode::Round => available / (available / natural).ceil().max(1.0),
    }
}

pub fn fitted_rect(bounds: Rect, source: Size, fit: ImageFit, align: [f32; 2]) -> Rect {
    let (width, height) = match fit {
        ImageFit::Fill => return bounds,
        ImageFit::Preserve => (source.width, source.height),
        ImageFit::Contain | ImageFit::Cover => {
            let x = bounds.width / source.width;
            let y = bounds.height / source.height;
            let scale = if fit == ImageFit::Contain {
                x.min(y)
            } else {
                x.max(y)
            };
            (source.width * scale, source.height * scale)
        }
    };
    Rect::new(
        bounds.x + (bounds.width - width) * align[0],
        bounds.y + (bounds.height - height) * align[1],
        width,
        height,
    )
}
