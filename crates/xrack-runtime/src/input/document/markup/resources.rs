//! A document is validated before a host sees any resources. Policy, asset
//! identity and fetching belong to the host. No step implicitly opens a URL.
use super::{
    DocumentBlockKind, DocumentError, ImageAsset, Import, Markup, Pending, PendingText, Result,
    RichDocument, StyledText,
};
use std::{collections::HashMap, hash::Hash};

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum DocumentMarkup {
    Html,
    Markdown,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum DocumentImages {
    /// U+FFFC participates in text flow, including links and table cells.
    Inline,
    /// Standalone images have their own document block IDs.
    Blocks,
}

/// One occurrence. Presentation belongs to that occurrence, even if its
/// decoded pixels are shared with another occurrence.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DocumentImageRequest<'a> {
    pub source: &'a str,
    pub alt: &'a str,
    pub size: [Option<f64>; 2],
    pub placement: DocumentImages,
}

impl DocumentImageRequest<'_> {
    /// Resolve relative references for a host that explicitly opts into
    /// same-origin HTTPS resources. This only produces a key. The host still
    /// controls allowable paths, fetches, redirects and decode limits.
    pub fn same_origin_https(&self, base: &str) -> std::result::Result<String, String> {
        let deny = || "Expected a same-origin HTTPS image".to_string();
        let base = url::Url::parse(base).map_err(|_| deny())?;
        let valid = |url: &url::Url| {
            url.scheme() == "https"
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
        };
        if !valid(&base) {
            return Err(deny());
        }
        let mut url = base.join(self.source).map_err(|_| deny())?;
        if !valid(&url) || base.origin() != url.origin() {
            return Err(deny());
        }
        url.set_fragment(None);
        Ok(url.to_string())
    }
}

enum Content {
    Inline(PendingText),
    Blocks(Vec<Pending>),
}

/// Validated markup with unresolved image slots.
pub struct DocumentImport(Content);

/// A preflighted list of distinct application keys in first-use order.
pub struct DocumentResources<K> {
    content: Content,
    keys: Vec<K>,
    slots: Vec<usize>,
}

impl DocumentImport {
    pub fn parse(source: &str, format: DocumentMarkup, images: DocumentImages) -> Result<Self> {
        let inline = images == DocumentImages::Inline;
        let mut input = match format {
            DocumentMarkup::Html => {
                let mut input = Import {
                    inline,
                    ..Default::default()
                };
                input.html(source)?;
                input
            }
            DocumentMarkup::Markdown => Import::parse_markdown(source, inline, false)?,
        };
        if inline {
            return Ok(Self(Content::Inline(input.pending_text()?)));
        }
        if !input.tags.is_empty()
            || !input.text.stack.is_empty()
            || input.text.active_link.is_some()
        {
            return Err(Markup("unclosed element"));
        }
        input.flush();
        let mut blocks = Vec::new();
        for part in input.blocks {
            match part {
                Pending::Text(text) => {
                    for block in RichDocument::from_styled_text(text)?.state.blocks {
                        let DocumentBlockKind::Paragraph(p) = block.kind else {
                            return Err(Markup("unexpected picture in paragraph"));
                        };
                        blocks.push(Pending::Text(p));
                    }
                }
                image @ Pending::Image { .. } => blocks.push(image),
            }
        }
        Ok(Self(Content::Blocks(blocks)))
    }

    pub fn images(&self) -> impl Iterator<Item = DocumentImageRequest<'_>> {
        let count = match &self.0 {
            Content::Inline(text) => text.images.len(),
            Content::Blocks(blocks) => blocks.len(),
        };
        (0..count).filter_map(|i| match &self.0 {
            Content::Inline(text) => {
                let data = &text.images[i];
                Some(DocumentImageRequest {
                    source: &data.source,
                    alt: &data.alt,
                    size: data.size,
                    placement: DocumentImages::Inline,
                })
            }
            Content::Blocks(blocks) => match &blocks[i] {
                Pending::Text(_) => None,
                Pending::Image { source, alt, size } => Some(DocumentImageRequest {
                    source,
                    alt,
                    size: *size,
                    placement: DocumentImages::Blocks,
                }),
            },
        })
    }

    /// Validate every occurrence before loading anything. A rejecting policy
    /// drops the incomplete plan. Equal keys share a single decoded asset.
    pub fn plan<K: Hash + Eq>(
        self,
        mut policy: impl FnMut(DocumentImageRequest<'_>) -> std::result::Result<K, String>,
    ) -> Result<DocumentResources<K>> {
        let mut unique = HashMap::new();
        let mut slots = Vec::new();
        for request in self.images() {
            let key = policy(request).map_err(DocumentError::Image)?;
            let index = unique.len();
            slots.push(*unique.entry(key).or_insert(index));
        }
        let mut keys = unique.into_iter().collect::<Vec<_>>();
        keys.sort_unstable_by_key(|(_, index)| *index);
        Ok(DocumentResources {
            content: self.0,
            keys: keys.into_iter().map(|(k, _)| k).collect(),
            slots,
        })
    }

    /// Use the exact source strings as application keys.
    pub fn source_keys(self) -> Result<DocumentResources<String>> {
        self.plan(|image| Ok(image.source.to_owned()))
    }
}

impl<K> DocumentResources<K> {
    /// The caller may fetch these asynchronously and supply a map lookup to
    /// finish the import. The loader runs exactly once per distinct key.
    pub fn keys(&self) -> &[K] {
        &self.keys
    }

    pub fn document(
        self,
        resolve: impl FnMut(&K) -> std::result::Result<ImageAsset, String>,
    ) -> Result<RichDocument> {
        let mut images = load(&self.keys, self.slots, resolve)?;
        match self.content {
            Content::Inline(text) => RichDocument::from_styled_text(text.resolve(|_| images())?),
            Content::Blocks(blocks) => {
                let mut content = Vec::with_capacity(blocks.len());
                for block in blocks {
                    content.push(match block {
                        Pending::Text(text) => DocumentBlockKind::Paragraph(text),
                        Pending::Image { alt, .. } => DocumentBlockKind::Image {
                            source: images().map_err(DocumentError::Image)?,
                            alt,
                        },
                    });
                }
                RichDocument::from_blocks(content)
            }
        }
    }

    pub fn styled_text(
        self,
        resolve: impl FnMut(&K) -> std::result::Result<ImageAsset, String>,
    ) -> Result<StyledText> {
        let Content::Inline(text) = self.content else {
            return Err(Markup("styled text requires inline images"));
        };
        let mut images = load(&self.keys, self.slots, resolve)?;
        text.resolve(|_| images())
    }
}

fn load<K>(
    keys: &[K],
    slots: Vec<usize>,
    mut resolve: impl FnMut(&K) -> std::result::Result<ImageAsset, String>,
) -> Result<impl FnMut() -> std::result::Result<ImageAsset, String>> {
    let assets = keys
        .iter()
        .map(|key| resolve(key).map_err(DocumentError::Image))
        .collect::<Result<Vec<_>>>()?;
    let mut slots = slots.into_iter();
    Ok(move || {
        slots
            .next()
            .and_then(|i| assets.get(i))
            .cloned()
            .ok_or_else(|| "Missing document image".to_owned())
    })
}
