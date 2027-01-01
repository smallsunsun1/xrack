use crate::{ImageAnimation, ImageAsset, ImageFormat, LoadedAnimation, LoadedImage};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub enum Image {
    #[default]
    Empty,
    Embedded {
        format: ImageFormat,
        bytes: &'static [u8],
        size: [u32; 2],
    },
    Animated(&'static ImageAnimation),
    /// Runtime-loaded frames. Clones share the timeline and decoded assets.
    LoadedAnimation(LoadedAnimation),
    Loaded(LoadedImage),
    NineSliced {
        format: ImageFormat,
        bytes: &'static [u8],
        size: [u32; 2],
        edges: NineSlice,
    },
}

/// Source edge widths in pixels, clockwise from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NineSlice {
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub left: u32,
}

impl NineSlice {
    pub fn fits(self, [width, height]: [u32; 2]) -> bool {
        self.left.saturating_add(self.right) < width
            && self.top.saturating_add(self.bottom) < height
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("nine-slice edges must leave a nonempty center in the source image")]
pub struct InvalidNineSlice;

impl PartialEq for Image {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Empty, Self::Empty) => true,
            (
                Self::Embedded {
                    format: a,
                    bytes: b,
                    size: c,
                },
                Self::Embedded {
                    format: x,
                    bytes: y,
                    size: z,
                },
            ) => (a, b, c) == (x, y, z),
            (
                Self::NineSliced {
                    format: a,
                    bytes: b,
                    size: c,
                    edges: d,
                },
                Self::NineSliced {
                    format: w,
                    bytes: x,
                    size: y,
                    edges: z,
                },
            ) => (a, b, c, d) == (w, x, y, z),
            (Self::Animated(left), Self::Animated(right)) => left == right,
            (Self::LoadedAnimation(left), Self::LoadedAnimation(right)) => left == right,
            (Self::Animated(embedded), Self::LoadedAnimation(loaded))
            | (Self::LoadedAnimation(loaded), Self::Animated(embedded)) => {
                embedded.matches_loaded(loaded)
            }
            (Self::Loaded(left), Self::Loaded(right)) => left == right,
            (Self::Loaded(_), _) | (_, Self::Loaded(_)) => {
                ImageAsset::from(self.clone()) == ImageAsset::from(other.clone())
            }
            _ => false,
        }
    }
}

impl Eq for Image {}

impl Image {
    pub fn size(&self) -> [u32; 2] {
        match self {
            Self::Loaded(image) => image.size(),
            Self::Empty => [0, 0],
            Self::Animated(animation) => animation.size(),
            Self::LoadedAnimation(animation) => animation.size,
            Self::Embedded { size, .. } | Self::NineSliced { size, .. } => *size,
        }
    }

    pub fn frame_count(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Animated(animation) => animation.frame_count(),
            Self::LoadedAnimation(animation) => animation.frames.len(),
            _ => 1,
        }
    }

    pub fn frame(self, index: usize) -> Self {
        match self {
            Self::Animated(animation) => animation.frame(index),
            Self::LoadedAnimation(animation) => animation
                .frames
                .get(index)
                .or_else(|| animation.frames.first())
                .map_or(Self::Empty, |(_, image)| Self::Loaded(image.clone())),
            _ => self,
        }
    }

    pub fn with_nine_slice(self, edges: NineSlice) -> Result<Self, InvalidNineSlice> {
        match self {
            Self::Embedded {
                format,
                bytes,
                size,
            }
            | Self::NineSliced {
                format,
                bytes,
                size,
                ..
            } if edges.fits(size) => Ok(Self::NineSliced {
                format,
                bytes,
                size,
                edges,
            }),
            Self::Loaded(image) => image.with_nine_slice(edges).map(Self::Loaded),
            _ => Err(InvalidNineSlice),
        }
    }
}

/// Immutable font data shared by scenes from the same generated UI library.
pub struct EmbeddedFonts(&'static [&'static [u8]]);

impl EmbeddedFonts {
    pub const fn new(fonts: &'static [&'static [u8]]) -> Self {
        Self(fonts)
    }

    pub fn sources(&self) -> &'static [&'static [u8]] {
        self.0
    }
}

impl PartialEq for EmbeddedFonts {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for EmbeddedFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmbeddedFonts")
            .field("count", &self.0.len())
            .finish()
    }
}

/// Owned font data shared by the roots of an interpreted UI.
#[derive(Clone)]
pub struct LoadedFonts(Arc<Vec<Arc<Vec<u8>>>>);

impl LoadedFonts {
    pub fn new(fonts: Vec<Vec<u8>>) -> Self {
        Self(Arc::new(fonts.into_iter().map(Arc::new).collect()))
    }

    pub fn sources(&self) -> &[Arc<Vec<u8>>] {
        &self.0
    }
}

impl std::fmt::Debug for LoadedFonts {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output
            .debug_struct("LoadedFonts")
            .field("count", &self.0.len())
            .finish()
    }
}

impl PartialEq for LoadedFonts {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
