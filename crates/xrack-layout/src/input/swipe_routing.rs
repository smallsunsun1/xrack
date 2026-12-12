use super::*;

impl Interaction {
    pub(super) fn swipe_route(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        hit: &Hit,
    ) -> Option<SwipeRoute> {
        match hit {
            Hit::Target(target)
                if scene.at_path(&target.path).is_some_and(|node| {
                    is_text_input(node.kind)
                        || is_spin_box(node.kind)
                        || combo_editable(node)
                        || matches!(
                            node.kind,
                            ItemKind::Slider
                                | ItemKind::ColorPlane
                                | ItemKind::RangeThumb
                                | ItemKind::RangeSlider
                                | ItemKind::Dial
                                | ItemKind::SplitHandle
                                | ItemKind::DelayButton
                                | ItemKind::TableCell
                                | ItemKind::TreeCell
                                | ItemKind::ComboBox
                        )
                }) =>
            {
                return None;
            }
            Hit::Target(_) | Hit::None | Hit::Blocked(_) => {}
            _ => return None,
        }
        let (path, scope_len) =
            self.gesture_hit_path(scene, layout, point, ItemKind::SwipeGestureHandler)?;
        let targets = (scope_len..=path.len())
            .rev()
            .filter_map(|depth| SwipeTarget::new(scene, layout, &path[..depth], point))
            .collect::<Vec<_>>();
        if !targets.is_empty()
            && crate::drag::DragSession::arm(self.drag_context(scene, layout, point), point, None)
                .is_some()
        {
            return None;
        }
        (!targets.is_empty()).then_some(SwipeRoute::Pending(targets))
    }

    pub(super) fn page_swipes(
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        scope: &[usize],
        hit: &Hit,
    ) -> Vec<PageSwipe> {
        let hit_path = match hit {
            Hit::Target(target) => &target.path,
            Hit::Blocked(path) => path,
            _ => return Vec::new(),
        };
        (scope.len()..=hit_path.len())
            .rev()
            .filter_map(|depth| {
                let path = &hit_path[..depth];
                let view = scene.interactive_at_path(path)?;
                let item = layout.at_path(path)?;
                if !matches!(item_paint(view), ItemPaint::SwipeView)
                    || !view.boolean("interactive", true)
                    || !item.enabled
                    || !item.visible
                    || !(item.contains_subtree_point(point))
                {
                    return None;
                }
                let current = SwipePagePosition::from_view(view, group_index(view)?)?;
                let neighbor = |forward| {
                    let index = swipe_neighbor(view, current.index, forward)?;
                    SwipePagePosition::from_view(view, index)
                };
                let previous = neighbor(false);
                let next = neighbor(true);
                let orientation = view.orientation();
                let extent = match orientation {
                    Orientation::Horizontal => item.bounds.width,
                    Orientation::Vertical => item.bounds.height,
                };
                (previous.is_some() || next.is_some()).then(|| PageSwipe {
                    target: ScrollTarget {
                        path: path.to_vec(),
                        row_key: scene.row_key_at(path),
                        orientation,
                        id: ElementId::of(view),
                    },
                    current,
                    previous,
                    next,
                    mirrored: swipe_view_mirrored(view, item),
                    start: item.map_from_window(point).unwrap_or(point),
                    bounds: item.bounds,
                    threshold: (extent * 0.15).clamp(24.0, 96.0),
                })
            })
            .collect()
    }

    pub(super) fn page_scroll_can_move(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        route: &ScrollRoute,
        page: &PageSwipe,
        forward: bool,
    ) -> bool {
        let (axis, offsets) = match page.target.orientation {
            Orientation::Horizontal => (0, &self.horizontal_scroll_offsets),
            Orientation::Vertical => (1, &self.scroll_offsets),
        };
        let Some(target) = &route.axes[axis] else {
            return false;
        };
        if !target.path.starts_with(&page.target.path) || target.resolve(scene, layout).is_none() {
            return false;
        }
        (page.target.path.len() + 1..=target.path.len()).any(|depth| {
            let path = &target.path[..depth];
            layout.at_path(path).is_some_and(|item| {
                item.scroll_on(target.orientation).is_some_and(|scroll| {
                    let offset = pending_scroll_offset(item, offsets, path, target.orientation)
                        .unwrap_or(scroll.offset)
                        .clamp(0.0, scroll.max_offset);
                    if forward != item.scroll_axis_reversed(target.orientation) {
                        offset < scroll.max_offset
                    } else {
                        offset > 0.0
                    }
                })
            })
        })
    }

    pub(super) fn drawer_swipe(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<DrawerSwipe> {
        let active = self.active_dialog(layout);
        // Use the same window viewport that positions the drawer.
        let viewport = crate::window_safe_area(scene, layout.bounds);
        layout
            .drawer_paths()
            .iter()
            .rev()
            .filter_map(|path| {
                let node = scene.control_target(path, ControlAction::Drawer(true))?;
                let open = node.boolean("open", false);
                if active != open.then_some(path.as_slice()) {
                    return None;
                }
                let panel = modal::drawer_bounds(node, viewport);
                let edge = node.drawer_edge();
                let region = if open {
                    layout.at_path(path)?.bounds
                } else {
                    viewport
                };
                let span = modal::drawer_extent(edge, panel);
                let margin = modal::drawer_margin(node, panel);
                let activation_edge = if open { modal::opposite(edge) } else { edge };
                let distance = modal::drawer_edge_distance(activation_edge, region, point);
                (region.contains(point) && distance < margin).then(|| {
                    (
                        distance,
                        DrawerSwipe {
                            path: path.clone(),
                            row_key: scene.row_key_at(path),
                            id: ElementId::of(node),
                            edge,
                            open,
                            start: point,
                            threshold: (span * 0.2).clamp(20.0, 80.0),
                            viewport,
                            panel,
                            reveal: None,
                        },
                    )
                })
            })
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
            .map(|(_, swipe)| swipe)
    }

    pub(super) fn scroll_route_is_current(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        route: &ScrollRoute,
    ) -> bool {
        (self.active_dialog(layout).unwrap_or_default() == route.scope
            || self.popups(layout).any(|path| path == route.scope))
            && scene.row_key_at(&route.scope) == route.scope_row
            && scene.at_path(&route.scope).and_then(Node::element_id)
                == route.scope_id.as_ref().map(ElementId::as_str)
            && route
                .surface
                .as_ref()
                .is_none_or(|surface| surface.is_attached(scene, layout))
            && (!route.mouse_viewport
                || route.axes.iter().flatten().any(|target| {
                    target.resolve(scene, layout).is_some_and(|(_, item)| {
                        item.accepts_pan(target.orientation, PanDevice::LeftMouse)
                    })
                }))
    }
}
