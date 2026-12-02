use std::collections::BTreeMap;
use std::ops::Range;

use pdf_viewer_ui::PdfViewerDemo;
use xrack::pdf::{
    PdfDestination, PdfLocation, PdfPageBounds, PdfPageLayout, PdfPageText, PdfSession,
};
use xrack::{Length, PointerEvent, PointerEventKind};

use super::{PAGE_MARGIN, Reader};

#[derive(Clone, Copy)]
pub(super) struct ViewPosition {
    pub offset: [f64; 2],
    pub zoom: f64,
    pub page: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
struct PagePoint {
    page: usize,
    x: f64,
    y: f64,
}

struct Press {
    anchor: PagePoint,
    origin: [f64; 2],
    contact: i64,
    dragging: bool,
}

#[derive(Default)]
pub(super) struct Selection {
    press: Option<Press>,
    range: Option<(PagePoint, PagePoint)>,
    texts: BTreeMap<usize, PdfPageText>,
    hits: [Option<(PagePoint, TextOffset)>; 2],
    resolved: Option<TextRange>,
    committed: Option<TextRange>,
    overlays: BTreeMap<usize, SelectionOverlay>,
}

type TextOffset = (usize, usize);
#[derive(Clone, Copy, PartialEq, Eq)]
struct TextRange {
    start: TextOffset,
    end: TextOffset,
}

struct SelectionOverlay {
    bytes: Range<usize>,
    page: PdfPageBounds,
    zoom: f64,
    boxes: Vec<PdfPageBounds>,
}

fn selection_key(page: usize, row: usize) -> String {
    format!("{page}:{row}")
}

impl Reader {
    pub(super) fn follow(
        &mut self,
        ui: &mut PdfViewerDemo,
        session: &PdfSession,
        destination: PdfDestination,
    ) -> Option<String> {
        let location = match destination {
            PdfDestination::Uri(uri) => return Some(uri),
            PdfDestination::Page(page) => PdfLocation {
                page,
                x: None,
                y: Some(0.0),
                zoom: None,
            },
            PdfDestination::Location(location) => location,
        };
        let current = self.position()?;
        let zoom = location.zoom.unwrap_or(current.zoom).clamp(0.25, 4.0);
        let layout = PdfPageLayout::new(&self.sizes, zoom, PAGE_MARGIN, self.viewport_width);
        let page = layout.page(location.page)?;
        let old_y = current
            .page
            .and_then(|index| self.layout.as_ref()?.page(index))
            .map_or(0.0, |bounds| {
                ((current.offset[1] - bounds.y) / current.zoom).max(0.0)
            });
        let y = location.y.map_or_else(
            || {
                if current.page == Some(location.page) && zoom == current.zoom {
                    current.offset[1]
                } else {
                    page.y + (old_y * zoom).min(page.height) - PAGE_MARGIN
                }
            },
            |y| page.y + y * zoom - PAGE_MARGIN,
        );
        let offset = [
            location.x.map_or(current.offset[0], |x| page.x + x * zoom),
            y.max(0.0),
        ];
        self.history.push(current);
        ui.invoke_set_back_available(true);
        self.move_view(
            ui,
            session,
            layout,
            ViewPosition {
                offset,
                zoom,
                page: Some(location.page),
            },
        );
        None
    }

    pub(super) fn back(&mut self, ui: &mut PdfViewerDemo, session: &PdfSession) {
        let Some(position) = self.history.pop() else {
            return;
        };
        let layout =
            PdfPageLayout::new(&self.sizes, position.zoom, PAGE_MARGIN, self.viewport_width);
        self.move_view(ui, session, layout, position);
        ui.invoke_set_back_available(!self.history.is_empty());
    }

    fn position(&self) -> Option<ViewPosition> {
        self.layout.as_ref()?;
        Some(ViewPosition {
            offset: self.viewport_offset,
            zoom: self.zoom,
            page: self.current,
        })
    }

    fn move_view(
        &mut self,
        ui: &mut PdfViewerDemo,
        session: &PdfSession,
        layout: PdfPageLayout,
        position: ViewPosition,
    ) {
        let [width, height] = layout.extent();
        let [x, y] = position.offset;
        let scroll = [
            x.clamp(0.0, (width - self.viewport_width).max(0.0)),
            y.clamp(0.0, (height - self.viewport_height).max(0.0)),
        ];
        self.jump_target = position.page;
        self.layout = Some(layout);
        self.zoom = position.zoom;
        ui.invoke_multi_size(Length(width), Length(height));
        ui.invoke_move_view(Length(scroll[0]), Length(scroll[1]), position.zoom);
        self.viewport(
            ui,
            session,
            scroll,
            [self.viewport_width, self.viewport_height],
            position.zoom,
        );
    }

