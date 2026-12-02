//! Logical document geometry for a vertically scrolling PDF view.

/// A PDF page in the scrollable document, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PdfPageBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Computes page offsets once for the current zoom and finds visible pages by binary search.
pub struct PdfPageLayout {
    pages: Vec<PdfPageBounds>,
    extent: [f64; 2],
}

impl PdfPageLayout {
    /// `sizes` are page widths and heights as returned by `PdfDocument::page_size`.
    pub fn new(sizes: &[[f64; 2]], zoom: f64, margin: f64, viewport_width: f64) -> Self {
        let margin = margin.max(0.0);
        let width = sizes.iter().map(|size| size[0] * zoom).fold(0.0, f64::max);
        let width = (width + 2.0 * margin).max(viewport_width);
        let mut y = margin;
        let pages = sizes
            .iter()
            .map(|&[w, h]| {
                let (w, h) = (w * zoom, h * zoom);
                let page = PdfPageBounds {
                    x: (width - w) / 2.0,
                    y,
                    width: w,
                    height: h,
                };
                y += h + margin;
                page
            })
            .collect();
        Self {
            pages,
            extent: [width, if sizes.is_empty() { 0.0 } else { y }],
        }
    }

    pub fn extent(&self) -> [f64; 2] {
        self.extent
    }

    pub fn page(&self, index: usize) -> Option<PdfPageBounds> {
        self.pages.get(index).copied()
    }

    /// Find the page containing this point or the next page when it is in a gap.
    pub fn page_at(&self, y: f64) -> Option<usize> {
        self.pages.len().checked_sub(1).map(|last| {
            self.pages
                .partition_point(|page| page.y + page.height <= y)
                .min(last)
        })
    }

    pub fn visible_pages(&self, y: f64, height: f64) -> std::ops::Range<usize> {
        if !height.is_finite() || height <= 0.0 || !y.is_finite() {
            return 0..0;
        }
        let start = self.pages.partition_point(|page| page.y + page.height <= y);
        let end = self.pages.partition_point(|page| page.y < y + height);
        start..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_visible_pages_with_mixed_dimensions_and_no_row_height_limit() {
        let layout = PdfPageLayout::new(
            &[[600.0, 800.0], [320.0, 100.0], [400.0, 1000.0]],
            2.0,
            12.0,
            800.0,
        );
        assert_eq!(layout.extent(), [1224.0, 3848.0]);
        assert_eq!(layout.visible_pages(0.0, 500.0), 0..1);
        assert_eq!(layout.visible_pages(1560.0, 300.0), 0..3);
        assert_eq!(layout.visible_pages(1612.0, 6.0), 1..1);
        assert_eq!(layout.visible_pages(1624.0, 100.0), 1..2);
        assert_eq!(layout.page_at(1613.0), Some(1));
        assert_eq!(layout.page(1).map(|page| page.x), Some(292.0));
    }
}
