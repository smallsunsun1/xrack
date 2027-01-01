use super::{
    ArrangeContext, HitBehavior, ItemPaint, ItemRef, MeasureContext, SizePolicy, TypedItem,
};
use crate::{LayoutNode, Point, Rect, Size, grid::Placement};
use std::{collections::BTreeMap, rc::Rc};
use xrack_runtime::{
    CustomItem, CustomItemChange, CustomItemContext, CustomItemId, CustomItemPlacement,
    CustomItemRect, Node, SceneFeature,
};

pub(super) use xrack_runtime::items::Native;

fn rectangle(rect: Rect) -> CustomItemRect {
    CustomItemRect::new(rect.x, rect.y, rect.width, rect.height)
}

fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

fn size(value: f32) -> f32 {
    finite(value).max(0.0)
}

#[doc(hidden)]
pub fn custom_item_context<'a>(node: &'a Node, layout: &LayoutNode) -> CustomItemContext<'a> {
    let bounds = layout.bounds;
    let clipped = layout.clip_rect(bounds);
    let visible = layout.visible && clipped.width > 0.0 && clipped.height > 0.0;
    CustomItemContext::for_node(
        node,
        CustomItemPlacement {
            bounds: CustomItemRect::new(0.0, 0.0, bounds.width, bounds.height),
            window_bounds: rectangle(layout.window_bounds(bounds)),
            visible_bounds: if visible {
                CustomItemRect::new(
                    clipped.x - bounds.x,
                    clipped.y - bounds.y,
                    clipped.width,
                    clipped.height,
                )
            } else {
                CustomItemRect::default()
            },
            visible,
            enabled: layout.enabled,
        },
    )
}

impl TypedItem for Native {
    type Properties = xrack_runtime::CustomItemProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::Content;
        cx.content(Content::Native)
    }

    fn size_policy(&self, _node: &Node) -> SizePolicy {
        SizePolicy::INTRINSIC
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        let measured = cx.node.custom_item().map_or([0.0; 2], |item| {
            cx.node.polish_custom_item(&item);
            item.measure(
                cx.node.custom_item_data(),
                [cx.available.width, cx.available.height],
            )
        });
        cx.intrinsic(Size::new(size(measured[0]), size(measured[1])))
    }

    fn baseline(&self, node: &Node, size: Size, _text: &mut dyn super::LayoutServices) -> f32 {
        node.custom_item().map_or(0.0, |item| {
            item.baseline(node.custom_item_data(), [size.width, size.height])
        })
    }

    fn arrange(&self, cx: &mut ArrangeContext<'_>) -> Option<Vec<Placement>> {
        let item = cx
            .node
            .custom_item()
            .filter(|_| !cx.node.children.is_empty())?;
        let bounds = cx.bounds;
        let local = Rect::new(0.0, 0.0, bounds.width, bounds.height);
        let mut children: Vec<_> = cx
            .node
            .children
            .iter()
            .map(|child| rectangle(cx.layout.absolute_child(child, local)))
            .collect();
        cx.node.polish_custom_item(&item);
        item.arrange(
            CustomItemContext::for_node(
                cx.node,
                CustomItemPlacement {
                    bounds: rectangle(local),
                    window_bounds: rectangle(bounds),
                    visible_bounds: rectangle(local),
                    visible: true,
                    enabled: cx.enabled,
                },
            ),
            &mut children,
        );
        let mut positions: Vec<_> = children
            .into_iter()
            .map(|child| {
                Rect::new(
                    bounds.x + finite(child.x),
                    bounds.y + finite(child.y),
                    size(child.width),
                    size(child.height),
                )
            })
            .collect();
        crate::engine::anchors::apply(
            &cx.node.children,
            bounds,
            &mut positions,
            cx.layout,
            |_| false,
            None,
        );
        Some(positions.into_iter().map(Placement::plain).collect())
    }

    fn reserves_pointer_drag(&self, node: &Node) -> bool {
        node.custom_item()
            .is_some_and(|item| item.reserves_pointer_drag(node.custom_item_data()))
    }

    fn focusable(&self, node: &Node) -> bool {
        node.custom_item_properties().is_some_and(|p| p.focusable)
            && node
                .custom_item()
                .is_some_and(|item| item.focusable(node.custom_item_data()))
    }

    fn event(&self, item: ItemRef<'_, '_>, event: super::ItemEvent) -> Option<super::ItemAction> {
        let super::ItemEvent::Navigate(key) = event else {
            return None;
        };
        item.node.custom_range()?;
        super::slider::range_key(
            key,
            true,
            true,
            item.layout.layout_direction == xrack_runtime::LayoutDirection::RightToLeft,
        )
    }

    fn contains(&self, item: ItemRef<'_, '_>, point: Point) -> bool {
        item.node.custom_item().is_some_and(|definition| {
            definition.contains(
                custom_item_context(item.node, item.layout),
                [point.x, point.y],
            )
        })
    }

    fn hit_behavior(&self, node: &Node) -> HitBehavior {
        if node.custom_item().is_some() {
            HitBehavior::TouchArea
        } else {
            HitBehavior::ChildrenOnly
        }
    }

    fn paint_role(&self, _node: &Node) -> ItemPaint {
        ItemPaint::CustomItem
    }
}

