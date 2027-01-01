//! Data-only project and asset bundle readers. This layer has no dependency
//! on rendering, UI compilation, the asset server, or Studio.
mod archive;
pub(crate) mod bundle;
pub(crate) mod format;
mod source;

pub use archive::ProjectArchive;
#[cfg(feature = "render")]
pub(crate) use archive::directory;
pub use bundle::{BundleReader, CookIndex};
pub use source::Source;
