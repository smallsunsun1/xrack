//! In-flow images are single text objects. Their bytes are supplied by the
//! application. No filesystem paths or network locations live in the value.
use super::{StyledText, StyledTextError};
use crate::{Image, ImageAsset, ImageFormat};
use std::{borrow::Cow, ops::Range, sync::Arc};

/// The object replacement character occupies exactly one editable grapheme.
pub const INLINE_OBJECT: &str = "\u{fffc}";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineImage(Arc<Picture>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Picture {
    float: Option<super::FloatSide>,
    alignment: Option<crate::TextVerticalAlignment>,
    source: Image,
    alt: String,
    width: u32,
    height: u32,
}

impl InlineImage {
    pub(super) fn valid_alt(alt: &str) -> bool {
        alt.len() <= 4096 && !alt.contains(char::is_control) && !alt.contains(INLINE_OBJECT)
    }
    /// Width and height are logical pixels. An animated source contributes
    /// its first frame. Inline objects never own a playback clock.
    pub fn new(
        source: Image,
        alt: impl Into<String>,
        width: f64,
        height: f64,
    ) -> Result<Self, StyledTextError> {
        let source = source.frame(0);
        let alt = alt.into();
        let asset = ImageAsset::from(source.clone());
        let pixels = asset.pixels().ok_or(StyledTextError::InvalidImage)?;
        if ![width, height]
            .into_iter()
            .all(|v| (1.0..=4096.0).contains(&v))
            || !Self::valid_alt(&alt)
            || pixels.size.contains(&0)
            || pixels.bytes.is_empty()
            || pixels.edges.is_some()
            || asset.sampling_region().is_some()
            || (pixels.format == ImageFormat::Rgba8
                && u64::from(pixels.size[0]) * u64::from(pixels.size[1])
                    != pixels.bytes.len() as u64 / 4)
            || (pixels.format == ImageFormat::Rgba8 && !pixels.bytes.len().is_multiple_of(4))
        {
            return Err(StyledTextError::InvalidImage);
        }
        Ok(Self(Arc::new(Picture {
            float: None,
            alignment: None,
            source,
            alt,
            width: (width * 64.).round() as u32,
            height: (height * 64.).round() as u32,
        })))
    }
    /// Floating pictures still occupy a document position. Only their
    /// visible bounds and the space available for surrounding lines change.
    pub fn with_float(mut self, side: Option<super::FloatSide>) -> Self {
        Arc::make_mut(&mut self.0).float = side;
        self
    }
    pub fn float(&self) -> Option<super::FloatSide> {
        self.0.float
    }
    pub fn advance(&self) -> f32 {
        if self.float().is_some() {
            0.
        } else {
            self.width()
        }
    }

    /// By default the object rests on the text baseline.
    pub fn with_alignment(mut self, alignment: Option<crate::TextVerticalAlignment>) -> Self {
        Arc::make_mut(&mut self.0).alignment = alignment;
        self
    }
    pub fn alignment(&self) -> Option<crate::TextVerticalAlignment> {
        self.0.alignment
    }
    pub fn bottom(&self, baseline: f32, height: f32) -> f32 {
        match self.alignment() {
            Some(crate::TextVerticalAlignment::Top) => self.height(),
            Some(crate::TextVerticalAlignment::Bottom) => height,
            Some(crate::TextVerticalAlignment::Center) => (height + self.height()) * 0.5,
            None => baseline,
        }
    }
    pub fn source(&self) -> &Image {
        &self.0.source
    }
    pub(super) fn alt_or<'a>(&'a self, missing: &'a str) -> &'a str {
        if self.alt().is_empty() {
            missing
        } else {
            self.alt()
        }
    }
    pub fn width(&self) -> f32 {
        self.0.width as f32 / 64.
    }
    pub fn height(&self) -> f32 {
        self.0.height as f32 / 64.
    }
    pub fn alt(&self) -> &str {
        &self.0.alt
    }
    #[doc(hidden)]
    pub fn retained_bytes(&self) -> usize {
        let bytes = if matches!(self.0.source, Image::Loaded(_)) {
            ImageAsset::from(self.0.source.clone())
                .pixels()
                .map_or(0, |data| data.bytes.len())
        } else {
            0
        };
        bytes
            .saturating_add(self.0.alt.len())
            .saturating_add(std::mem::size_of::<Picture>())
    }
}

/// UTF-8 byte offset of a validated replacement character and its asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledImage {
    pub start: usize,
    pub image: InlineImage,
}

impl StyledImage {
    pub fn end(&self) -> usize {
        self.start.saturating_add(INLINE_OBJECT.len())
    }
}

impl StyledText {
    /// Authored content for insert-formatted-text or with_fragment.
    pub fn from_inline_image(image: InlineImage) -> Self {
        Self::from_plain_text(INLINE_OBJECT)
            .with_inline_images(vec![StyledImage { start: 0, image }])
            .unwrap_or_default()
    }

    /// Invalid dynamic bindings fall back to the description without
    /// constructing an invalid object or resolving an external resource.
    #[doc(hidden)]
    pub fn image_or_alt(
        source: Image,
        alt: &str,
        width: crate::Length,
        height: crate::Length,
    ) -> Self {
        InlineImage::new(source, alt, width.0, height.0)
            .map_or_else(|_| Self::from_plain_text(alt), Self::from_inline_image)
    }

    pub fn inline_image_at(&self, offset: usize) -> Option<&InlineImage> {
        let entries = self.inline_images();
        let item = entries.get(entries.partition_point(|image| image.start < offset))?;
        (item.start == offset).then_some(&item.image)
    }
    pub fn plain_text_with_alternatives(&self) -> String {
        self.text_with_alternatives(0..self.text().len())
            .unwrap_or_default()
            .into_owned()
    }

    pub fn images_in(&self, range: Range<usize>) -> &[StyledImage] {
        let images = self.inline_images();
        let first = images.partition_point(|item| item.start < range.start);
        let rest = &images[first..];
        &rest[..rest.partition_point(|item| item.end() <= range.end)]
    }

    /// Text for external consumers, distinct from the offset-preserving
    /// editing string. A literal U+FFFC without an image is ordinary text.
    pub fn text_with_alternatives(&self, range: Range<usize>) -> Option<Cow<'_, str>> {
        self.replace_image_text(range, "")
    }

    /// The plain part of a clipboard pair needs evidence of each picture.
    /// An unlabelled object keeps its U+FFFC, even when selected alone.
    pub fn clipboard_text(&self, range: Range<usize>) -> Option<Cow<'_, str>> {
        self.replace_image_text(range, INLINE_OBJECT)
    }

    fn replace_image_text(&self, range: Range<usize>, missing: &str) -> Option<Cow<'_, str>> {
        let plain = self.text().get(range.clone())?;
        let images = self.images_in(range.clone());
        if images.is_empty() {
            return Some(Cow::Borrowed(plain));
        }
        let mut result = String::with_capacity(plain.len());
        let mut from = range.start;
        for item in images {
            result.push_str(&self.text()[from..item.start]);
            result.push_str(item.image.alt_or(missing));
            from = item.end();
        }
        result.push_str(&self.text()[from..range.end]);
        Some(Cow::Owned(result))
    }
}