struct Observed {
    definition: Rc<dyn CustomItem>,
    node: Node,
    placement: CustomItemPlacement,
}

impl Observed {
    fn notify(&self, change: CustomItemChange) {
        if let Some(handle) = self.node.geometry_handle() {
            if change == CustomItemChange::Unmounted {
                handle.release_custom_item();
            } else {
                handle.publish_custom_item_placement(self.placement);
            }
        }
        self.definition.changed(
            CustomItemContext::for_node(&self.node, self.placement),
            change,
        );
        if change == CustomItemChange::Unmounted {
            self.definition.release_resources();
        }
    }
}

/// The observer runs after layout publication. Its last placement and node
/// identity are available for the unmount notification.
#[derive(Default)]
pub(crate) struct CustomItemObservers(BTreeMap<CustomItemId, Observed>);

impl CustomItemObservers {
    pub(crate) fn sync(&mut self, scene: &Node, layout: &LayoutNode) {
        fn collect(node: &Node, layout: &LayoutNode, next: &mut BTreeMap<CustomItemId, Observed>) {
            if !node.contains_scene_feature(SceneFeature::CustomItem) {
                return;
            }
            if let Some(definition) = node.custom_item()
                && let Some(handle) = node.geometry_handle()
            {
                let context = custom_item_context(node, layout);
                handle.publish_custom_item_placement(context.placement);
                definition.publish_widget(node);
                if let Some(id) = context.state.id {
                    next.insert(
                        id,
                        Observed {
                            definition,
                            node: node.clone(),
                            placement: context.placement,
                        },
                    );
                }
            }
            for (_, child, item) in layout.children_in_scene_order(node) {
                collect(child, item, next);
            }
        }

        let mut next = BTreeMap::new();
        collect(scene, layout, &mut next);
        let mut previous = std::mem::replace(&mut self.0, next);
        for (id, current) in &self.0 {
            match previous.remove(id) {
                Some(old) if Rc::ptr_eq(&old.definition, &current.definition) => {
                    if old.placement != current.placement {
                        current.notify(CustomItemChange::Placement {
                            previous: old.placement,
                        });
                    }
                }
                old => {
                    if let Some(old) = old {
                        old.notify(CustomItemChange::Unmounted);
                    }
                    current.notify(CustomItemChange::Mounted);
                }
            }
        }
        for old in previous.into_values() {
            old.notify(CustomItemChange::Unmounted);
        }
    }
}

impl Drop for CustomItemObservers {
    fn drop(&mut self) {
        for item in self.0.values() {
            item.notify(CustomItemChange::Unmounted);
        }
    }
}

impl crate::Interaction {
    pub fn focused_text_client<'a>(&self, scene: &'a Node) -> Option<&'a Node> {
        let node = self.focused.as_ref()?.node_in(scene)?;
        node.text_client()?;
        Some(node)
    }

    pub fn custom_ime_area(&self, scene: &Node, layout: &LayoutNode) -> Option<Rect> {
        let client = self.focused_text_client(scene)?.text_client()?;
        let item = layout.at_path(&self.focused.as_ref()?.path)?;
        let c = client.caret;
        let visible = item.visible_window_bounds(Rect::new(
            item.bounds.x + c.x,
            item.bounds.y + c.y,
            c.width.max(1.),
            c.height.max(1.),
        ));
        (visible.width > 0.0 && visible.height > 0.0).then_some(visible)
    }

    pub fn send_text_event(&self, scene: &Node, event: xrack_runtime::TextClientEvent<'_>) -> bool {
        self.focused_text_client(scene)
            .is_some_and(|node| node.send_text_event(event))
    }
}