    pub(super) fn pointer(
        &mut self,
        ui: &mut PdfViewerDemo,
        session: &PdfSession,
        page: usize,
        event: PointerEvent,
    ) -> Option<PdfDestination> {
        let layout = self.layout.as_ref()?;
        let origin = layout.page(page)?;
        let point = [origin.x + event.x.0, origin.y + event.y.0];
        let focus_page = layout.page_at(point[1])?;
        let focus_bounds = layout.page(focus_page)?;
        let focus = PagePoint {
            page: focus_page,
            x: (point[0] - focus_bounds.x).clamp(0.0, focus_bounds.width) / self.zoom,
            y: (point[1] - focus_bounds.y).clamp(0.0, focus_bounds.height) / self.zoom,
        };

        if event.kind == PointerEventKind::Down && event.inside {
            self.selection = Selection {
                press: Some(Press {
                    anchor: focus,
                    origin: point,
                    contact: event.touch_finger_id,
                    dragging: false,
                }),
                ..Default::default()
            };
            session.set_text_pages(ui.get_document_id(), []);
            ui.invoke_clear_selection();
            return None;
        }
        let press = self.selection.press.as_mut()?;
        if press.contact != event.touch_finger_id {
            return None;
        }
        if event.kind == PointerEventKind::Cancel {
            self.selection = Selection::default();
            session.set_text_pages(ui.get_document_id(), []);
            ui.invoke_clear_selection();
            return None;
        }
        let [x, y] = press.origin;
        let moved = press.dragging || (point[0] - x).abs().max((point[1] - y).abs()) >= 4.0;
        press.dragging = moved;
        let anchor = press.anchor;
        if event.kind == PointerEventKind::Up {
            self.selection.press = None;
        }
        if moved && !event.is_touch {
            let span = |a: PagePoint, b: PagePoint| a.page.min(b.page)..=a.page.max(b.page);
            let pages = span(anchor, focus);
            let changed_pages = self
                .selection
                .range
                .is_none_or(|(a, b)| span(a, b) != pages);
            self.selection.range = Some((anchor, focus));
            if changed_pages {
                self.selection.texts.retain(|page, _| pages.contains(page));
                session.set_text_pages(
                    ui.get_document_id(),
                    pages.filter(|page| !self.selection.texts.contains_key(page)),
                );
            }
            self.refresh_selection(ui);
        } else if !moved
            && event.kind == PointerEventKind::Up
            && event.inside
            && focus.page == anchor.page
        {
            return self
                .visible
                .get(&focus.page)?
                .links
                .iter()
                .find(|link| contains(link.bounds, focus.x, focus.y))
                .map(|link| link.destination.clone());
        }
        None
    }

    pub(super) fn text_ready(&mut self, ui: &mut PdfViewerDemo, page: usize, text: PdfPageText) {
        if let Some((anchor, focus)) = self.selection.range
            && (anchor.page.min(focus.page)..=anchor.page.max(focus.page)).contains(&page)
        {
            self.selection.texts.insert(page, text);
            self.refresh_selection(ui);
        }
    }

