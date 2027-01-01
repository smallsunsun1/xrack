use super::{MeasureContext, TypedItem};
use crate::{Rect, Size, TextMeasurer, linear, participates_in_flow};
use xrack_runtime::ItemKind;
use xrack_runtime::Node;

pub(crate) struct Regions {
    menu: Option<Rect>,
    header: Rect,
    pub(crate) body: Rect,
    footer: Rect,
}

impl Regions {
    pub(crate) fn new(page: &Node, bounds: Rect, text: &mut impl TextMeasurer) -> Self {
        let available = Size::new(bounds.width, bounds.height);
        let [menu, header, footer] = slots(page);
        let height = |slot: Option<usize>, text: &mut _| {
            slot.map(|index| &page.children[index])
                .filter(|child| participates_in_flow(child))
                .map_or(0.0, |child| {
                    linear::measure_with_width(child, available, Some(bounds.width), text)
                        .y
                        .preferred
                })
        };
        let menu_height = height(menu, text).min(bounds.height);
        let header_height = height(header, text).min(bounds.height - menu_height);
        let top = menu_height + header_height;
        let bottom = height(footer, text).min(bounds.height - top);
        let remaining = bounds.height - top - bottom;
        let spacing = linear::spacing(page);
        let above = gap(top, spacing).min(remaining);
        let below = gap(bottom, spacing).min(remaining - above);
        let body = Rect::new(
            bounds.x,
            bounds.y + top + above,
            bounds.width,
            remaining - above - below,
        );
        Self {
            menu: menu.map(|_| Rect::new(bounds.x, bounds.y, bounds.width, menu_height)),
            header: Rect::new(
                bounds.x,
                bounds.y + menu_height,
                bounds.width,
                header_height,
            ),
            body: linear::Padding::read(page).inner_rect(body),
            footer: Rect::new(
                bounds.x,
                bounds.y + bounds.height - bottom,
                bounds.width,
                bottom,
            ),
        }
    }

    pub(crate) fn band(&self, child: &Node) -> Option<Rect> {
        match child.kind {
            ItemKind::MenuBar => self.menu,
            ItemKind::PageHeader => Some(self.header),
            ItemKind::PageFooter => Some(self.footer),
            _ => None,
        }
    }
}

pub(crate) fn preferred_size(
    page: &Node,
    available: Size,
    text: &mut dyn crate::item::LayoutServices,
) -> Size {
    let padding = linear::Padding::read(page);
    let inner = padding.inner_size(available);
    let spacing = linear::spacing(page);
    let mut chrome = Size::default();
    let mut body = Size::default();
    for child in page
        .children
        .iter()
        .filter(|child| participates_in_flow(child))
    {
        if matches!(child.kind, ItemKind::PageHeader | ItemKind::PageFooter) {
            let size = text.preferred_size(child, available, Some(available.width));
            chrome.width = chrome.width.max(size.width);
            chrome.height += size.height + gap(size.height, spacing);
        } else {
            let size = text.preferred_size(child, inner, None);
            body.width = body
                .width
                .max(child.length(xrack_runtime::PropertyId::X).unwrap_or(0.0) + size.width);
            body.height = body
                .height
                .max(child.length(xrack_runtime::PropertyId::Y).unwrap_or(0.0) + size.height);
        }
    }
    let padding = padding.size();
    Size::new(
        chrome.width.max(body.width + padding.width),
        chrome.height + body.height + padding.height,
    )
}

pub(crate) fn slots(node: &Node) -> [Option<usize>; 3] {
    if node.kind != ItemKind::Page && !node.application_window {
        return [None; 3];
    }
    let index = |kind| node.children.iter().position(|child| child.kind == kind);
    [
        node.application_window.then(|| index("MenuBar")).flatten(),
        index("PageHeader"),
        index("PageFooter"),
    ]
}

fn gap(height: f32, spacing: f32) -> f32 {
    if height > 0.0 { spacing } else { 0.0 }
}

pub(super) struct Page;

impl TypedItem for Page {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }

    fn paint_role(&self, _: &xrack_runtime::Node) -> super::ItemPaint {
        super::ItemPaint::Default
    }

    fn layout(&self) -> super::ItemLayout {
        super::ItemLayout::Page
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        let size = crate::page::preferred_size(cx.node, cx.available, cx.layout);
        cx.intrinsic(size)
    }
}
