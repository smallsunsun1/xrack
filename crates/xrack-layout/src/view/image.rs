use crate::{Rect, Size};
use xrack_runtime::ItemKind;
use xrack_runtime::{
    ImageFit, ImageHorizontalAlignment as Horizontal, ImageRendering, ImageTileMode,
    ImageVerticalAlignment as Vertical, NineSlice, Node, Value,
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
        fn axis(start: Option<i64>, extent: Option<i64>, limit: u32) -> (u32, u32) {
            let start = start.unwrap_or(0);
            let limit = i64::from(limit);
            let end = extent.map_or(limit, |extent| start.saturating_add(extent.max(0)));
            let start = start.clamp(0, limit);
            (start as u32, (end.clamp(start, limit) - start) as u32)
        }
        let (x, width) = axis(
            node.int("source-clip-x"),
            node.int("source-clip-width"),
            size[0],
        );
        let (y, height) = axis(
            node.int("source-clip-y"),
            node.int("source-clip-height"),
            size[1],
        );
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

/// Presentation options shared by atlas regions, animations and full images.
#[derive(Clone, Copy)]
pub struct ImagePresentation {
    pub region: ImageRegion,
    pub modes: [ImageTileMode; 2],
    pub rendering: ImageRendering,
    pub antialiasing: bool,
    fit: ImageFit,
    alignment: [f32; 2],
    source_window: Option<Rect>,
    visible_clip: Option<Rect>,
}

impl ImagePresentation {
    pub fn whole(size: [u32; 2], fit: ImageFit) -> Self {
        Self {
            region: ImageRegion::full(size),
            modes: [ImageTileMode::Stretch; 2],
            rendering: ImageRendering::Smooth,
            antialiasing: true,
            fit,
            alignment: [0.5; 2],
            source_window: None,
            visible_clip: None,
        }
    }

    pub fn for_node(node: &Node, size: [u32; 2], in_layout: bool) -> Self {
        let mut presentation = Self::for_whole_node(node, size, in_layout);
        presentation.antialiasing = !node.boolean("__canvas-no-antialias", false);
        if node.properties.contains_key("__canvas-source-x") {
            let [x, y, w, h] = [
                "__canvas-source-x",
                "__canvas-source-y",
                "__canvas-source-w",
                "__canvas-source-h",
            ]
            .map(|name| node.float(name).unwrap_or(f32::NAN));
            let source = Rect::new(x, y, w, h);
            let limit = Rect::new(0.0, 0.0, size[0] as f32, size[1] as f32);
            let clipped =
                if [x, y, w, h].iter().all(|value| value.is_finite()) && w > 0.0 && h > 0.0 {
                    source.intersect(limit)
                } else {
                    Rect::default()
                };
            presentation.region = if clipped.width > 0.0 && clipped.height > 0.0 {
                let left = clipped.x.floor();
                let top = clipped.y.floor();
                ImageRegion {
                    x: left as u32,
                    y: top as u32,
                    width: ((clipped.x + clipped.width).ceil() - left) as u32,
                    height: ((clipped.y + clipped.height).ceil() - top) as u32,
                }
            } else {
                ImageRegion {
                    width: 0,
                    height: 0,
                    ..ImageRegion::full(size)
                }
            };
            presentation.source_window = Some(source);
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
            Some(Value::ImageHorizontalAlignment(value)) => Some(*value),
            _ => None,
        };
        let vertical = match node.properties.get("vertical-alignment") {
            Some(Value::ImageVerticalAlignment(value)) => Some(*value),
            _ => None,
        };
        let rendering = match node.properties.get("image-rendering") {
            Some(Value::ImageRendering(rendering)) => *rendering,
            _ => ImageRendering::Smooth,
        };
        Self::whole_with_style(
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
        )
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
            fit,
            alignment: [x, y],
            source_window: None,
            visible_clip: None,
        }
    }

    /// Map a subrectangle of the uploaded source to the drawing bounds.
    /// Use hard geometry so adjacent windows cover each pixel exactly once.
    #[doc(hidden)]
    pub fn with_sampling_window(mut self, size: [u32; 2], [x, y, width, height]: [f32; 4]) -> Self {
        self.region = ImageRegion::full(size);
        self.source_window = Some(Rect::new(x, y, width, height));
        self.antialiasing = false;
        self
    }

    #[doc(hidden)]
    pub fn with_visible_clip(mut self, bounds: Rect) -> Self {
        self.visible_clip = Some(bounds);
        self
    }

    #[doc(hidden)]
    pub fn clip_visible(self, visible: Rect) -> Rect {
        self.visible_clip
            .map_or(visible, |clip| visible.intersect(clip))
    }

    pub fn placement(self, bounds: Rect) -> ImagePlacement {
        if let Some(source) = self.source_window {
            if self.region.width == 0 || self.region.height == 0 {
                return ImagePlacement {
                    pattern: bounds,
                    visible: Rect::default(),
                    repeat: [false; 2],
                };
            }
            let sx = bounds.width / source.width;
            let sy = bounds.height / source.height;
            let map = |rect: Rect| {
                Rect::new(
                    bounds.x + (rect.x - source.x) * sx,
                    bounds.y + (rect.y - source.y) * sy,
                    rect.width * sx,
                    rect.height * sy,
                )
            };
            let region = self.region;
            let pixels = Rect::new(
                region.x as f32,
                region.y as f32,
                region.width as f32,
                region.height as f32,
            );
            return ImagePlacement {
                pattern: map(pixels),
                visible: self.clip_visible(map(source.intersect(pixels)).intersect(bounds)),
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
