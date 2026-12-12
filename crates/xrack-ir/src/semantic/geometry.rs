use super::*;

pub fn geometry_property(name: &str) -> Option<Type> {
    if builtins::scene_texture_size_axis(name).is_some() {
        return Some(Type::Int);
    }
    Some(match name {
        "layout-x"
        | "layout-y"
        | "layout-width"
        | "layout-height"
        | "window-bounds-x"
        | "window-bounds-y"
        | "window-bounds-width"
        | "window-bounds-height"
        | "available-width"
        | "available-height"
        | "baseline-offset" => Type::Length,
        "layout-ready" | "preload-ready" => Type::Bool,
        _ => return None,
    })
}

pub(super) fn item_pane(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Pane | ItemKind::ControlFrame)
}

pub fn is_window(kind: &str) -> bool {
    item_is_window(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_is_window(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Window | ItemKind::ApplicationWindow)
}

pub(super) fn content_geometry_owner(kind: &str) -> bool {
    item_content_geometry_owner(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

fn item_content_geometry_owner(kind: ItemKind) -> bool {
    item_pane(kind) || kind == ItemKind::ApplicationWindow
}

pub(super) fn geometry_property_for(kind: &str, name: &str) -> Option<Type> {
    item_geometry_property_for(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub(super) fn spatial_pose_property_for(kind: ItemKind, name: &str) -> Option<Type> {
    if kind == ItemKind::Camera2D && name == "screen-center" {
        return Some(Type::Point2D);
    }
    builtins::scene_node_pose_property_for(kind, name)
}

pub(super) fn item_geometry_property_for(kind: ItemKind, name: &str) -> Option<Type> {
    if let Some(ty) = spatial_pose_property_for(kind, name) {
        return Some(ty);
    }
    if !item_geometry_owner(kind)
        || matches!(name, "available-width" | "available-height")
            && !item_content_geometry_owner(kind)
        || builtins::scene_texture_size_axis(name).is_some() && kind != ItemKind::SceneView3D
        || name == "preload-ready" && !item_is_window(kind) && kind != ItemKind::SceneView3D
    {
        return None;
    }
    geometry_property(name)
}

pub fn geometry_owner(kind: &str) -> bool {
    item_geometry_owner(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_geometry_owner(kind: ItemKind) -> bool {
    !item_nonvisual_element(kind)
        && !matches!(
            kind,
            ItemKind::ComboPopup | ItemKind::TableColumn | ItemKind::SystemTrayIcon
        )
}

const HORIZONTAL_ANCHOR_LINES: &str = "left right horizontal-center";
const VERTICAL_ANCHOR_LINES: &str = "top bottom vertical-center baseline";
const ANCHOR_TARGETS: &[(&str, &str)] = &[
    ("anchor-fill", ""),
    ("anchor-center-in", ""),
    ("anchor-left", HORIZONTAL_ANCHOR_LINES),
    ("anchor-right", HORIZONTAL_ANCHOR_LINES),
    ("anchor-horizontal-center", HORIZONTAL_ANCHOR_LINES),
    ("anchor-top", VERTICAL_ANCHOR_LINES),
    ("anchor-bottom", VERTICAL_ANCHOR_LINES),
    ("anchor-vertical-center", VERTICAL_ANCHOR_LINES),
    ("anchor-baseline", VERTICAL_ANCHOR_LINES),
];

const ANCHOR_MARGINS: &[&str] = &[
    "anchor-margin",
    "anchor-left-margin",
    "anchor-right-margin",
    "anchor-top-margin",
    "anchor-bottom-margin",
];

pub fn is_anchor_property(name: &str) -> bool {
    ANCHOR_MARGINS.contains(&name) || anchor_target_lines(name).is_some()
}

/// An empty line list denotes an anchor to a whole item.
pub fn anchor_target_lines(name: &str) -> Option<&'static str> {
    ANCHOR_TARGETS
        .iter()
        .find_map(|&(property, lines)| (property == name).then_some(lines))
}

/// Warn about authored sizes whose axis is always supplied by parent anchors.
/// Run on source that has already passed semantic validation.
pub fn anchor_size_warnings(document: &ast::Document) -> Vec<Diagnostic> {
    const AXES: [(&str, &str, &str); 2] = [
        ("width", "anchor-left", "anchor-right"),
        ("height", "anchor-top", "anchor-bottom"),
    ];

    fn walk(members: &[Member], visit: &mut impl FnMut(&Member)) {
        for member in members {
            visit(member);
            match member {
                Member::Element(element) => walk(&element.members, visit),
                Member::SlotFill { members, .. } => walk(members, visit),
                _ => {}
            }
        }
    }

    fn parent_anchor(binding: &ast::Binding) -> bool {
        if binding.two_way {
            return false;
        }
        let target = match &binding.value.kind {
            ExprKind::Reference(target) => target.as_str(),
            ExprKind::Literal {
                value,
                ty: Type::String,
            } => {
                let Some(text) = value
                    .strip_prefix('"')
                    .and_then(|value| value.strip_suffix('"'))
                else {
                    return false;
                };
                text
            }
            _ => return false,
        };
        if binding.name == "anchor-fill" {
            return target == "parent";
        }
        target.strip_prefix("parent.").is_some_and(|line| {
            anchor_target_lines(&binding.name).is_some_and(|lines| {
                lines
                    .split_ascii_whitespace()
                    .any(|allowed| line == allowed)
            })
        })
    }

    let components: BTreeMap<_, _> = document
        .components
        .iter()
        .map(|component| (component.name.as_str(), component))
        .collect();
    let mut state_axes = BTreeMap::<&str, [bool; 2]>::new();
    for component in &document.components {
        let mut changed = [false; 2];
        walk(&component.members, &mut |member| {
            if let Member::States(block) = member {
                for change in block.states.iter().flat_map(|state| &state.changes) {
                    let name = change.name.rsplit('.').next().unwrap_or_default();
                    for (axis, (_, start, end)) in AXES.iter().enumerate() {
                        changed[axis] |= name == "anchor-fill" || name == *start || name == *end;
                    }
                }
            }
        });
        // A derived component can change anchors declared in a base component.
        let mut current = Some(component);
        while let Some(component) = current {
            let axes = state_axes.entry(component.name.as_str()).or_default();
            let combined = [axes[0] || changed[0], axes[1] || changed[1]];
            if combined == *axes {
                break;
            }
            *axes = combined;
            current = components.get(component.base.as_str()).copied();
        }
    }

    let mut warnings = Vec::new();
    for component in &document.components {
        let changed = state_axes
            .get(component.name.as_str())
            .copied()
            .unwrap_or_default();
        walk(&component.members, &mut |member| {
            let Member::Element(element) = member else {
                return;
            };
            let bindings = &element.members;
            let fill = named_binding(bindings, "anchor-fill").is_some_and(parent_anchor);
            for (axis, (size, start, end)) in AXES.iter().enumerate() {
                let Some(binding) = named_binding(bindings, size) else {
                    continue;
                };
                if changed[axis] || binding.two_way {
                    continue;
                }
                let start_anchor = named_binding(bindings, start);
                let end_anchor = named_binding(bindings, end);
                if start_anchor.map_or(fill, parent_anchor)
                    && end_anchor.map_or(fill, parent_anchor)
                {
                    let anchors = match (start_anchor, end_anchor) {
                        (Some(_), Some(_)) => format!("`{start}` and `{end}`"),
                        _ => "`anchor-fill`".into(),
                    };
                    warnings.push(Diagnostic {
                        span: binding.span,
                        message: format!(
                            "`{size}` does not set the actual layout size because both edges are set by {anchors}"
                        ),
                    });
                }
            }
        });
    }
    warnings
}

pub fn anchor_placement_allowed(parent: &str, child: &str) -> bool {
    if !geometry_owner(child) {
        return false;
    }
    if matches!(parent, "Page" | "ApplicationWindow")
        && matches!(child, "PageHeader" | "PageFooter")
        || parent == "ApplicationWindow" && child == "MenuBar"
    {
        return false;
    }
    !matches!(
        parent,
        "HorizontalLayout"
            | "VerticalLayout"
            | "HorizontalBox"
            | "VerticalBox"
            | "GridLayout"
            | "FlowLayout"
            | "FlexboxLayout"
            | "Row"
            | "StackLayout"
            | "StackView"
            | "SwipeView"
            | "SplitView"
            | "ListView"
            | "StandardListView"
            | "GridView"
            | "TreeView"
            | "TableView"
            | "StandardTableView"
            | "TableRow"
            | "TreeRow"
            | "TabBar"
            | "TabWidget"
            | "Loader"
            | "DynamicContainer"
            | "ToolBar"
            | "MenuBar"
            | "Dialog"
            | "Drawer"
            | "PopupWindow"
            | "Menu"
            | "GroupBox"
            | "Expander"
            | "RadioGroup"
            | "DialogButtonBox"
            | "SwipeContent"
            | "SwipeLeft"
            | "SwipeRight"
            | "PageHeader"
            | "PageFooter"
            | "TimePicker"
            | "SwipeDelegate"
    ) && !matches!(
        child,
        "ButtonContent"
            | "ComboContent"
            | "ComboIndicator"
            | "ProgressTrack"
            | "ProgressFill"
            | "SliderHandle"
            | "RangeLowerHandle"
            | "RangeUpperHandle"
            | "ScrollTrack"
            | "ScrollThumb"
            | "SpinUpIndicator"
            | "SpinDownIndicator"
            | "ToggleIndicator"
            | "SwitchThumb"
            | "SplitHandle"
    )
}

const LAYOUT_ITEM_PROPERTIES: &[(&str, Type)] = &[
    ("x", Type::Length),
    ("y", Type::Length),
    ("width", Type::Length),
    ("height", Type::Length),
    ("min-width", Type::Length),
    ("min-height", Type::Length),
    ("preferred-width", Type::Length),
    ("preferred-height", Type::Length),
    ("max-width", Type::Length),
    ("max-height", Type::Length),
    ("transform-origin-x", Type::Length),
    ("transform-origin-y", Type::Length),
    ("horizontal-stretch", Type::Float),
    ("vertical-stretch", Type::Float),
    ("z", Type::Float),
    ("opacity", Type::Float),
    ("transform-rotation", Type::Float),
    ("transform-scale", Type::Float),
    ("transform-scale-x", Type::Float),
    ("transform-scale-y", Type::Float),
    ("transform", Type::Transform2D),
    ("visible", Type::Bool),
    ("cache-rendering-hint", Type::Bool),
    ("layout-direction", Type::LayoutDirection),
    ("layout-order", Type::Int),
    ("row", Type::Int),
    ("col", Type::Int),
    ("rowspan", Type::Int),
    ("colspan", Type::Int),
    ("cross-axis-self-alignment", Type::CrossAxisAlignment),
];

pub fn layout_item_property_names() -> impl Iterator<Item = &'static str> {
    LAYOUT_ITEM_PROPERTIES
        .iter()
        .map(|(name, _)| *name)
        .chain(ANCHOR_TARGETS.iter().map(|(name, _)| *name))
        .chain(ANCHOR_MARGINS.iter().copied())
}

pub fn layout_item_property(name: &str) -> Option<Type> {
    LAYOUT_ITEM_PROPERTIES
        .iter()
        .find(|(property, _)| *property == name)
        .map(|(_, ty)| ty.clone())
        .or_else(|| ANCHOR_MARGINS.contains(&name).then_some(Type::Length))
        .or_else(|| anchor_target_lines(name).map(|_| Type::String))
}

pub(super) fn item_linear_layout(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::VerticalBox
            | ItemKind::HorizontalBox
            | ItemKind::VerticalLayout
            | ItemKind::HorizontalLayout
            | ItemKind::FlowLayout
            | ItemKind::FlexboxLayout
            | ItemKind::ToolBar
            | ItemKind::DialogButtonBox
            | ItemKind::PopupWindow
            | ItemKind::SwipeContent
            | ItemKind::SwipeLeft
            | ItemKind::SwipeRight
            | ItemKind::GroupBox
            | ItemKind::Expander
            | ItemKind::TimePicker
            | ItemKind::PageHeader
            | ItemKind::PageFooter
    )
}

pub(super) fn anchor_reference(
    property: &str,
    expr: &ast::Expr,
    scope: &Scope<'_>,
    owner: &str,
) -> Result<Option<ir::Expr>> {
    let lines = anchor_target_lines(property);
    if lines.is_none() && !ANCHOR_MARGINS.contains(&property) {
        return Ok(None);
    }
    let node = &scope.owners[owner];
    let Some(parent) = node.parent.as_deref() else {
        return fail(expr.span, "anchor requires a layout parent");
    };
    let mut parent_kind = scope.owners[parent].kind.as_str();
    while let Some(base) = scope.definitions.and_then(|defs| defs.get(parent_kind)) {
        parent_kind = base.base.as_str();
    }
    if !anchor_placement_allowed(parent_kind, &node.kind) {
        return fail(
            expr.span,
            format!(
                "`{property}` requires an absolute placement slot; `{parent_kind}` places this child"
            ),
        );
    }
    let (Some(lines), ExprKind::Reference(reference)) = (lines, &expr.kind) else {
        return Ok(None);
    };
    let whole = lines.is_empty();
    let (target, edge) = match reference.split_once('.') {
        None if whole => (reference.as_str(), None),
        Some((target, edge))
            if !whole
                && matches!(
                    edge,
                    "left"
                        | "right"
                        | "horizontal-center"
                        | "top"
                        | "bottom"
                        | "vertical-center"
                        | "baseline"
                ) =>
        {
            if !lines.split_ascii_whitespace().any(|line| line == edge) {
                return fail(
                    expr.span,
                    "anchor line must be on the same axis as the property",
                );
            }
            (target, Some(edge))
        }
        _ => return Ok(None),
    };
    let target = if target == "parent" {
        "parent"
    } else {
        let Some(node) = scope.owners.get(target) else {
            return fail(expr.span, format!("unknown anchor target `{target}`"));
        };
        if target == owner || (target != parent && node.parent.as_deref() != Some(parent)) {
            return fail(expr.span, "anchor target must be a parent or sibling");
        }
        if !geometry_owner(&node.kind) {
            return fail(expr.span, "anchor target must have layout geometry");
        }
        if target != "root" {
            scope.reference(expr.span, reference, 0, node.span, target);
        }
        if target == parent { "parent" } else { target }
    };
    let target = edge.map_or_else(|| target.to_owned(), |edge| format!("{target}.{edge}"));
    Ok(Some(ir::Expr::literal(
        Type::String,
        string_literal_spelling(&target),
        expr.span,
    )))
}
