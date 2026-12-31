//! One self-contained document schema for paragraphs, tables and pictures.
//! Blocks and inline illustrations reference the same PNG asset array.
//! Decode and validate the complete replacement before touching a live editor.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageDecoder, ImageFormat as Codec, ImageReader};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Cursor, Read, Write},
    path::{Component, Path},
};
use xrack::{
    Color, DocumentBlockKind, ImageAsset, ImageFormat, LoadedImage, RichDocument, StyledLink,
    StyledRun, StyledText, TextStyle,
};

const DOCUMENT_BYTES: usize = 64 << 20;
const MARKUP_BYTES: usize = 8 << 20;
const PICTURE_BYTES: usize = 16 << 20;
const MAX_EDGE: u32 = 4096;
const MAX_PIXELS: u64 = 16 << 20;
const MAX_IMAGES: usize = 128;
const MAX_ALT: usize = 4096;

const DOCUMENT_VERSION: u32 = 6;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlockFile {
    version: u32,
    assets: Vec<String>,
    blocks: Vec<Block>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Block {
    Paragraph(Formatted),
    Image { alt: String, asset: usize },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Formatted {
    text: String,
    runs: Vec<Run>,
    links: Vec<(usize, usize, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    anchors: Vec<(usize, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    paragraphs: Vec<ParagraphRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    inline_images: Vec<InlineEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InlineEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    vertical: Option<Vertical>,
    #[serde(skip_serializing_if = "Option::is_none")]
    float: Option<Side>,
    start: usize,
    asset: usize,
    width: f64,
    height: f64,
    alt: String,
}

impl InlineEntry {
    fn decode(self, images: &[xrack::Image]) -> io::Result<xrack::StyledImage> {
        let image = images
            .get(self.asset)
            .ok_or_else(|| io::Error::other("Unknown inline image index"))?;
        Ok(xrack::StyledImage {
            start: self.start,
            image: xrack::InlineImage::new(image.clone(), self.alt, self.width, self.height)
                .map_err(io::Error::other)?
                .with_alignment(self.vertical.map(Vertical::decode))
                .with_float(self.float.map(Side::decode)),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    Left,
    Right,
}

impl Side {
    fn encode(side: xrack::FloatSide) -> Self {
        match side {
            xrack::FloatSide::Left => Self::Left,
            xrack::FloatSide::Right => Self::Right,
        }
    }

    fn decode(self) -> xrack::FloatSide {
        match self {
            Self::Left => xrack::FloatSide::Left,
            Self::Right => xrack::FloatSide::Right,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BreakEntry {
    before: bool,
    after: bool,
}

impl BreakEntry {
    fn encode(policy: xrack::PageBreaks) -> Option<Self> {
        let xrack::PageBreaks { before, after } = policy;
        (before || after).then_some(Self { before, after })
    }

    fn decode(self) -> xrack::PageBreaks {
        xrack::PageBreaks {
            before: self.before,
            after: self.after,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Vertical {
    Top,
    Center,
    Bottom,
}
impl Vertical {
    fn encode(v: xrack::TextVerticalAlignment) -> Self {
        match v {
            xrack::TextVerticalAlignment::Top => Self::Top,
            xrack::TextVerticalAlignment::Center => Self::Center,
            xrack::TextVerticalAlignment::Bottom => Self::Bottom,
        }
    }
    fn decode(self) -> xrack::TextVerticalAlignment {
        match self {
            Self::Top => xrack::TextVerticalAlignment::Top,
            Self::Center => xrack::TextVerticalAlignment::Center,
            Self::Bottom => xrack::TextVerticalAlignment::Bottom,
        }
    }
}

#[derive(Default)]
struct DocumentAssets {
    indices: std::collections::HashMap<ImageKey, usize>,
    png: Vec<String>,
    budget: ImageBudget,
}

impl DocumentAssets {
    fn index(&mut self, asset: &ImageAsset) -> io::Result<usize> {
        let index = match self.indices.entry(image_key(asset)?) {
            std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                self.budget.add(asset.size())?;
                let index = self.png.len();
                self.png.push(encode_png(asset)?);
                entry.insert(index);
                index
            }
        };
        Ok(index)
    }
    fn record(&mut self, item: &xrack::StyledImage) -> io::Result<InlineEntry> {
        let index = self.index(&ImageAsset::from(item.image.source().clone()))?;
        Ok(InlineEntry {
            start: item.start,
            asset: index,
            width: item.image.width().into(),
            height: item.image.height().into(),
            alt: item.image.alt().to_owned(),
            vertical: item.image.alignment().map(Vertical::encode),
            float: item.image.float().map(Side::encode),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ParagraphRange {
    start: usize,
    end: usize,
    style: ParagraphEntry,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ParagraphEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    list_style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rule_width: Option<WidthEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    alignment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    direction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    heading: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    list: Option<ListEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cell: Option<CellEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space_before: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space_after: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    margin_left: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    margin_right: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_line_indent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    line_height_px: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    line_height_scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quote_depth: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    no_wrap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_breaks: Option<BreakEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rule: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    background: Option<u32>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CellEntry {
    depth: u8,
    vertical: Vertical,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    background: Option<u32>,
    row: u16,
    column: u16,
    rows: u16,
    columns: u16,
    header: bool,
    row_span: u16,
    column_span: u16,
    ordinal: u16,
    anchors: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    width: Option<WidthEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    padding: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    borders: Option<[BorderEntry; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    table_width: Option<WidthEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    table_padding: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    table_spacing: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    table_border: Option<BorderEntry>,
    collapsed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    float: Option<Side>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_breaks: Option<BreakEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BorderEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<String>,
}

impl BorderEntry {
    fn encode(value: xrack::TableBorder) -> Self {
        Self {
            width: value.width.map(|v| f64::from(v.pixels())),
            color: value.color.map(|v| v.0),
            style: value.style.map(|v| v.css().into()),
        }
    }

    fn decode(self) -> io::Result<xrack::TableBorder> {
        Ok(xrack::TableBorder {
            width: self
                .width
                .map(|v| {
                    xrack::ParagraphSpace::from_pixels(v)
                        .ok_or_else(|| io::Error::other("Invalid border width"))
                })
                .transpose()?,
            color: self.color.map(xrack::Color),
            style: self
                .style
                .map(|v| {
                    xrack::TableBorderStyle::parse(&v)
                        .ok_or_else(|| io::Error::other("Invalid border style"))
                })
                .transpose()?,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WidthEntry {
    Pixels(u16),
    BasisPoints(u16),
}
impl WidthEntry {
    fn decode(width: Option<Self>) -> xrack::TableWidth {
        match width {
            None => xrack::TableWidth::Auto,
            Some(Self::Pixels(px)) => xrack::TableWidth::Pixels(px),
            Some(Self::BasisPoints(n)) => xrack::TableWidth::Percent(n),
        }
    }
    fn encode(width: xrack::TableWidth) -> Option<Self> {
        match width {
            xrack::TableWidth::Auto => None,
            xrack::TableWidth::Pixels(px) => Some(Self::Pixels(px)),
            xrack::TableWidth::Percent(n) => Some(Self::BasisPoints(n)),
        }
    }
}
impl CellEntry {
    fn decode(self) -> io::Result<xrack::TableCell> {
        let space = |v| {
            xrack::ParagraphSpace::from_pixels(v)
                .ok_or_else(|| io::Error::other("Invalid cell dimension"))
        };
        let meta = xrack::TableCell {
            depth: self.depth,
            row: self.row,
            column: self.column,
            rows: self.rows,
            columns: self.columns,
            header: self.header,
            row_span: self.row_span,
            column_span: self.column_span,
            ordinal: self.ordinal,
            anchors: self.anchors,
            table: xrack::TableFormat {
                width: WidthEntry::decode(self.table_width),
                spacing: space(self.table_spacing.unwrap_or_default())?,
                padding: self.table_padding.map(space).transpose()?,
                border: self
                    .table_border
                    .map(BorderEntry::decode)
                    .transpose()?
                    .unwrap_or_default(),
                collapsed: self.collapsed,
                float: self.float.map(Side::decode),
                page_breaks: self.page_breaks.map(BreakEntry::decode).unwrap_or_default(),
            },
            format: xrack::TableCellFormat {
                vertical: self.vertical.decode(),
                background: self.background.map(xrack::Color),
                width: WidthEntry::decode(self.width),
                padding: match self.padding {
                    Some([t, r, b, l]) => Some([space(t)?, space(r)?, space(b)?, space(l)?]),
                    None => None,
                },
                borders: match self.borders {
                    None => Default::default(),
                    Some([t, r, b, l]) => [t.decode()?, r.decode()?, b.decode()?, l.decode()?],
                },
            },
        };
        if !meta.is_valid() {
            return Err(io::Error::other("Invalid table cell"));
        }
        Ok(meta)
    }
    fn encode(c: xrack::TableCell) -> Self {
        let space = |p: xrack::ParagraphSpace| f64::from(p.pixels());
        Self {
            depth: c.depth,
            vertical: Vertical::encode(c.format.vertical),
            background: c.format.background.map(|v| v.0),
            row: c.row,
            column: c.column,
            rows: c.rows,
            columns: c.columns,
            header: c.header,
            row_span: c.row_span,
            column_span: c.column_span,
            ordinal: c.ordinal,
            anchors: c.anchors,
            table_width: WidthEntry::encode(c.table.width),
            table_spacing: (c.table.spacing.pixels() > 0.).then(|| space(c.table.spacing)),
            table_padding: c.table.padding.map(space),
            table_border: (c.table.border != xrack::TableBorder::default())
                .then(|| BorderEntry::encode(c.table.border)),
            collapsed: c.table.collapsed,
            float: c.table.float.map(Side::encode),
            page_breaks: BreakEntry::encode(c.table.page_breaks),
            width: WidthEntry::encode(c.format.width),
            padding: c.format.padding.map(|s| s.map(space)),
            borders: (c.format.borders != [xrack::TableBorder::default(); 4])
                .then(|| c.format.borders.map(BorderEntry::encode)),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum ListEntry {
    Bullet { depth: u8 },
    Numbered { depth: u8, start: Option<u32> },
    Task { depth: u8, checked: bool },
}

impl ListEntry {
    fn decode(self) -> xrack::ListItem {
        use xrack::ListKind;
        let (depth, kind) = match self {
            Self::Bullet { depth } => (depth, ListKind::Bullet),
            Self::Numbered { depth, start } => (depth, ListKind::Numbered { start }),
            Self::Task { depth, checked } => (depth, ListKind::Task { checked }),
        };
        xrack::ListItem { depth, kind }
    }
    fn encode(item: xrack::ListItem) -> Self {
        let depth = item.depth;
        match item.kind {
            xrack::ListKind::Bullet => Self::Bullet { depth },
            xrack::ListKind::Numbered { start } => Self::Numbered { depth, start },
            xrack::ListKind::Task { checked } => Self::Task { depth, checked },
        }
    }
}

impl ParagraphEntry {
    fn decode(self) -> io::Result<xrack::ParagraphStyle> {
        use xrack::TextHorizontalAlignment::*;
        let alignment = match self.alignment.as_deref() {
            None => None,
            Some("left") => Some(Left),
            Some("right") => Some(Right),
            Some("center") => Some(Center),
            Some("start") => Some(Start),
            Some("end") => Some(End),
            Some("justify") => Some(Justify),
            _ => return Err(io::Error::other("Unknown paragraph alignment")),
        };
        let heading = self
            .heading
            .map(|n| {
                xrack::HeadingLevel::new(n.into())
                    .ok_or_else(|| io::Error::other("Heading level must be 1 to 6"))
            })
            .transpose()?;
        let space = |pixels: Option<f64>| {
            xrack::ParagraphSpace::from_pixels(pixels.unwrap_or_default()).ok_or_else(|| {
                io::Error::other("Paragraph spacing must be 0 to 512 logical pixels")
            })
        };
        Ok(xrack::ParagraphStyle {
            alignment,
            direction: match self.direction.as_deref() {
                None => None,
                Some("ltr") => Some(xrack::LayoutDirection::LeftToRight),
                Some("rtl") => Some(xrack::LayoutDirection::RightToLeft),
                _ => return Err(io::Error::other("Unknown paragraph direction")),
            },
            heading,
            list: self.list.map(ListEntry::decode),
            list_style: self
                .list_style
                .map(|v| {
                    xrack::ListStyle::parse(&v)
                        .ok_or_else(|| io::Error::other("Invalid list marker"))
                })
                .transpose()?
                .unwrap_or_default(),
            rule_width: WidthEntry::decode(self.rule_width),
            cell: self.cell.map(CellEntry::decode).transpose()?,
            space_before: space(self.space_before)?,
            space_after: space(self.space_after)?,
            margin_left: space(self.margin_left)?,
            margin_right: space(self.margin_right)?,
            first_line_indent: xrack::TextDistance::from_pixels(
                self.first_line_indent.unwrap_or_default(),
            )
            .ok_or_else(|| io::Error::other("Invalid first line indent"))?,
            quote_depth: self.quote_depth.unwrap_or(0),
            no_wrap: self.no_wrap.unwrap_or(false),
            page_breaks: self.page_breaks.map(BreakEntry::decode).unwrap_or_default(),
            background: self.background.map(xrack::Color),
            rule: self.rule.unwrap_or(false),
            line_height: match (self.line_height_px, self.line_height_scale) {
                (None, None) => xrack::ParagraphLineHeight::Natural,
                (Some(px), None) => xrack::ParagraphLineHeight::Fixed(
                    xrack::InlineFontSize::from_pixels(px)
                        .ok_or_else(|| io::Error::other("Invalid line height"))?,
                ),
                (None, Some(factor)) => xrack::ParagraphLineHeight::Multiple(
                    xrack::LineScale::new(factor)
                        .ok_or_else(|| io::Error::other("Invalid line height factor"))?,
                ),
                _ => return Err(io::Error::other("Multiple line heights")),
            },
        })
    }
    fn encode(value: xrack::ParagraphStyle) -> Self {
        use xrack::TextHorizontalAlignment::*;
        let alignment = value.alignment.map(|v| {
            match v {
                Left => "left",
                Right => "right",
                Center => "center",
                Start => "start",
                End => "end",
                Justify => "justify",
            }
            .into()
        });
        Self {
            alignment,
            direction: value.direction.map(|dir| match dir {
                xrack::LayoutDirection::LeftToRight => "ltr".into(),
                xrack::LayoutDirection::RightToLeft => "rtl".into(),
            }),
            heading: value.heading.map(|level| level.number()),
            list: value.list.map(ListEntry::encode),
            list_style: value.list_style.html().map(String::from),
            rule_width: WidthEntry::encode(value.rule_width),
            cell: value.cell.map(CellEntry::encode),
            margin_left: (value.margin_left.pixels() > 0.)
                .then(|| value.margin_left.pixels().into()),
            margin_right: (value.margin_right.pixels() > 0.)
                .then(|| value.margin_right.pixels().into()),
            first_line_indent: (value.first_line_indent.pixels() != 0.)
                .then(|| value.first_line_indent.pixels().into()),
            quote_depth: (value.quote_depth > 0).then_some(value.quote_depth),
            no_wrap: value.no_wrap.then_some(true),
            page_breaks: BreakEntry::encode(value.page_breaks),
            rule: value.rule.then_some(true),
            background: value.background.map(|c| c.0),
            line_height_px: match value.line_height {
                xrack::ParagraphLineHeight::Fixed(px) => Some(px.pixels().into()),
                _ => None,
            },
            line_height_scale: match value.line_height {
                xrack::ParagraphLineHeight::Multiple(factor) => {
                    Some(f64::from(factor.units()) / 1000.)
                }
                _ => None,
            },
            space_before: (value.space_before.pixels() > 0.)
                .then(|| value.space_before.pixels().into()),
            space_after: (value.space_after.pixels() > 0.)
                .then(|| value.space_after.pixels().into()),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    start: usize,
    end: usize,
    bold: bool,
    italic: bool,
    underline: bool,
    #[serde(default)]
    overline: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    font_scale: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transform: Option<String>,
    strikethrough: bool,
    monospace: bool,
    color: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    background: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    font_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    baseline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    font_weight: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    word_spacing: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    letter_spacing: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    font_features: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    font_variations: Option<String>,
}

impl Formatted {
    fn decode(self, assets: &[xrack::Image]) -> io::Result<StyledText> {
        let images = self
            .inline_images
            .into_iter()
            .map(|item| item.decode(assets))
            .collect::<io::Result<Vec<_>>>()?;
        let runs = self
            .runs
            .into_iter()
            .map(|r| {
                Ok(StyledRun {
                    start: r.start,
                    end: r.end,
                    style: TextStyle {
                        bold: r.bold,
                        font_weight: r
                            .font_weight
                            .map(|n| {
                                xrack::InlineFontWeight::new(n)
                                    .filter(|w| (w.value() >= 600) == r.bold)
                                    .ok_or_else(|| io::Error::other("Invalid font weight"))
                            })
                            .transpose()?,
                        word_spacing: r
                            .word_spacing
                            .map(|n| {
                                xrack::TextDistance::from_pixels(n)
                                    .ok_or_else(|| io::Error::other("Invalid word spacing"))
                            })
                            .transpose()?,
                        letter_spacing: r
                            .letter_spacing
                            .map(|n| {
                                xrack::TextDistance::from_pixels(n)
                                    .ok_or_else(|| io::Error::other("Invalid letter spacing"))
                            })
                            .transpose()?,
                        font_features: r
                            .font_features
                            .map(|s| {
                                xrack::OpenTypeFeatures::parse(&s)
                                    .ok_or_else(|| io::Error::other("Invalid OpenType features"))
                            })
                            .transpose()?,
                        font_variations: r
                            .font_variations
                            .map(|s| {
                                xrack::FontVariations::parse(&s)
                                    .ok_or_else(|| io::Error::other("Invalid font variation axes"))
                            })
                            .transpose()?,
                        italic: r.italic,
                        underline: r.underline,
                        overline: r.overline,
                        transform: r
                            .transform
                            .map(|name| {
                                xrack::TextTransform::from_css(&name)
                                    .ok_or_else(|| io::Error::other("Invalid case transform"))
                            })
                            .transpose()?
                            .unwrap_or_default(),
                        font_scale: r
                            .font_scale
                            .map(|v| {
                                if r.font_size.is_some() {
                                    return Err(io::Error::other("Multiple font sizes"));
                                }
                                xrack::LineScale::new(v)
                                    .ok_or_else(|| io::Error::other("Invalid relative font size"))
                            })
                            .transpose()?,
                        strikethrough: r.strikethrough,
                        monospace: r.monospace,
                        color: r.color.map(Color),
                        background: r.background.map(Color),
                        font_family: r
                            .font_family
                            .map(|family| {
                                xrack::FontFamilyName::new(&family)
                                    .ok_or_else(|| io::Error::other("Invalid inline font family"))
                            })
                            .transpose()?,
                        font_size: r
                            .font_size
                            .map(|size| {
                                xrack::InlineFontSize::from_pixels(size.into())
                                    .ok_or_else(|| io::Error::other("Invalid inline font size"))
                            })
                            .transpose()?,
                        baseline: match r.baseline.as_deref() {
                            None | Some("normal") => xrack::TextBaseline::Normal,
                            Some("subscript") => xrack::TextBaseline::Subscript,
                            Some("superscript") => xrack::TextBaseline::Superscript,
                            _ => return Err(io::Error::other("Unknown baseline position")),
                        },
                    },
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        let links = self
            .links
            .into_iter()
            .map(|(start, end, href)| StyledLink {
                start,
                end,
                href: href.into(),
            })
            .collect();
        let paragraphs = self
            .paragraphs
            .into_iter()
            .map(|p| {
                Ok(xrack::StyledParagraph {
                    start: p.start,
                    end: p.end,
                    style: p.style.decode()?,
                })
            })
            .collect::<io::Result<_>>()?;
        let anchors = self
            .anchors
            .into_iter()
            .map(|(start, name)| xrack::StyledAnchor {
                start,
                name: name.into(),
            })
            .collect();
        StyledText::from_parts(self.text, runs, links)
            .and_then(|value| value.with_anchors(anchors))
            .and_then(|value| value.with_block_paragraphs(paragraphs))
            .and_then(|value| value.with_inline_images(images))
            .map_err(io::Error::other)
    }
    fn encode(styled: &StyledText, assets: &mut DocumentAssets) -> io::Result<Self> {
        Ok(Self {
            text: styled.text().to_owned(),
            inline_images: styled
                .inline_images()
                .iter()
                .map(|item| assets.record(item))
                .collect::<io::Result<_>>()?,
            paragraphs: styled
                .paragraphs()
                .iter()
                .map(|p| ParagraphRange {
                    start: p.start,
                    end: p.end,
                    style: ParagraphEntry::encode(p.style),
                })
                .collect(),
            runs: styled
                .runs()
                .iter()
                .map(|r| Run {
                    start: r.start,
                    end: r.end,
                    bold: r.style.bold,
                    font_weight: r.style.font_weight.map(|n| n.value()),
                    word_spacing: r.style.word_spacing.map(|n| n.pixels().into()),
                    letter_spacing: r.style.letter_spacing.map(|n| n.pixels().into()),
                    font_features: r.style.font_features.as_ref().map(ToString::to_string),
                    font_variations: r.style.font_variations.as_ref().map(ToString::to_string),
                    italic: r.style.italic,
                    underline: r.style.underline,
                    overline: r.style.overline,
                    transform: (r.style.transform != xrack::TextTransform::None)
                        .then(|| r.style.transform.css().to_owned()),
                    font_scale: r.style.font_scale.map(|v| f64::from(v.factor())),
                    strikethrough: r.style.strikethrough,
                    monospace: r.style.monospace,
                    color: r.style.color.map(|c| c.0),
                    background: r.style.background.map(|c| c.0),
                    font_family: r
                        .style
                        .font_family
                        .as_ref()
                        .map(|family| family.as_str().to_owned()),
                    font_size: r.style.font_size.map(|size| size.pixels()),
                    baseline: match r.style.baseline {
                        xrack::TextBaseline::Normal => None,
                        xrack::TextBaseline::Superscript => Some("superscript".into()),
                        xrack::TextBaseline::Subscript => Some("subscript".into()),
                    },
                })
                .collect(),
            anchors: styled
                .anchors()
                .iter()
                .map(|a| (a.start, a.name.to_string()))
                .collect(),
            links: styled
                .links()
                .iter()
                .map(|l| (l.start, l.end, l.href.to_string()))
                .collect(),
        })
    }
}

fn bounded_file(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let source = fs::File::open(path)?;
    let meta = source.metadata()?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return Err(io::Error::other(
            "Expected a regular file within the size limit",
        ));
    }
    let mut bytes = Vec::new();
    source.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other("File exceeds the size limit"));
    }
    Ok(bytes)
}

#[derive(Default)]
struct ImageBudget {
    count: usize,
    pixels: u64,
}

impl ImageBudget {
    fn add(&mut self, [width, height]: [u32; 2]) -> io::Result<()> {
        if !(1..=MAX_EDGE).contains(&width) || !(1..=MAX_EDGE).contains(&height) {
            return Err(io::Error::other(
                "Image dimensions must be between 1 and 4096 pixels",
            ));
        }
        let pixels = u64::from(width) * u64::from(height);
        if self.count >= MAX_IMAGES || self.pixels + pixels > MAX_PIXELS {
            return Err(io::Error::other(
                "Too many images or decoded pixels in the document",
            ));
        }
        self.count += 1;
        self.pixels += pixels;
        Ok(())
    }

    fn decode(&mut self, bytes: &[u8], embedded: bool) -> io::Result<ImageAsset> {
        let format = image::guess_format(bytes).map_err(io::Error::other)?;
        if !(format == Codec::Png || (!embedded && format == Codec::Jpeg)) {
            return Err(io::Error::other("Expected a PNG or JPEG image"));
        }
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_EDGE);
        limits.max_image_height = Some(MAX_EDGE);
        limits.max_alloc = Some(128 << 20);
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(io::Error::other)?;
        let (width, height) = decoder.dimensions();
        self.add([width, height])?;
        let orientation = decoder.orientation().map_err(io::Error::other)?;
        let mut picture = DynamicImage::from_decoder(decoder).map_err(io::Error::other)?;
        picture.apply_orientation(orientation);
        let raster = picture.into_rgba8();
        LoadedImage::from_rgba8([raster.width(), raster.height()], raster.into_raw())
            .map(ImageAsset::Loaded)
            .ok_or_else(|| io::Error::other("Invalid decoded image"))
    }
}

fn encode_png(asset: &ImageAsset) -> io::Result<String> {
    let image = asset
        .pixels()
        .filter(|p| p.edges.is_none())
        .ok_or_else(|| io::Error::other("Save requires static pictures"))?;
    let mut raster;
    let bytes = match image.format {
        ImageFormat::Rgba8 => image.bytes,
        ImageFormat::Png | ImageFormat::Svg => {
            raster = if image.format == ImageFormat::Png {
                xrack::assets::decode_png(image.bytes)
            } else {
                xrack::assets::rasterize_svg(image.bytes, image.size)
            }
            .map_err(io::Error::other)?;
            if image.format == ImageFormat::Svg {
                xrack::assets::unpremultiply_rgba(&mut raster.rgba);
            }
            if raster.size != image.size {
                return Err(io::Error::other("Mismatched image dimensions"));
            }
            &raster.rgba[..]
        }
    };
    if u64::from(image.size[0]) * u64::from(image.size[1]) * 4 != bytes.len() as u64 {
        return Err(io::Error::other("Mismatched RGBA dimensions"));
    }
    let mut buffer = Cursor::new(Vec::new());
    image::write_buffer_with_format(
        &mut buffer,
        bytes,
        image.size[0],
        image.size[1],
        image::ExtendedColorType::Rgba8,
        Codec::Png,
    )
    .map_err(io::Error::other)?;
    Ok(STANDARD.encode(buffer.into_inner()))
}

pub fn check_alt(alt: &str) -> io::Result<()> {
    if alt.len() > MAX_ALT || alt.contains('\0') {
        return Err(io::Error::other(
            "Invalid image description or more than 4096 UTF-8 bytes",
        ));
    }
    Ok(())
}

type ImageKey = (xrack::ImageIdentity, ImageFormat, [u32; 2], usize);

fn image_key(asset: &ImageAsset) -> io::Result<ImageKey> {
    let pixels = asset
        .pixels()
        .ok_or_else(|| io::Error::other("Missing image pixels"))?;
    Ok((
        pixels.identity,
        pixels.format,
        pixels.size,
        pixels.bytes.len(),
    ))
}

fn count_image(
    asset: &ImageAsset,
    seen: &mut std::collections::HashSet<ImageKey>,
    budget: &mut ImageBudget,
) -> io::Result<()> {
    if seen.insert(image_key(asset)?) {
        budget.add(asset.size())?;
    }
    Ok(())
}

/// A FileDialog choice authorizes this one image. Markup references use a
/// narrower path policy and cannot ask the host to load arbitrary files.
pub fn picture(path: &Path, current: &RichDocument) -> io::Result<ImageAsset> {
    let mut budget = ImageBudget::default();
    let mut seen = std::collections::HashSet::new();
    for block in current.blocks() {
        match &block.kind {
            DocumentBlockKind::Image { source, .. } => count_image(source, &mut seen, &mut budget)?,
            DocumentBlockKind::Paragraph(text) => {
                for item in text.inline_images() {
                    count_image(
                        &ImageAsset::from(item.image.source().clone()),
                        &mut seen,
                        &mut budget,
                    )?;
                }
            }
        }
    }
    budget.decode(&bounded_file(path, PICTURE_BYTES)?, false)
}

#[derive(Hash, Eq, PartialEq)]
enum PictureKey {
    Embedded(String),
    Local(std::path::PathBuf),
}

fn picture_path(directory: &Path, name: &str) -> io::Result<std::path::PathBuf> {
    let bad = || io::Error::other("Use a relative image path inside the document folder");
    let relative = Path::new(name);
    if relative.has_root() || name.contains(['\\', ':', '\0', '?', '#']) {
        return Err(bad());
    }
    let mut path = directory.to_owned();
    for component in relative.components() {
        match component {
            Component::Normal(name) => path.push(name),
            Component::CurDir => continue,
            _ => return Err(bad()),
        }
        let meta = path.symlink_metadata()?;
        if meta.is_symlink() || !(meta.is_dir() || meta.is_file()) {
            return Err(bad());
        }
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
            return Err(bad());
        }
    }
    let file = path.canonicalize()?;
    if !file.is_file() || !file.starts_with(directory) {
        return Err(bad());
    }
    Ok(file)
}

fn decode_document(data: &str) -> io::Result<RichDocument> {
    let file: BlockFile = serde_json::from_str(data)?;
    if file.version != DOCUMENT_VERSION {
        return Err(io::Error::other(format!(
            "Unsupported .xrdoc version {} (expected {DOCUMENT_VERSION})",
            file.version
        )));
    }
    if file.assets.len() > MAX_IMAGES {
        return Err(io::Error::other("Too many document images"));
    }
    let mut budget = ImageBudget::default();
    let assets = file
        .assets
        .into_iter()
        .map(|png| {
            let bytes = STANDARD.decode(png).map_err(io::Error::other)?;
            budget.decode(&bytes, true).map(xrack::Image::from)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let blocks = file
        .blocks
        .into_iter()
        .map(|block| match block {
            Block::Paragraph(text) => text.decode(&assets).map(DocumentBlockKind::Paragraph),
            Block::Image { asset, alt } => {
                check_alt(&alt)?;
                let source = assets
                    .get(asset)
                    .ok_or_else(|| io::Error::other("Unknown image asset"))?
                    .clone()
                    .into();
                Ok(DocumentBlockKind::Image { source, alt })
            }
        })
        .collect::<io::Result<Vec<_>>>()?;
    RichDocument::from_blocks(blocks).map_err(io::Error::other)
}

pub fn read(path: &Path) -> io::Result<RichDocument> {
    read_with_options(path, false)
}

pub fn read_with_options(path: &Path, inline: bool) -> io::Result<RichDocument> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let limit = if ext == "xrdoc" {
        DOCUMENT_BYTES
    } else {
        MARKUP_BYTES
    };
    let data = String::from_utf8(bounded_file(path, limit)?).map_err(io::Error::other)?;
    let content = data.strip_prefix('\u{feff}').unwrap_or(&data);
    if ext == "xrdoc" {
        return decode_document(content);
    }
    if !matches!(ext.as_str(), "md" | "markdown" | "html" | "htm") {
        return Ok(RichDocument::from_text(content));
    }
    let directory = path
        .canonicalize()?
        .parent()
        .ok_or_else(|| io::Error::other("Missing document folder"))?
        .to_owned();
    let format = if matches!(ext.as_str(), "md" | "markdown") {
        xrack::DocumentMarkup::Markdown
    } else {
        xrack::DocumentMarkup::Html
    };
    let images = if inline || content.contains("data:image/png;base64,") {
        xrack::DocumentImages::Inline
    } else {
        xrack::DocumentImages::Blocks
    };
    let import = xrack::DocumentImport::parse(content, format, images).map_err(io::Error::other)?;
    let plan = import
        .plan(|request| {
            check_alt(request.alt).map_err(|e| e.to_string())?;
            if let Some(payload) = request.source.strip_prefix("data:image/png;base64,") {
                return Ok(PictureKey::Embedded(payload.to_owned()));
            }
            picture_path(&directory, request.source)
                .map(PictureKey::Local)
                .map_err(|e| format!("Picture import failed ({e})"))
        })
        .map_err(io::Error::other)?;
    if plan.keys().len() > MAX_IMAGES {
        return Err(io::Error::other("Too many document images"));
    }
    let mut budget = ImageBudget::default();
    plan.document(|key| {
        match key {
            PictureKey::Embedded(payload) => {
                let bytes = STANDARD
                    .decode(payload)
                    .map_err(|_| "Invalid embedded PNG data".to_owned())?;
                budget.decode(&bytes, true)
            }
            PictureKey::Local(path) => {
                bounded_file(path, PICTURE_BYTES).and_then(|bytes| budget.decode(&bytes, false))
            }
        }
        .map_err(|e| format!("Picture import failed ({e})"))
    })
    .map_err(io::Error::other)
}

pub fn save(path: &Path, doc: &RichDocument) -> io::Result<()> {
    write_document(path, doc, true)
}

/// A command-line conversion cannot ask the user to confirm an overwrite.
/// Use the filesystem's no-clobber operation even when the target appeared
/// after conversion started.
pub fn export_new(path: &Path, doc: &RichDocument) -> io::Result<()> {
    write_document(path, doc, false)
}

fn portable_markup(doc: &RichDocument, markdown: bool) -> io::Result<String> {
    let mut output = if markdown {
        String::new()
    } else {
        String::from("<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head><body>")
    };
    let mut assets = DocumentAssets::default();
    let mut remaining = MARKUP_BYTES;
    for (index, section) in doc
        .sections()
        .map_err(io::Error::other)?
        .into_iter()
        .enumerate()
    {
        let content = match section {
            xrack::DocumentSection::Text { content, .. } => content,
            xrack::DocumentSection::Image { source, alt, .. } => {
                let [w, h] = source.size();
                let picture =
                    xrack::InlineImage::new(source.into(), alt, f64::from(w), f64::from(h))
                        .map_err(io::Error::other)?;
                StyledText::from_inline_image(picture)
            }
        };
        if index != 0 && markdown {
            output.push_str("\n\n");
        }
        let format = if markdown {
            xrack::DocumentMarkup::Markdown
        } else {
            xrack::DocumentMarkup::Html
        };
        let fragment = content
            .to_markup_with_images(format, |image| {
                let n = assets
                    .index(&image.source().clone().into())
                    .map_err(|e| e.to_string())?;
                let data = &assets.png[n];
                remaining = remaining
                    .checked_sub(data.len())
                    .ok_or_else(|| "Markup exceeds 8 MiB after embedding pictures".to_string())?;
                Ok(format!("data:image/png;base64,{data}"))
            })
            .map_err(io::Error::other)?;
        if markdown {
            output.push_str(&fragment);
        } else {
            output.push_str("<div>");
            output.push_str(&fragment);
            output.push_str("</div>");
        }
        if output.len() > MARKUP_BYTES {
            return Err(io::Error::other("Markup exceeds 8 MiB"));
        }
    }
    if !markdown {
        output.push_str("</body></html>");
    }
    Ok(output)
}

fn write_document(path: &Path, doc: &RichDocument, overwrite: bool) -> io::Result<()> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "xrdoc" | "html" | "htm" | "md" | "markdown") {
        return Err(io::Error::other("Choose a .xrdoc, .html or .md filename"));
    }
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    if ext != "xrdoc" {
        let markup = portable_markup(doc, matches!(ext.as_str(), "md" | "markdown"))?;
        if markup.len() > MARKUP_BYTES {
            return Err(io::Error::other("Markup exceeds 8 MiB"));
        }
        temp.write_all(markup.as_bytes())?;
    } else {
        let mut assets = DocumentAssets::default();
        let mut blocks = Vec::with_capacity(doc.blocks().len());
        for block in doc.blocks() {
            blocks.push(match &block.kind {
                DocumentBlockKind::Paragraph(text) => {
                    Block::Paragraph(Formatted::encode(text, &mut assets)?)
                }
                DocumentBlockKind::Image { source, alt } => {
                    check_alt(alt)?;
                    Block::Image {
                        alt: alt.clone(),
                        asset: assets.index(source)?,
                    }
                }
            });
        }
        serde_json::to_writer(
            temp.as_file_mut(),
            &BlockFile {
                version: DOCUMENT_VERSION,
                assets: assets.png,
                blocks,
            },
        )?;
        if temp.as_file().metadata()?.len() > DOCUMENT_BYTES as u64 {
            return Err(io::Error::other("Document exceeds 64 MiB after encoding"));
        }
    }
    temp.as_file().sync_all()?;
    if overwrite {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    }
    .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_picture(path: &Path) {
        let image = image::RgbImage::from_raw(2, 1, vec![255, 0, 0, 0, 80, 255]).unwrap();
        image.save(path).unwrap();
    }

    #[test]
    fn bundled_field_notes_match_the_current_writer() {
        let input = include_str!("../field-notes.xrdoc");
        let original: serde_json::Value = serde_json::from_str(input).unwrap();
        let doc = decode_document(input).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.xrdoc");
        save(&path, &doc).unwrap();
        let written: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(written, original);
    }

    #[test]
    fn named_destinations_survive_every_editable_format() {
        let source = StyledText::from_html(
            "<p><a href='#next'>More</a></p><p><a name='next'></a>中文 🚀</p>",
        )
        .unwrap();
        let doc = RichDocument::from_styled_text(source.clone()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        for ext in ["xrdoc", "md", "html"] {
            let path = dir.path().join(format!("targets.{ext}"));
            save(&path, &doc).unwrap();
            let restored = read(&path).unwrap().styled_text().unwrap();
            assert_eq!(restored.anchor_position("next"), Some("More\n".len()));
            assert_eq!(restored, source, "{ext}");
        }
    }

    #[test]
    fn advanced_styles_survive_a_file_round_trip() {
        let markup = "<ol type='i' start='5'><li><big>Alpha</big></li><li><span style='text-transform:uppercase;text-decoration:overline'>Straße</span></li></ol><hr width='50%'><table><tr><td valign='bottom'>Here</td><td>top<br>bottom</td></tr></table>";
        let source = StyledText::from_html(markup).unwrap();
        let model = RichDocument::from_styled_text(source.clone()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        for ext in ["xrdoc", "md", "html"] {
            let path = dir.path().join(format!("advanced.{ext}"));
            save(&path, &model).unwrap();
            assert_eq!(read(&path).unwrap().styled_text().unwrap(), source, "{ext}");
        }
    }

    #[test]
    fn exports_html_and_markdown_with_embedded_pictures_and_no_source_paths() {
        let root = tempfile::tempdir().unwrap();
        let picture = root.path().join("leaf.png");
        sample_picture(&picture);
        let source = root.path().join("note.html");
        fs::write(&source,"<p style='white-space:nowrap;page-break-before:always'>A<img src='leaf.png' alt='Trail' width='18' style='vertical-align:middle;float:left'><a href='#top'>Top</a></p><table style='float:right;page-break-after:always'><tr><td>Hi<table><tr><td>内</td></tr></table></td></tr></table>").unwrap();
        let doc = read_with_options(&source, true).unwrap();
        let folder = tempfile::tempdir().unwrap();
        drop(root);
        for ext in ["md", "html", "xrdoc"] {
            let path = folder.path().join(format!("copy.{ext}"));
            export_new(&path, &doc).unwrap();
            assert!(export_new(&path, &RichDocument::from_text("blocked")).is_err());
            let content = fs::read_to_string(&path).unwrap();
            assert!(!content.contains("leaf.png"));
            if ext != "xrdoc" {
                assert!(content.contains("data:image/png;base64,"));
            }
            let reloaded = read(&path).unwrap().styled_text().unwrap();
            assert_eq!(reloaded.text(), doc.plain_text().unwrap(), "{ext}");
            assert_eq!(reloaded.tables().count(), 2);
            assert_eq!(reloaded.links()[0].href, "#top");
            let photo = &reloaded.inline_images()[0].image;
            assert_eq!(
                photo.alignment(),
                Some(xrack::TextVerticalAlignment::Center)
            );
            let first = reloaded.paragraph_style_at(0);
            assert!(first.no_wrap && first.page_breaks.before);
            let table = reloaded.tables().next().unwrap()[0]
                .style
                .cell
                .unwrap()
                .table;
            assert_eq!(table.float, Some(xrack::FloatSide::Right));
            assert!(table.page_breaks.after);
            assert_eq!(photo.float(), Some(xrack::FloatSide::Left));
            assert_eq!(photo.alt(), "Trail");
            assert_eq!((photo.width(), photo.height()), (18., 9.));
        }
        let raw = StyledText::from_markdown("# Ray\n\n**Leaf**").unwrap();
        let doc = RichDocument::from_styled_text(raw).unwrap();
        assert_eq!(portable_markup(&doc, true).unwrap(), "# Ray\n\n**Leaf**");
    }

    #[test]
    fn current_schema_uses_one_asset_for_block_and_inline_placements() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.xrdoc");
        let image = LoadedImage::from_rgba8([1, 1], vec![255, 64, 20, 255]).unwrap();
        let inline = xrack::InlineImage::new(
            xrack::Image::Loaded(image.clone()),
            "In a sentence",
            16.,
            12.,
        )
        .unwrap();
        let doc = RichDocument::from_blocks([
            DocumentBlockKind::Paragraph(StyledText::from_inline_image(inline)),
            DocumentBlockKind::Image {
                source: ImageAsset::Loaded(image),
                alt: "Standalone".into(),
            },
        ])
        .unwrap();
        save(&path, &doc).unwrap();
        let data: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(data["version"], DOCUMENT_VERSION);
        assert_eq!(data["assets"].as_array().unwrap().len(), 1);
        assert_eq!(data["blocks"][0]["inline_images"][0]["asset"], 0);
        assert_eq!(data["blocks"][1]["asset"], 0);
        assert_eq!(data["blocks"][1]["alt"], "Standalone");
        let restored = read(&path).unwrap();
        assert_eq!(restored.blocks()[0].kind, doc.blocks()[0].kind);
        assert_eq!(restored.blocks()[1].kind, doc.blocks()[1].kind);
        let mut broken = data.clone();
        broken["blocks"][1]["asset"] = 1.into();
        assert!(decode_document(&broken.to_string()).is_err());
        for invalid in (0..DOCUMENT_VERSION).chain([DOCUMENT_VERSION + 1]) {
            let mut wrong = data.clone();
            wrong["version"] = invalid.into();
            assert!(decode_document(&wrong.to_string()).is_err());
        }
        save(&path, &RichDocument::from_text("a")).unwrap();
        let plain: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(plain["version"], DOCUMENT_VERSION);
        assert!(plain["assets"].as_array().unwrap().is_empty());
        assert_eq!(plain["blocks"][0]["text"], "a");
    }

    #[test]
    fn rich_table_spans_layout_and_quote_metadata_survive_portable_storage() {
        let src = r##"<blockquote><p style="margin-left:18px;text-indent:-8px;line-height:150%;background:#ffff00" align="justify">North</p></blockquote><hr><table width="95%" border="2" cellspacing="3" cellpadding="5" style="border-collapse:collapse;border-style:dotted"><tr><th colspan="2">Title</th></tr><tr><td bgcolor="#113355" width="140">A<br>B</td><td style="padding:1px 4px;border:2px solid blue;border-bottom:5px double green"><p>1</p><p>2</p></td></tr></table>"##;
        let styled = StyledText::from_html(src).unwrap();
        let doc = RichDocument::from_styled_text(styled.clone()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("merged.xrdoc");
        save(&file, &doc).unwrap();
        assert_eq!(read(&file).unwrap().styled_text().unwrap(), styled);
        let data: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        let invalid = data.to_string().replace("\"dotted\"", "\"invisible\"");
        assert_ne!(invalid, data.to_string());
        assert!(decode_document(&invalid).is_err());
        for (name, value) in [
            ("anchors", 2),
            ("ordinal", 2),
            ("column_span", 3),
            ("row_span", 2),
        ] {
            let mut invalid = data.clone();
            let first = invalid["blocks"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|b| b["paragraphs"][0]["style"]["cell"].is_object())
                .unwrap();
            first["paragraphs"][0]["style"]["cell"][name] = value.into();
            assert!(decode_document(&invalid.to_string()).is_err(), "{name}");
        }
    }

    #[test]
    fn nested_table_paragraphs_round_trip_and_invalid_ownership_is_rejected() {
        let doc=StyledText::from_html("<table><tr><td bgcolor='red'><p align='right'>Hi</p><table><tr><td>左</td><td>右</td></tr></table><p style='margin-left:4px'>End</p></td></tr></table>").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested.xrdoc");
        save(&path, &RichDocument::from_styled_text(doc.clone()).unwrap()).unwrap();
        assert_eq!(read(&path).unwrap().styled_text().unwrap(), doc);
        let data: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        // The child table's closing caret precedes an explicit p.
        assert_eq!(doc.text(), "\nHi\u{2029}左\u{2029}右\u{2029}\u{2029}End\n");
        assert_eq!(data["blocks"][1]["paragraphs"].as_array().unwrap().len(), 5);
        assert_eq!(
            data["blocks"][1]["paragraphs"][3]["style"]["cell"]["depth"],
            0
        );
        let mut broken = data.clone();
        broken["blocks"][1]["paragraphs"][1]["style"]["cell"]["depth"] = 3.into();
        assert!(decode_document(&broken.to_string()).is_err());
        let mut broken = data;
        broken["blocks"][1]["paragraphs"][1]["end"] = 7.into();
        assert!(decode_document(&broken.to_string()).is_err());
    }

    #[test]
    fn rich_table_file_round_trips_headers_and_rejects_incomplete_rows() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("grid.xrdoc");
        let text =
            StyledText::from_markdown("| A | B |\n|:---|---:|\n| 一 | [2](#north) |").unwrap();
        let doc = RichDocument::from_styled_text(text.clone()).unwrap();
        save(&file, &doc).unwrap();
        assert_eq!(read(&file).unwrap().styled_text().unwrap(), text);
        let data: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(data["version"], DOCUMENT_VERSION);
        assert_eq!(
            data["blocks"][1]["paragraphs"][0]["style"]["cell"]["header"],
            true
        );
        for (key, n) in [("row", 3), ("column", 1), ("columns", 0), ("rows", 32)] {
            let mut broken = data.clone();
            broken["blocks"][1]["paragraphs"][0]["style"]["cell"][key] = n.into();
            assert!(decode_document(&broken.to_string()).is_err(), "{key}");
        }
        let mut missing = data.clone();
        missing["blocks"].as_array_mut().unwrap().remove(2);
        assert!(decode_document(&missing.to_string()).is_err());
        let mut old = data;
        old["version"] = 2.into();
        assert!(decode_document(&old.to_string()).is_err());
    }

    #[test]
    fn inline_image_document_deduplicates_assets_and_reopens_without_sources() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("field.html");
        let original = folder.path().join("map.png");
        sample_picture(&original);
        fs::write(&source,r##"<ol start="3"><li>View <a href="#leaf"><img src="map.png" width="48" alt="Map"></a></li><li>Go <img src="map.png" width="24" alt="北"></li></ol>"##).unwrap();
        let doc = read_with_options(&source, true).unwrap();
        let text = doc.styled_text().unwrap();
        assert_eq!(text.plain_text_with_alternatives(), "View Map\nGo 北");
        assert_eq!(text.inline_images().len(), 2);
        assert_eq!(text.inline_images()[0].image.height(), 24.);
        let path = folder.path().join("copied.xrdoc");
        save(&path, &doc).unwrap();
        fs::remove_file(original).unwrap();
        let serialized = fs::read_to_string(&path).unwrap();
        assert!(!serialized.contains("map.png"));
        let file: serde_json::Value = serde_json::from_str(&serialized).unwrap();
        assert_eq!(file["version"], DOCUMENT_VERSION);
        assert_eq!(file["assets"].as_array().unwrap().len(), 1);
        assert_eq!(file["blocks"][1]["inline_images"][0]["asset"], 0);
        assert_eq!(read(&path).unwrap().styled_text().unwrap(), text);
        for (key, value) in [
            ("asset", serde_json::json!(99)),
            ("start", serde_json::json!(0)),
            ("width", serde_json::json!(0)),
            ("height", serde_json::json!(4097)),
            ("alt", serde_json::json!("bad\nalt")),
            ("src", serde_json::json!("remote")),
        ] {
            let mut invalid = file.clone();
            invalid["blocks"][0]["inline_images"][0][key] = value;
            assert!(decode_document(&invalid.to_string()).is_err(), "{key}");
        }
        let mut invalid = file.clone();
        invalid["version"] = 2.into();
        assert!(decode_document(&invalid.to_string()).is_err());
        let mut invalid = file.clone();
        invalid["assets"][0] = "corrupt".into();
        assert!(decode_document(&invalid.to_string()).is_err());
        let mut invalid = file;
        let first = invalid["blocks"][0]["inline_images"][0].clone();
        invalid["blocks"][0]["inline_images"]
            .as_array_mut()
            .unwrap()
            .push(first);
        assert!(decode_document(&invalid.to_string()).is_err());
    }

    #[test]
    fn image_blocks_survive_copying_the_file_without_the_original_assets() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("source");
        fs::create_dir(&source).unwrap();
        let dst = folder.path().join("moved.xrdoc");
        let input = source.join("memo.md");
        let picture = source.join("kite.png");
        sample_picture(&picture);
        fs::write(
            &input,
            "**kite**\n\n![红色风筝](kite.png)\n\n[في](#link) 👩‍💻",
        )
        .unwrap();
        let original = read(&input).unwrap();
        export_new(&dst, &original).unwrap();
        let serialized = fs::read_to_string(&dst).unwrap();
        assert!(export_new(&dst, &RichDocument::from_text("overwrite")).is_err());
        assert_eq!(fs::read_to_string(&dst).unwrap(), serialized);
        assert!(!serialized.contains("kite.png"));
        let mut file: serde_json::Value = serde_json::from_str(&serialized).unwrap();
        assert_eq!(file["version"], DOCUMENT_VERSION);
        assert_eq!(file["blocks"][1]["asset"], 0);
        assert_eq!(file["assets"].as_array().unwrap().len(), 1);
        assert_eq!(file["blocks"][1]["kind"], "image");
        fs::remove_file(&picture).unwrap();
        let loaded = read(&dst).unwrap();
        assert!(!loaded.can_undo());
        assert_eq!(loaded.blocks().len(), 3);
        let DocumentBlockKind::Image { source, alt } = &loaded.blocks()[1].kind else {
            panic!()
        };
        assert_eq!(alt, "红色风筝");
        assert_eq!(source.size(), [2, 1]);
        assert_eq!(
            source.pixels().unwrap().bytes,
            &[255, 0, 0, 255, 0, 80, 255, 255]
        );
        assert_eq!(original.blocks()[0].kind, loaded.blocks()[0].kind);
        assert_eq!(original.blocks()[2].kind, loaded.blocks()[2].kind);
        file["assets"][0] = "corrupt".into();
        fs::write(&dst, file.to_string()).unwrap();
        assert!(read(&dst).is_err());
    }

    #[test]
    fn html_import_handles_local_jpeg_and_rejects_untrusted_references() {
        let dir = tempfile::tempdir().unwrap();
        let child = dir.path().join("article");
        fs::create_dir(&child).unwrap();
        let path = child.join("index.html");
        sample_picture(&dir.path().join("outside.png"));
        sample_picture(&child.join("photo.jpg"));
        fs::write(
            &path,
            r#"<p><i>旅行</i></p><img src="photo.jpg" alt="city"><p>tail</p>"#,
        )
        .unwrap();
        let loaded = read(&path).unwrap();
        assert_eq!(loaded.blocks().len(), 3);
        let copy = child.join("photo.xrdoc");
        save(&copy, &loaded).unwrap();
        assert!(read(&copy).is_ok());
        for bad in [
            "../outside.png",
            "/outside.png",
            "file:///tmp/test",
            "https://example.com/photo.jpg",
            "data:image/png,x",
            "photo.jpg:stream",
        ] {
            fs::write(&path, format!(r#"<img alt="X" src="{bad}">"#)).unwrap();
            assert!(read(&path).is_err(), "{bad}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("outside.png"), child.join("link.png"))
                .unwrap();
            fs::write(&path, r#"<img src="link.png">"#).unwrap();
            assert!(read(&path).is_err());
        }
        let mut count = ImageBudget::default();
        count.add([MAX_EDGE, MAX_EDGE]).unwrap();
        assert!(count.add([1, 1]).is_err());
        assert!(ImageBudget::default().add([0, 1]).is_err());
        let mut broken = RichDocument::from_text("previous");
        broken
            .insert_image_at_selection(ImageAsset::default(), "bad")
            .unwrap();
        let before = fs::read(&copy).unwrap();
        assert!(save(&copy, &broken).is_err());
        assert_eq!(fs::read(copy).unwrap(), before);
    }

    #[test]
    fn paragraph_formats_round_trip_and_invalid_styles_fail_before_loading() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("paragraph.xrdoc");
        let source = StyledText::from_html(r#"<h2 align="right" dir="rtl" style="margin-bottom:8.5px">北风</h2><p style="margin-top:4px">South</p>"#).unwrap();
        let doc = RichDocument::from_styled_text(source.clone()).unwrap();
        save(&path, &doc).unwrap();
        assert_eq!(read(&path).unwrap().styled_text().unwrap(), source);
        let file: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(file["blocks"][0]["paragraphs"][0]["style"]["heading"], 2);
        assert_eq!(
            file["blocks"][0]["paragraphs"][0]["style"]["direction"],
            "rtl"
        );
        assert_eq!(
            file["blocks"][0]["paragraphs"][0]["style"]["space_after"],
            8.5
        );
        for (name, value) in [
            ("unexpected", serde_json::json!(1)),
            ("alignment", serde_json::json!("up")),
            ("direction", serde_json::json!("invalid")),
            ("heading", serde_json::json!(7)),
            ("space_before", serde_json::json!(-1)),
            ("space_after", serde_json::json!(530)),
        ] {
            let mut invalid = file.clone();
            invalid["blocks"][0]["paragraphs"][0]["style"][name] = value;
            fs::write(&path, invalid.to_string()).unwrap();
            assert!(read(&path).is_err(), "{name}");
        }
    }

    #[test]
    fn structured_lists_storage_round_trips_numbers_nested_tasks_and_rejects_invalid_items() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("list.xrdoc");
        let value = StyledText::from_html(
            "<ol start='8'><li>A<ul><li class='checked'>已完成</li></ul></li><li>B</li></ol>",
        )
        .unwrap();
        let doc = RichDocument::from_styled_text(value.clone()).unwrap();
        save(&path, &doc).unwrap();
        assert_eq!(read(&path).unwrap().styled_text().unwrap(), value);
        let file: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            file["blocks"][0]["paragraphs"][0]["style"]["list"]["start"],
            8
        );
        assert_eq!(
            file["blocks"][1]["paragraphs"][0]["style"]["list"]["checked"],
            true
        );
        for entry in [
            serde_json::json!({"kind":"numbered","start":-1,"depth":1}),
            serde_json::json!({"kind":"bullet","depth":0}),
            serde_json::json!({"kind":"task","checked":true,"depth":9}),
            serde_json::json!({"kind":"task","depth":1}),
            serde_json::json!({"kind":"numbered","depth":1,"unexpected":"discard"}),
        ] {
            let mut invalid = file.clone();
            invalid["blocks"][0]["paragraphs"][0]["style"]["list"] = entry;
            fs::write(&path, invalid.to_string()).unwrap();
            assert!(read(&path).is_err());
        }
    }

    #[test]
    fn opentype_font_choices_round_trip_and_malformed_settings_fail() {
        let value=StyledText::from_html(r#"<p style="font-weight:600;word-spacing:7px;letter-spacing:-0.25px;font-feature-settings:'liga' 0, 'kern' 1;font-variation-settings:'wght' 640.5">AV 中</p>"#).unwrap();
        let doc = RichDocument::from_styled_text(value.clone()).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("axes.xrdoc");
        save(&file, &doc).unwrap();
        assert_eq!(read(&file).unwrap().styled_text().unwrap(), value);
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        for (field, bad) in [
            ("font_weight", serde_json::json!(0)),
            ("word_spacing", serde_json::json!(900)),
            ("font_variations", serde_json::json!("wght=nan")),
            ("font_features", serde_json::json!("bad=1")),
        ] {
            let mut invalid = saved.clone();
            invalid["blocks"][0]["runs"][0][field] = bad;
            assert!(decode_document(&invalid.to_string()).is_err(), "{field}");
        }
    }

    #[test]
    fn typography_storage_keeps_local_font_names_sizes_and_scripts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("type.xrdoc");
        let source=StyledText::from_html(r#"<span style="font-family:'Song Ti';font-size:16.5px">H<sub>2</sub>O · m<sup>2</sup></span>"#).unwrap();
        let doc = RichDocument::from_styled_text(source.clone()).unwrap();
        save(&path, &doc).unwrap();
        assert_eq!(read(&path).unwrap().styled_text().unwrap(), source);
        let encoded = fs::read_to_string(&path).unwrap();
        for (from, to) in [
            ("Song Ti", "../fonts/external.otf"),
            ("16.5", "0.0"),
            ("superscript", "bogus"),
        ] {
            assert!(encoded.contains(from));
            fs::write(&path, encoded.replace(from, to)).unwrap();
            assert!(read(&path).is_err(), "{to}");
        }
    }

    #[test]
    fn formatted_text_round_trips_and_invalid_offsets_are_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.xrdoc");
        let source = StyledText::from_markdown("**North** and [river](field)\n\n👩‍💻").unwrap();
        let text = RichDocument::from_styled_text(source)
            .unwrap()
            .styled_text()
            .unwrap();
        save(
            &path,
            &RichDocument::from_styled_text(text.clone()).unwrap(),
        )
        .unwrap();
        let readback = read(&path).unwrap();
        assert_eq!(readback.styled_text().unwrap(), text);
        assert!(!readback.can_undo());
        assert!(
            !fs::read_to_string(&path)
                .unwrap()
                .contains("\"background\"")
        );
        let mut marked = readback;
        marked.select_offsets(0, 5).unwrap();
        marked.set_text_background(Some(Color(0xffeb9dff))).unwrap();
        save(&path, &marked).unwrap();
        let readback = read(&path).unwrap();
        assert_eq!(
            readback.styled_text().unwrap(),
            marked.styled_text().unwrap()
        );
        assert_eq!(
            readback.styled_text().unwrap().runs()[0].style.background,
            Some(Color(0xffeb9dff))
        );
        fs::write(
            &path,
            r#"{"version":6,"assets":[],"blocks":[{"kind":"paragraph","text":"北","runs":[],"links":[[0,1,"a"]]}]}"#,
        )
        .unwrap();
        assert!(read(&path).is_err());
        let plain = temp.path().join("notes.txt");
        fs::write(&plain, "original").unwrap();
        assert!(save(&plain, &readback).is_err());
        assert_eq!(fs::read_to_string(plain).unwrap(), "original");
    }
}
