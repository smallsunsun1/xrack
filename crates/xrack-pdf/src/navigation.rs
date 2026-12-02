//! PDF outlines and link annotations in the visible page coordinate system.

use std::collections::{HashMap, HashSet};

use hayro::hayro_interpret::util::{RectExt, TransformExt};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Rect, String as PdfString,
};
use hayro::hayro_syntax::page::Page;

use crate::PdfPageBounds;

/// A supported PDF navigation destination. URI targets are passed to the caller.
#[derive(Clone, Debug, PartialEq)]
pub enum PdfDestination {
    Page(usize),
    Location(PdfLocation),
    Uri(String),
}

/// Coordinates use the visible page's top-left origin. Unspecified axes and
/// scale remain at the reader's current view settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PdfLocation {
    pub page: usize,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub zoom: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PdfLink {
    pub bounds: PdfPageBounds,
    pub destination: PdfDestination,
}

/// An entry in document order. Depth starts at zero.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfOutlineEntry {
    pub title: String,
    pub depth: usize,
    pub destination: Option<PdfDestination>,
}

pub(super) fn page_indices(pdf: &Pdf) -> HashMap<ObjectIdentifier, usize> {
    pdf.pages()
        .iter()
        .enumerate()
        .filter_map(|(index, page)| page.raw().obj_id().map(|id| (id, index)))
        .collect()
}

struct Index<'a> {
    root: Dict<'a>,
    pages: &'a HashMap<ObjectIdentifier, usize>,
    pdf: &'a Pdf,
}

impl<'a> Index<'a> {
    fn new(pdf: &'a Pdf, pages: &'a HashMap<ObjectIdentifier, usize>) -> Option<Self> {
        let xref = pdf.xref();
        Some(Self {
            root: xref.get::<Dict<'_>>(xref.root_id())?,
            pages,
            pdf,
        })
    }

    fn destination(&self, owner: &Dict<'a>) -> Option<PdfDestination> {
        if let Some(dest) = owner.get::<Object<'_>>(b"Dest") {
            return self.target(dest);
        }
        let action = owner.get::<Dict<'_>>(b"A")?;
        let kind = action.get::<Name<'_>>(b"S")?;
        match kind.as_ref() {
            b"GoTo" => self.target(action.get::<Object<'_>>(b"D")?),
            b"URI" => {
                let uri = action.get::<PdfString<'_>>(b"URI")?;
                Some(PdfDestination::Uri(decode_string(uri.as_bytes())))
            }
            _ => None,
        }
    }

    fn target(&self, destination: Object<'a>) -> Option<PdfDestination> {
        let value = match destination {
            Object::Name(name) => self.lookup(name.as_ref())?,
            Object::String(name) => self.lookup(name.as_bytes())?,
            value => value,
        };
        let array = match value {
            Object::Array(array) => array,
            Object::Dict(dict) => dict.get::<Array<'_>>(b"D")?,
            _ => return None,
        };
        let page = match array.raw_iter().next()? {
            MaybeRef::Ref(page) => self.pages.get(&page.into()).copied()?,
            MaybeRef::NotRef(Object::Number(index)) => {
                let index = index.as_f64();
                (index >= 0.0 && index < self.pdf.pages().len() as f64 && index.fract() == 0.0)
                    .then_some(index as usize)?
            }
            _ => return None,
        };
        let mut values = array.iter::<Object<'_>>().skip(1);
        let kind = values.next().and_then(Object::into_name);
        let mut number = || {
            values
                .next()
                .and_then(Object::into_number)
                .map(|value| value.as_f64())
                .filter(|value| value.is_finite())
        };
        let (x, y, zoom) = match kind.as_ref().map(|name| name.as_ref()) {
            Some(b"XYZ") => (number(), number(), number().filter(|zoom| *zoom > 0.0)),
            Some(b"FitH" | b"FitBH") => (None, number(), None),
            Some(b"FitV" | b"FitBV") => (number(), None, None),
            Some(b"FitR") => {
                let (x, _bottom, _right, top) = (number(), number(), number(), number());
                (x, top, None)
            }
            _ => return Some(PdfDestination::Page(page)),
        };
        let [a, b, c, d, e, f] = self
            .pdf
            .pages()
            .get(page)?
            .initial_transform(true)
            .to_kurbo()
            .as_coeffs();
        // PDF pages are rotated by multiples of 90 degrees. Map each specified
        // axis independently so a null source coordinate stays unspecified.
        let map_axis = |p: f64, q: f64, origin: f64| {
            if p.abs() > q.abs() {
                x.map(|x| p * x + origin)
            } else {
                y.map(|y| q * y + origin)
            }
        };
        Some(PdfDestination::Location(PdfLocation {
            page,
            x: map_axis(a, c, e),
            y: map_axis(b, d, f),
            zoom,
        }))
    }

