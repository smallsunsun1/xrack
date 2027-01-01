use crate::{Image, ImageFormat, LoadedAnimation};

/// A composited frame and its exclusive end on the source's timeline.
#[derive(Debug, PartialEq, Eq)]
pub struct ImageAnimationFrame {
    pub end_ms: u32,
    pub png: &'static [u8],
}

/// Immutable, compiler-prepared frames shared by every use of an image.
#[derive(Debug)]
pub struct ImageAnimation {
    size: [u32; 2],
    pub(super) frames: &'static [ImageAnimationFrame],
    pub(super) plays: u32,
}

impl ImageAnimation {
    #[doc(hidden)]
    pub const fn new(size: [u32; 2], frames: &'static [ImageAnimationFrame], plays: u32) -> Self {
        Self {
            size,
            frames,
            plays,
        }
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn frame(&self, index: usize) -> Image {
        self.frames
            .get(index)
            .or_else(|| self.frames.first())
            .map_or(Image::Empty, |frame| Image::Embedded {
                format: ImageFormat::Png,
                bytes: frame.png,
                size: self.size,
            })
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    #[doc(hidden)]
    pub fn frames(&self) -> impl ExactSizeIterator<Item = (u32, &[u8])> {
        self.frames.iter().map(|frame| (frame.end_ms, frame.png))
    }

    pub(crate) fn matches_loaded(&self, other: &LoadedAnimation) -> bool {
        self.size == other.size && self.plays == other.plays && self.frames().eq(other.frames())
    }
}

impl PartialEq for ImageAnimation {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
            || (self.size == other.size && self.plays == other.plays && self.frames == other.frames)
    }
}

impl Eq for ImageAnimation {}
