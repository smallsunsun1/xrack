//! Typed document blocks shared by the Markdown reader and editing hosts.
use crate::{ImageAsset, StyledText, StyledTextError};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentBlockId(pub(super) u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentBlockKind {
    Paragraph(StyledText),
    Image { source: ImageAsset, alt: String },
}

#[derive(Clone, Debug)]
pub struct DocumentBlock {
    pub id: DocumentBlockId,
    pub kind: DocumentBlockKind,
}
#[derive(Debug, thiserror::Error)]
pub enum DocumentError {
    #[error("unknown document block")]
    UnknownBlock,
    #[error("position must refer to a grapheme boundary in a paragraph")]
    InvalidPosition,
    #[error("expected an image block")]
    ExpectedImage,
    #[error("a document paragraph cannot contain line breaks")]
    MultilineParagraph,
    #[error("document block IDs exhausted")]
    IdOverflow,
    #[error("unsupported or invalid document markup: {0}")]
    Markup(&'static str),
    #[error("could not load document image: {0}")]
    Image(String),
    #[error(transparent)]
    StyledText(#[from] StyledTextError),
}