    fn lookup(&self, name: &[u8]) -> Option<Object<'a>> {
        if let Some(dests) = self.root.get::<Dict<'_>>(b"Dests")
            && let Some(value) = dests.get::<Object<'_>>(name)
        {
            return Some(value);
        }
        let names = self.root.get::<Dict<'_>>(b"Names")?;
        let mut nodes = vec![names.get::<Dict<'_>>(b"Dests")?];
        let mut visited = HashSet::new();
        while let Some(node) = nodes.pop() {
            if node.obj_id().is_some_and(|id| !visited.insert(id)) {
                continue;
            }
            if let Some(kids) = node.get::<Array<'_>>(b"Kids") {
                nodes.extend(kids.iter::<Dict<'_>>());
            }
            if let Some(pairs) = node.get::<Array<'_>>(b"Names") {
                let mut values = pairs.iter::<Object<'_>>();
                while let (Some(key), Some(value)) = (values.next(), values.next()) {
                    if key.into_string().is_some_and(|key| key.as_bytes() == name) {
                        return Some(value);
                    }
                }
            }
        }
        None
    }
}

pub(super) fn outline(pdf: &Pdf, pages: &HashMap<ObjectIdentifier, usize>) -> Vec<PdfOutlineEntry> {
    let Some(index) = Index::new(pdf, pages) else {
        return Vec::new();
    };
    let mut pending = Vec::new();
    if let Some(root) = index.root.get::<Dict<'_>>(b"Outlines")
        && let Some(first) = root.get::<Dict<'_>>(b"First")
    {
        pending.push((first, 0));
    }
    let mut entries = Vec::new();
    let mut visited = HashSet::new();
    while let Some((entry, depth)) = pending.pop() {
        if entry.obj_id().is_some_and(|id| !visited.insert(id)) {
            continue;
        }
        if let Some(next) = entry.get::<Dict<'_>>(b"Next") {
            pending.push((next, depth));
        }
        if let Some(first) = entry.get::<Dict<'_>>(b"First") {
            pending.push((first, depth + 1));
        }
        let title = entry
            .get::<PdfString<'_>>(b"Title")
            .map_or_else(String::new, |title| decode_string(title.as_bytes()));
        entries.push(PdfOutlineEntry {
            title,
            depth,
            destination: index.destination(&entry),
        });
    }
    entries
}

pub(super) fn links(
    page: &Page<'_>,
    pdf: &Pdf,
    pages: &HashMap<ObjectIdentifier, usize>,
) -> Vec<PdfLink> {
    let (Some(index), Some(annotations)) = (
        Index::new(pdf, pages),
        page.raw().get::<Array<'_>>(b"Annots"),
    ) else {
        return Vec::new();
    };
    let transform = page.initial_transform(true).to_kurbo();
    annotations
        .iter::<Dict<'_>>()
        .filter_map(|annotation| {
            let flags = annotation.get::<i32>(b"F").unwrap_or_default();
            if flags & (2 | 32) != 0 || annotation.get::<Name<'_>>(b"Subtype")?.as_ref() != b"Link"
            {
                return None;
            }
            let rect = annotation.get::<Rect>(b"Rect")?.to_kurbo();
            let rect = transform
                .transform_rect_bbox(rect.intersect(page.intersected_crop_box().to_kurbo()));
            if !rect.is_finite() || rect.width() <= 0.0 || rect.height() <= 0.0 {
                return None;
            }
            Some(PdfLink {
                bounds: PdfPageBounds {
                    x: rect.x0,
                    y: rect.y0,
                    width: rect.width(),
                    height: rect.height(),
                },
                destination: index.destination(&annotation)?,
            })
        })
        .collect()
}

