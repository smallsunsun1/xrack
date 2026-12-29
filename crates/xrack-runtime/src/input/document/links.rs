//! Selection operations keep destinations separate from character marks.
use super::{
    DocumentBlockKind, DocumentError, RichDocument, StyledLink, StyledText, paragraph_ranges,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

// A cross-paragraph selection can otherwise repeat one long URL for
// every single-character line in the editor.
const DESTINATION_BUDGET: usize = 1024 * 1024;

impl StyledText {
    fn link_edit_range(&self, range: Range<usize>) -> Range<usize> {
        if !range.is_empty() {
            return range;
        }
        let at = range.start;
        // Match the editor's Unicode word selection. A caret at the
        // trailing edge of a word can still format that preceding word.
        let mut previous = None;
        for (start, word) in self.text().split_word_bound_indices() {
            if start > at {
                break;
            }
            let end = start + word.len();
            if end < at || word.trim().is_empty() {
                continue;
            }
            let span = crate::floor_grapheme_boundary(self.text(), start)
                ..super::grapheme_ceiling(self.text(), end);
            if at < end {
                return span;
            }
            previous = Some(span);
        }
        previous.unwrap_or(range)
    }

    /// Return a destination only if all selected content links to it.
    /// At an insertion point use the link at the caret or its trailing edge.
    pub fn selection_link(&self, range: Range<usize>) -> Option<&str> {
        self.text().get(range.clone())?;
        if range.is_empty() {
            let i = self.links().partition_point(|link| link.end <= range.start);
            return self
                .links()
                .get(i)
                .filter(|link| link.start <= range.start)
                .or_else(|| {
                    self.links()
                        .get(i.checked_sub(1)?)
                        .filter(|link| link.end == range.start)
                })
                .map(|link| link.href.as_ref());
        }
        let mut destination = None;
        for (span, _, link) in self.spans(range) {
            if self.text()[span].chars().all(|c| matches!(c, '\n' | '\r')) {
                continue;
            }
            let href = link?.href.as_ref();
            if destination.is_some_and(|old| old != href) {
                return None;
            }
            destination = Some(href);
        }
        destination
    }

    /// Change links without changing text, styling, pictures or paragraph
    /// data. A collapsed range operates on the word at the caret.
    pub fn with_link(
        &self,
        range: Range<usize>,
        href: Option<&str>,
    ) -> Result<Self, DocumentError> {
        self.check_editor_range(&range)?;
        let mut budget = DESTINATION_BUDGET;
        self.edit_links(self.link_edit_range(range), href, &mut budget)
    }

    fn edit_links(
        &self,
        range: Range<usize>,
        href: Option<&str>,
        budget: &mut usize,
    ) -> Result<Self, DocumentError> {
        if let Some(url) = href
            && !super::export::portable_href(url)
        {
            return Err(DocumentError::Markup(
                "expected a fragment, HTTP, HTTPS or mailto destination",
            ));
        }
        if range.is_empty() || href.is_some() && self.selection_link(range.clone()) == href {
            return Ok(self.clone());
        }
        let first = self.links().partition_point(|link| link.end <= range.start);
        let last = self.links().partition_point(|link| link.start < range.end);
        if first == last && href.is_none() {
            return Ok(self.clone());
        }
        let mut links = self.links()[..first].to_vec();
        let overlap = &self.links()[first..last];
        if let Some(left) = overlap.first().filter(|l| l.start < range.start) {
            links.push(StyledLink {
                end: range.start,
                ..left.clone()
            });
        }
        if let Some(href) = href {
            for line in
                paragraph_ranges(&self.text()[range.clone()]).filter(|line| !line.is_empty())
            {
                *budget = budget.checked_sub(href.len()).ok_or(DocumentError::Markup(
                    "link selection exceeds destination budget",
                ))?;
                links.push(StyledLink {
                    start: range.start + line.start,
                    end: range.start + line.end,
                    href: href.to_owned().into(),
                });
            }
        }
        if let Some(right) = overlap.last().filter(|l| l.end > range.end) {
            links.push(StyledLink {
                start: range.end,
                ..right.clone()
            });
        }
        links.extend_from_slice(&self.links()[last..]);
        Ok(self.with_edited_links(links)?)
    }
}

impl RichDocument {
    /// Apply or remove a link across the selection as one undoable change.
    /// Standalone image blocks and the direction of the selection survive.
    pub fn set_selection_link(&mut self, href: Option<&str>) -> Result<(), DocumentError> {
        let selection = self.selection();
        let ((first, start), (last, end)) = self.ordered(selection)?;
        let mut budget = DESTINATION_BUDGET;
        let mut changed = false;
        let mut blocks = self.blocks().to_vec();
        for (i, block) in blocks.iter_mut().enumerate().take(last + 1).skip(first) {
            let DocumentBlockKind::Paragraph(value) = &mut block.kind else {
                continue;
            };
            let range = (if i == first { start } else { 0 })..(if i == last {
                end
            } else {
                value.text().len()
            });
            let range = if first == last {
                value.link_edit_range(range)
            } else {
                range
            };
            let updated = value.edit_links(range, href, &mut budget)?;
            if *value != updated {
                *value = updated;
                changed = true;
            }
        }
        if changed {
            self.commit(blocks, selection)?;
        }
        Ok(())
    }
}