    pub(super) fn refresh_selection(&mut self, ui: &mut PdfViewerDemo) {
        if self.selection.range.is_none() {
            return;
        }
        let Some(layout) = &self.layout else { return };
        let resolved = self.selection.resolve();
        self.selection.overlays.retain(|&page, overlay| {
            let keep = resolved.is_some_and(|range| (range.start.0..=range.end.0).contains(&page))
                && self.visible.contains_key(&page)
                && self.selection.texts.contains_key(&page);
            if !keep {
                for row in 0..overlay.boxes.len() {
                    ui.invoke_remove_selection_box(selection_key(page, row));
                }
            }
            keep
        });
        let ready = self.selection.available();
        ui.invoke_selection_available(ready);
        if let Some(range) = resolved {
            for &index in self.visible.keys() {
                if !(range.start.0..=range.end.0).contains(&index) {
                    continue;
                }
                let Some((text, page)) = self.selection.texts.get(&index).zip(layout.page(index))
                else {
                    continue;
                };
                let bytes = page_bytes(text, index, range);
                let old = self.selection.overlays.get(&index);
                if old.is_some_and(|old| {
                    old.bytes == bytes && old.page == page && old.zoom == self.zoom
                }) {
                    continue;
                }
                let boxes = merge_ink(text.bounds(bytes.clone()))
                    .into_iter()
                    .map(|rect| PdfPageBounds {
                        x: page.x + rect.x * self.zoom,
                        y: page.y + rect.y * self.zoom,
                        width: rect.width * self.zoom,
                        height: rect.height * self.zoom,
                    })
                    .collect::<Vec<_>>();
                let previous = old.map_or(&[][..], |old| old.boxes.as_slice());
                for (row, rect) in boxes.iter().enumerate() {
                    if previous.get(row) != Some(rect) {
                        ui.invoke_set_selection_box(
                            selection_key(index, row),
                            Length(rect.x),
                            Length(rect.y),
                            Length(rect.width),
                            Length(rect.height),
                        );
                    }
                }
                for row in boxes.len()..previous.len() {
                    ui.invoke_remove_selection_box(selection_key(index, row));
                }
                self.selection.overlays.insert(
                    index,
                    SelectionOverlay {
                        bytes,
                        page,
                        zoom: self.zoom,
                        boxes,
                    },
                );
            }
        }
        // Materialize the string once after the drag. While dragging only the
        // visible overlay and the ability to copy need to change.
        if self.selection.press.is_none() && ready && self.selection.committed != resolved {
            ui.invoke_selection_text(self.selection.text());
            self.selection.committed = resolved;
        } else if !ready && self.selection.committed.take().is_some() {
            ui.invoke_selection_text(String::new());
        }
    }
}

impl Selection {
    fn resolve(&mut self) -> Option<TextRange> {
        self.resolved = (|| {
            let (a, b) = self.range?;
            for (point, hit) in [a, b].into_iter().zip(&mut self.hits) {
                if hit.is_none_or(|(known, _)| known != point) {
                    let offset = self.texts.get(&point.page)?.byte_at(point.x, point.y)?;
                    *hit = Some((point, (point.page, offset)));
                }
            }
            let a = self.hits[0]?.1;
            let b = self.hits[1]?.1;
            Some(TextRange {
                start: a.min(b),
                end: a.max(b),
            })
        })();
        self.resolved
    }

    fn available(&self) -> bool {
        self.resolved.is_some_and(|range| {
            self.texts.len() == range.end.0 - range.start.0 + 1
                && self
                    .texts
                    .range(range.start.0..=range.end.0)
                    .any(|(&page, text)| !page_bytes(text, page, range).is_empty())
        })
    }

    pub(super) fn text(&self) -> String {
        let Some(range) = self.resolved.filter(|_| self.available()) else {
            return String::new();
        };
        let mut selected = String::new();
        for (&page, text) in self.texts.range(range.start.0..=range.end.0) {
            let Some(fragment) = text
                .text()
                .get(page_bytes(text, page, range))
                .filter(|fragment| !fragment.is_empty())
            else {
                continue;
            };
            if !selected.is_empty() {
                selected.push('\n');
            }
            selected.push_str(fragment);
        }
        selected
    }
}

fn page_bytes(
    text: &PdfPageText,
    page: usize,
    TextRange { start, end }: TextRange,
) -> Range<usize> {
    let first = if page == start.0 { start.1 } else { 0 };
    let last = if page == end.0 {
        end.1
    } else {
        text.text().len()
    };
    first..last
}

fn contains(rect: PdfPageBounds, x: f64, y: f64) -> bool {
    x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
}

fn merge_ink(bounds: Vec<PdfPageBounds>) -> Vec<PdfPageBounds> {
    let mut boxes = Vec::<PdfPageBounds>::new();
    for rect in bounds {
        if let Some(previous) = boxes.last_mut() {
            let y = previous.y.max(rect.y);
            let bottom = (previous.y + previous.height).min(rect.y + rect.height);
            let gap =
                (rect.x - (previous.x + previous.width)).max(previous.x - (rect.x + rect.width));
            let height = previous.height.min(rect.height);
            if height > 0.0 && bottom - y >= height * 0.4 && gap <= height * 0.7 {
                let left = previous.x.min(rect.x);
                let top = previous.y.min(rect.y);
                let right = (previous.x + previous.width).max(rect.x + rect.width);
                let bottom = (previous.y + previous.height).max(rect.y + rect.height);
                *previous = PdfPageBounds {
                    x: left,
                    y: top,
                    width: right - left,
                    height: bottom - top,
                };
                continue;
            }
        }
        boxes.push(rect);
    }
    boxes
}