// Alternate mappings in ISO 32000-1 Annex D.2. Other defined bytes
// use their Latin-1 values unless a Unicode byte order mark is present.
const DOC_ACCENTS: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
const DOC_SPECIAL: [char; 31] = [
    '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚', '™',
    'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž',
];

fn decode_string(bytes: &[u8]) -> String {
    if let Some(utf16) = bytes.strip_prefix(b"\xfe\xff") {
        let (pairs, remainder) = utf16.as_chunks::<2>();
        let units = pairs.iter().copied().map(u16::from_be_bytes);
        let mut text: String = char::decode_utf16(units)
            .map(|ch| ch.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        if !remainder.is_empty() {
            text.push(char::REPLACEMENT_CHARACTER);
        }
        text
    } else if let Some(utf8) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        String::from_utf8_lossy(utf8).into_owned()
    } else {
        bytes
            .iter()
            .map(|byte| match *byte {
                0x18..=0x1f => DOC_ACCENTS[usize::from(*byte - 0x18)],
                0x80..=0x9e => DOC_SPECIAL[usize::from(*byte - 0x80)],
                0xa0 => '€',
                0x7f | 0x9f | 0xad => char::REPLACEMENT_CHARACTER,
                other => char::from(other),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PdfDocument;

    #[test]
    fn maps_nullable_destination_axes_on_rotated_pages() -> Result<(), Box<dyn std::error::Error>> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 80 40] /Annots [5 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 80 40] /Rotate 90 >>",
            "<< /Subtype /Link /Rect [0 0 20 10] /Dest [4 0 R /XYZ null 16 null] >>",
        ];
        let doc = PdfDocument::from_bytes(crate::tests::pdf_objects(&objects)?)?;
        let links = doc.page_links(0)?;
        assert_eq!(links.len(), 1);
        assert_eq!(
            links[0].destination,
            PdfDestination::Location(PdfLocation {
                page: 1,
                x: Some(16.0),
                y: None,
                zoom: None,
            })
        );
        Ok(())
    }

    #[test]
    fn resolves_outlines_direct_and_named_links_in_page_coordinates()
    -> Result<(), Box<dyn std::error::Error>> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R /Names << /Dests 9 0 R >> >>",
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 80 40] /Annots [7 0 R 8 0 R 10 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 80 40] >>",
            "<< /Type /Outlines /First 6 0 R /Last 6 0 R /Count 1 >>",
            "<< /Title <436166E9> /Parent 5 0 R /Dest (chapter) >>",
            "<< /Subtype /Link /Rect [12 20 32 30] /Dest [4 0 R /Fit] >>",
            "<< /Subtype /Link /Rect [5 3 10 5] /A << /S /URI /URI (https://example.org) >> >>",
            "<< /Names [(chapter) << /D [4 0 R /Fit] >>] >>",
            "<< /Subtype /Link /Rect [12 10 30 18] /A << /S /GoTo /D [4 0 R /XYZ 14 22 1.25] >> >>",
        ];
        let doc = PdfDocument::from_bytes(crate::tests::pdf_objects(&objects)?)?;
        let outline = doc.outline();
        assert_eq!(outline.len(), 1);
        assert_eq!(outline[0].title, "Café");
        assert_eq!(outline[0].destination, Some(PdfDestination::Page(1)));
        let links = doc.page_links(0)?;
        assert_eq!(links.len(), 3);
        assert_eq!(
            links[0].bounds,
            PdfPageBounds {
                x: 12.0,
                y: 10.0,
                width: 20.0,
                height: 10.0
            }
        );
        assert_eq!(links[0].destination, PdfDestination::Page(1));
        assert_eq!(
            links[1].destination,
            PdfDestination::Uri("https://example.org".into())
        );
        assert_eq!(
            links[2].destination,
            PdfDestination::Location(PdfLocation {
                page: 1,
                x: Some(14.0),
                y: Some(18.0),
                zoom: Some(1.25)
            })
        );
        Ok(())
    }
}
