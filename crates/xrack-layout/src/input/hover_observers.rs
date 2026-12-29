use crate::{Interaction, LayoutNode, Point};
use xrack_runtime::{Component, CursorShape, HoverHandle, Length, Node, PointerHandle, RowKey};

pub(crate) struct HoverEntry {
    pub path: Vec<usize>,
    pub row_key: Option<RowKey>,
    pub handle: HoverHandle,
    pub position: (Length, Length),
    pub cursor_shape: CursorShape,
}

pub struct HoverDelivery(Delivery);

enum Delivery {
    Handler {
        path: Vec<usize>,
        row_key: Option<RowKey>,
        handle: HoverHandle,
        event: &'static str,
    },
    Link {
        target: Box<crate::Target>,
        index: Option<usize>,
    },
}

struct HoveredLink {
    target: crate::Target,
    observations: Vec<xrack_runtime::GeometryTarget>,
}

impl HoveredLink {
    fn hit(input: &Interaction, scene: &Node, layout: &LayoutNode, point: Point) -> Option<Self> {
        if input.menu_open()
            || input.choice_open()
            || !scene.contains_scene_feature(xrack_runtime::SceneFeature::TextLinks)
        {
            return None;
        }
        let super::Hit::ControlPart(target, xrack_runtime::ControlAction::ActivateTextLink(_)) =
            input.hit_at(scene, layout, point)
        else {
            return None;
        };
        let observations = target.node_in(scene)?.geometry_targets().cloned().collect();
        Some(Self {
            target,
            observations,
        })
    }

    fn href(&self) -> &str {
        self.target
            .text_link
            .as_ref()
            .and_then(|link| link.document.links().get(link.index))
            .map_or("", |link| link.href.as_ref())
    }

    fn same_owner(&self, other: &Self) -> bool {
        self.target.path == other.target.path
            && self.target.row_key == other.target.row_key
            && self.target.mounted_item() == other.target.mounted_item()
            && self.target.document_revision == other.target.document_revision
            && self.target.element_id() == other.target.element_id()
            && self.observations == other.observations
    }

    fn publish(&self, href: &str) {
        for target in &self.observations {
            if let Some(handle) = target.resolve()
                && let Some(view) = handle.observed_text()
            {
                view.publish_hovered_link(href);
            }
        }
    }
}

impl HoverDelivery {
    fn new(entry: &HoverEntry, event: &'static str) -> Self {
        Self(Delivery::Handler {
            path: entry.path.clone(),
            row_key: entry.row_key,
            handle: entry.handle.clone(),
            event,
        })
    }

    pub fn apply(self, component: &mut impl Component, scene: &Node) -> bool {
        match self.0 {
            Delivery::Handler {
                path,
                row_key,
                handle,
                event,
            } => {
                scene.row_key_at(&path) == row_key
                    && scene
                        .at_path(&path)
                        .is_some_and(|node| node.hover_handle().as_ref() == Some(&handle))
                    && component.dispatch_at(scene, &path, event)
            }
            Delivery::Link { target, index } => {
                let Some(node) = target.node_in(scene) else {
                    return false;
                };
                if node.text_document_revision() != target.document_revision
                    || (index.is_some()
                        && target
                            .text_link
                            .as_ref()
                            .is_none_or(|link| node.styled_text("text") != Some(&link.document)))
                {
                    return false;
                }
                component.control_at(
                    scene,
                    &target.path,
                    xrack_runtime::ControlAction::HoverTextLink(index),
                )
            }
        }
    }
}

/// Resolve hover in a prepared frame and publish all state before delivering events.
#[derive(Default)]
pub struct HoverObservers {
    entries: Vec<HoverEntry>,
    link: Option<HoveredLink>,
    touch_area: Option<PointerHandle>,
    touch_area_cursor: CursorShape,
}

impl HoverObservers {
    pub fn cursor_shape(&self) -> CursorShape {
        std::iter::once(self.touch_area_cursor)
            .chain(self.entries.iter().map(|entry| entry.cursor_shape))
            .find(|shape| *shape != CursorShape::Auto)
            .unwrap_or_default()
    }

    pub fn sync(
        &mut self,
        input: &Interaction,
        scene: &Node,
        layout: &LayoutNode,
        pointer: Option<Point>,
    ) -> Vec<HoverDelivery> {
        let touch_area = pointer.and_then(|point| input.touch_area_hover(scene, layout, point));
        self.touch_area_cursor =
            touch_area.map_or(CursorShape::Auto, |(node, _)| node.cursor_shape());
        let touch_area =
            touch_area.and_then(|(node, position)| Some((node.pointer_handle()?, position)));
        let previous = self.touch_area.take();
        if let Some(previous) = previous
            && touch_area
                .as_ref()
                .is_none_or(|(handle, _)| handle != &previous)
        {
            previous.publish_hover(None);
        }
        self.touch_area = touch_area.map(|(handle, position)| {
            handle.publish_hover(Some(position));
            handle
        });
        let next = pointer.map_or_else(Vec::new, |point| input.hover_entries(scene, layout, point));
        let previous = std::mem::replace(&mut self.entries, next);
        let mut events = Vec::new();
        let next_link = pointer.and_then(|point| HoveredLink::hit(input, scene, layout, point));
        let same = self
            .link
            .as_ref()
            .zip(next_link.as_ref())
            .is_some_and(|(a, b)| a.same_owner(b));
        if !same && let Some(old) = self.link.take() {
            old.publish("");
            events.push(HoverDelivery(Delivery::Link {
                target: Box::new(old.target),
                index: None,
            }));
        }
        if let Some(link) = &next_link
            && self
                .link
                .as_ref()
                .is_none_or(|old| old.href() != link.href())
        {
            link.publish(link.href());
            events.push(HoverDelivery(Delivery::Link {
                target: Box::new(link.target.clone()),
                index: link.target.text_link_index(),
            }));
        }
        self.link = next_link;
        for old in &previous {
            if !self.entries.iter().any(|entry| entry.handle == old.handle) {
                old.handle.publish(None);
                events.push(HoverDelivery::new(old, "exited"));
            }
        }
        for entry in &self.entries {
            let old = previous.iter().find(|old| old.handle == entry.handle);
            entry.handle.publish(Some(entry.position));
            if old.is_none() {
                events.push(HoverDelivery::new(entry, "entered"));
            } else if old.is_some_and(|old| old.position != entry.position) {
                events.push(HoverDelivery::new(entry, "moved"));
            }
        }
        events
    }

    pub fn clear(&mut self) {
        if let Some(link) = self.link.take() {
            link.publish("");
        }
        self.touch_area_cursor = CursorShape::Auto;
        if let Some(handle) = self.touch_area.take() {
            handle.publish_hover(None);
        }
        for entry in self.entries.drain(..) {
            entry.handle.publish(None);
        }
    }
}
