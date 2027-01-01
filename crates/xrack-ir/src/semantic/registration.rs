//! Register element identities and member declarations before checking expressions.

use super::*;

impl<'a> Scope<'a> {
    // Register declarations first so bindings may reference later siblings.
    pub(super) fn register(
        &mut self,
        definitions: &BTreeMap<&str, &'a ast::Component>,
        members: &'a [Member],
        kind: &str,
        owner: &str,
        parent: Option<&str>,
        span: Span,
        placement: Option<&'a ast::PlacementScope>,
    ) -> Result<()> {
        if matches!(kind, "ActionGroup" | "ButtonGroup")
            && let Some(binding) = exclusive_binding(members)
            && (binding.two_way
                || !matches!(binding.value.kind, ExprKind::Literal { ty: Type::Bool, .. }))
        {
            return fail(
                binding.span,
                format!("{kind} exclusive requires a literal bool"),
            );
        }
        let instance = !is_builtin(kind);
        let object = if instance {
            definitions
                .get(kind)
                .is_some_and(|definition| definition.nonvisual)
        } else {
            owner == "root"
                && definitions
                    .get(self.component_name)
                    .is_some_and(|definition| definition.nonvisual)
        };
        if parent.is_some()
            && (kind == "SystemTrayIcon"
                || definitions
                    .get(kind)
                    .is_some_and(|definition| definition.base == "SystemTrayIcon"))
        {
            return fail(span, "SystemTrayIcon requires a top-level component");
        }
        let property_members = if instance {
            &definitions
                .get(kind)
                .ok_or_else(|| {
                    Diagnostic::unknown_component(
                        span,
                        kind,
                        format!("unknown element or component `{kind}`"),
                    )
                })?
                .members
        } else {
            members
        };
        let mut properties = BTreeMap::new();
        let mut callbacks = BTreeMap::new();
        let mut names = BTreeSet::new();
        let loader =
            matches!(kind, "Loader" | "Loader3D") || instance && definitions[kind].base == "Loader";
        // Keep window properties declared by existing applications usable by name.
        let geometry_member =
            |name: &str| is_window(kind) && window_observed_property(name).is_some();
        for p in property_members.iter().filter_map(as_property) {
            let loader_member = loader
                && matches!(
                    p.name.as_str(),
                    LOADER_SELECTED | LOADER_SOURCE | LOADER_ASYNC | "status"
                );
            if !loader_member {
                check_name(&p.name, p.span)?;
            }
            self.checked_type(&p.ty, p.span)?;
            self.record_type_reference(&p.ty, p.type_span);
            let scene_mount_property = matches!(kind, "Loader3D" | "Repeater3D" | "MeshLoader3D")
                && builtins::scene_mount_property(&p.name).is_some();
            let loader3d_progress = kind == "Loader3D" && p.name == "progress";
            let repeater_mode =
                kind == "Repeater3D" && p.name == builtins::SCENE_REPEATER_MODEL_ACCESS;
            if !names.insert(rust_name(&p.name))
                || !object
                    && !loader_member
                    && !repeater_mode
                    && !scene_mount_property
                    && !loader3d_progress
                    && !geometry_member(&p.name)
                    && builtin_property(kind, &p.name).is_some()
            {
                return fail(
                    p.span,
                    format!("duplicate or conflicting member `{}`", p.name),
                );
            }
            properties.insert(p.name.as_str(), p);
        }
        for callback in property_members.iter().filter_map(|member| {
            if let Member::Callback(callback) = member {
                Some(callback)
            } else {
                None
            }
        }) {
            if callback.signal
                && !instance
                && owner != "root"
                && !placement.is_some_and(|p| p.source_component.is_some())
            {
                return fail(callback.span, "signals must be declared on a component");
            }
            if instance && callback.private {
                continue;
            }
            if callback.signal && !instance {
                let accessor = rust_name(&callback.name);
                let reserved = matches!(
                    accessor.as_str(),
                    "new" | "try_new" | "default" | "render" | "as_weak" | "dispatch"
                );
                let conflict = property_members.iter().any(|member| match member {
                    Member::Property(p) if p.visibility != "private" => {
                        ["get", "try_get", "set", "reset", "model", "bind_model"]
                            .iter()
                            .any(|prefix| accessor == format!("{prefix}_{}", rust_name(&p.name)))
                    }
                    Member::Callback(c) if !c.signal && !c.private => {
                        ["on", "invoke", "try_invoke"]
                            .iter()
                            .any(|prefix| accessor == format!("{prefix}_{}", rust_name(&c.name)))
                    }
                    _ => false,
                });
                if reserved || conflict {
                    return fail(
                        callback.span,
                        format!(
                            "signal `{}` conflicts with a generated host method",
                            callback.name
                        ),
                    );
                }
            }
            check_name(&callback.name, callback.span)?;
            let mut parameters = BTreeSet::new();
            for (index, parameter) in callback.parameters.iter().enumerate() {
                if let Some(span) = callback.parameter_type_spans.get(index) {
                    self.record_type_reference(&parameter.ty, *span);
                }
                self.checked_type(&parameter.ty, callback.span)?;
                if !parameter.name.is_empty() {
                    check_name(&parameter.name, callback.span)?;
                    if !parameters.insert(rust_name(&parameter.name)) {
                        return fail(
                            callback.span,
                            format!("duplicate parameter `{}`", parameter.name),
                        );
                    }
                }
            }
            if let Some(ty) = &callback.return_type {
                self.checked_type(ty, callback.span)?;
                if let Some(span) = callback.result_type_span {
                    self.record_type_reference(ty, span);
                }
            }
            if !object
                && (builtin_property(kind, &callback.name).is_some()
                    && !geometry_member(&callback.name)
                    || builtin_event(kind, &callback.name))
                || !names.insert(rust_name(&callback.name))
            {
                return fail(
                    callback.span,
                    format!("duplicate or conflicting member `{}`", callback.name),
                );
            }
            callbacks.insert(callback.name.as_str(), callback);
        }
        if Rc::make_mut(&mut self.owners)
            .insert(
                owner.into(),
                Owner {
                    properties,
                    callbacks,
                    parent: parent.map(str::to_owned),
                    instance,
                    nonvisual: object,
                    placement,
                    kind: kind.into(),
                    members,
                    span,
                    repeated: false,
                },
            )
            .is_some()
        {
            return fail(span, format!("duplicate element id `{owner}`"));
        }
        if !instance {
            if kind == "ApplicationWindow" && parent.is_some() {
                return fail(span, "ApplicationWindow requires a component root");
            }
            if kind == "ToolSeparator"
                && members
                    .iter()
                    .any(|member| matches!(member, Member::Element(_)))
            {
                return fail(span, "ToolSeparator cannot contain child elements");
            }
            if kind == "SystemTrayIcon" {
                let mut menus = 0;
                for element in members.iter().filter_map(|member| match member {
                    Member::Element(element) => Some(element),
                    _ => None,
                }) {
                    if element.ty == "Menu"
                        && element.repeat.is_none()
                        && element.condition.is_none()
                    {
                        menus += 1;
                    } else if element.ty != "Action" {
                        return fail(
                            element.span,
                            "SystemTrayIcon accepts one optional static Menu and named Actions",
                        );
                    }
                }
                if menus > 1 {
                    return fail(span, "SystemTrayIcon accepts at most one Menu");
                }
            }
            if kind == "SecondaryWindow" {
                let mut children = members.iter().filter_map(|member| match member {
                    Member::Element(child) => Some(child),
                    _ => None,
                });
                if !children.next().is_some_and(|child| {
                    child.repeat.is_none()
                        && child.condition.is_none()
                        && definitions
                            .get(child.ty.as_str())
                            .is_some_and(|definition| is_window(&definition.base))
                }) || children.next().is_some()
                {
                    return fail(
                        span,
                        "SecondaryWindow requires one static instance of a Window component",
                    );
                }
            }
            let tooltips = members
                .iter()
                .filter(
                    |member| matches!(member, Member::Element(element) if element.ty == "Tooltip"),
                )
                .count();
            if tooltips > 1 {
                return fail(span, "an element can contain at most one Tooltip");
            }
            if kind == "Tooltip" {
                let mut children = members.iter().filter_map(|member| match member {
                    Member::Element(element) if !nonvisual_element(&element.ty) => Some(element),
                    _ => None,
                });
                if let Some(content) = children.next() {
                    if children.next().is_some() || members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "text")) {
                        return fail(span, "Tooltip requires text or a single content child");
                    }
                    if contains_element(
                        &content.ty,
                        &content.members,
                        definitions,
                        &mut BTreeSet::new(),
                        |kind| {
                            matches!(
                                kind,
                                "Tooltip"
                                    | "Dialog"
                                    | "Drawer"
                                    | "PopupWindow"
                                    | "TimePickerPopup"
                                    | "DatePickerPopup"
                                    | "ColorPickerPopup"
                                    | "FontPickerPopup"
                                    | "Menu"
                                    | "MenuBar"
                                    | "ListView"
                                    | "GridView"
                                    | "TableView"
                                    | "StandardTableView"
                                    | "TreeView"
                            )
                        },
                    ) {
                        return fail(
                            content.span,
                            "Tooltip content cannot be a popup or virtual view",
                        );
                    }
                }
            }
            if table_view(kind) {
                validate_table(kind, members, span)?;
            }
            if kind == "SwipeDelegate" {
                validate_swipe_delegate(members, span)?;
            }
            if kind == "TreeView" {
                let mut children = members.iter().filter_map(|member| match member {
                    Member::Element(element)
                        if !nonvisual_element(&element.ty) && element.ty != "EmptyState" =>
                    {
                        Some(element)
                    }
                    _ => None,
                });
                if !children.next().is_some_and(|child| {
                    child.ty == "TreeRow" && child.repeat.is_some() && child.condition.is_none()
                }) || children.next().is_some()
                {
                    return fail(span, "TreeView requires exactly one repeated TreeRow");
                }
            }
            if kind == "ContextMenuArea"
                && members
                    .iter()
                    .filter(
                        |member| matches!(member, Member::Element(element) if element.ty == "Menu"),
                    )
                    .count()
                    != 1
            {
                return fail(span, "ContextMenuArea requires one direct Menu");
            }
            if matches!(kind, "ListView" | "GridView") {
                let mut elements = members.iter().filter_map(|member| match member {
                    Member::Element(element)
                        if !nonvisual_element(&element.ty)
                            && !matches!(element.ty.as_str(), "EmptyState" | "SectionHeader") =>
                    {
                        Some(element)
                    }
                    _ => None,
                });
                if !elements
                    .next()
                    .is_some_and(|element| element.repeat.is_some())
                    || elements.next().is_some()
                {
                    return fail(span, format!("{kind} requires exactly one for element"));
                }
            }
            if kind == "StackView"
                && !members
                    .iter()
                    .any(|member| matches!(member, Member::Element(e) if !nonvisual_element(&e.ty)))
            {
                return fail(span, "StackView requires at least one named StackPage");
            }
            let mut page_slots = BTreeSet::new();
            for (index, m) in members.iter().enumerate() {
                if let Member::Element(e) = m {
                    if nonvisual_element(&e.ty) {
                        if e.ty == "SecondaryWindow" && (owner != "root" || !is_window(kind)) {
                            return fail(e.span, "SecondaryWindow requires a root Window parent");
                        }
                        let Some(id) = e.id.as_deref().filter(|_| {
                            (owner == "root"
                                || matches!(e.ty.as_str(), "Loader3D" | "Repeater3D")
                                || kind == "ActionGroup" && e.ty == "Action")
                                && e.repeat.is_none()
                                && e.condition.is_none()
                        }) else {
                            return fail(
                                e.span,
                                format!(
                                    "{} requires a named static declaration at the component root",
                                    e.ty
                                ),
                            );
                        };
                        check_name(id, e.span)?;
                        check_element_type(definitions, e)?;
                        if let Some(definition) = definitions.get(e.ty.as_str()) {
                            self.reference(e.type_span, "", 0, definition.span, &definition.name);
                        }
                        self.register(
                            definitions,
                            &e.members,
                            &e.ty,
                            id,
                            Some(owner),
                            e.span,
                            e.placement_scope.as_ref(),
                        )?;
                        continue;
                    }
                    if e.ty == "TreeRow" && kind != "TreeView" {
                        return fail(e.span, "TreeRow requires a TreeView parent");
                    }
                    if swipe_slot(&e.ty) && kind != "SwipeDelegate" {
                        return fail(e.span, "swipe slots require a direct SwipeDelegate parent");
                    }
                    if e.ty == "Tooltip" && e.repeat.is_some() {
                        return fail(e.span, "Tooltip cannot be a repeated child");
                    }
                    if matches!(e.ty.as_str(), "PageHeader" | "PageFooter")
                        || kind == "ApplicationWindow" && e.ty == "MenuBar"
                    {
                        if !matches!(kind, "Page" | "ApplicationWindow") || e.repeat.is_some() {
                            return fail(
                                e.span,
                                format!(
                                    "{} requires a direct Page parent or ApplicationWindow parent and cannot repeat",
                                    e.ty
                                ),
                            );
                        }
                        if !page_slots.insert(&e.ty) {
                            return fail(e.span, format!("{kind} accepts only one {}", e.ty));
                        }
                    }
                    if kind == "SplitView" && e.repeat.is_some() {
                        return fail(e.span, "SplitView panes require stable child positions");
                    }
                    if e.ty == "TableCell" && (kind != "TableRow" || e.repeat.is_some()) {
                        return fail(e.span, "TableCell must be a direct cell of TableRow");
                    }
                    if matches!(kind, "TableCell" | "TreeCell")
                        || kind == "StandardListView"
                            && !matches!(e.ty.as_str(), "EmptyState" | "SectionHeader")
                    {
                        return fail(e.span, format!("{kind} cannot contain child elements"));
                    }
                    if kind == "TimePicker" || picker_popup(kind) {
                        return fail(e.span, format!("{kind} uses built-in picker children"));
                    }
                    if kind == "DialogButtonBox"
                        && (!matches!(e.ty.as_str(), "Button" | "DialogButton" | "StandardButton")
                            || e.repeat.is_some())
                    {
                        return fail(
                            e.span,
                            "DialogButtonBox requires direct button children without repetition",
                        );
                    }
                    if (builtins::indexed_selector(kind)
                        || matches!(
                            kind,
                            "RangeSlider"
                                | "Dial"
                                | "Calendar"
                                | "MonthGrid"
                                | "DayOfWeekRow"
                                | "WeekNumberColumn"
                                | "Tumbler"
                                | "PathView"
                                | "Spinner"
                                | "BusyIndicator"
                        ))
                        && e.ty != "Tooltip"
                        && !control_part_parents(&e.ty).contains(&kind)
                        && !(kind == "MonthGrid" && e.ty == "DayCell")
                    {
                        return fail(
                            e.span,
                            if kind == "RangeSlider" {
                                "RangeSlider only accepts handle parts and Tooltip children".into()
                            } else {
                                format!("{kind} only accepts Tooltip children")
                            },
                        );
                    }
                    if e.ty == "DayCell" {
                        if kind != "MonthGrid"
                            || e.id.is_some()
                            || e.repeat.is_some()
                            || e.condition.is_some()
                        {
                            return fail(
                                e.span,
                                "DayCell requires an anonymous template directly in MonthGrid",
                            );
                        }
                        if !page_slots.insert(&e.ty) {
                            return fail(e.span, "MonthGrid accepts only one DayCell");
                        }
                    }
                    let physics_parents = builtins::spatial_physics_parents(&e.ty);
                    if !physics_parents.is_empty() && !physics_parents.contains(&kind) {
                        return fail(
                            e.span,
                            format!(
                                "{} requires a direct {} parent",
                                e.ty,
                                physics_parents.join(" or ")
                            ),
                        );
                    }
                    if matches!(kind, "CollisionShape3D" | "PhysicsJoint3D")
                        || (kind == "RigidBody3D"
                            && ItemKind::from_name(&e.ty).is_none_or(|kind| !kind.is_spatial()))
                    {
                        return fail(e.span, format!("{} cannot contain {}", kind, e.ty));
                    }
                    let parents = control_part_parents(&e.ty);
                    if !parents.is_empty() {
                        if !parents.contains(&delegate_base(kind).unwrap_or(kind))
                            || e.repeat.is_some()
                            || e.condition.is_some()
                        {
                            return fail(
                                e.span,
                                format!(
                                    "{} requires a static child of {}",
                                    e.ty,
                                    parents.join(" or ")
                                ),
                            );
                        }
                        if !page_slots.insert(&e.ty) {
                            return fail(e.span, format!("{kind} accepts at most one {}", e.ty));
                        }
                    }
                    if e.ty == "SectionHeader"
                        && (e.id.is_some() || !members.iter().any(|member| {
                            matches!(member, Member::Binding(binding) if binding.name == "section-field")
                        }))
                    {
                        return fail(e.span, "SectionHeader requires an anonymous template in a list with section-field");
                    }
                    if matches!(
                        e.ty.as_str(),
                        "ComboOption" | "TumblerOption" | "PathViewOption"
                    ) && e.id.is_some()
                    {
                        return fail(e.span, format!("{} templates are anonymous", e.ty));
                    }
                    if e.ty == "SplitHandle" {
                        if kind != "SplitView"
                            || e.id.is_some()
                            || e.repeat.is_some()
                            || e.condition.is_some()
                        {
                            return fail(
                                e.span,
                                "SplitHandle requires an anonymous template directly in SplitView",
                            );
                        }
                        if !page_slots.insert(&e.ty) {
                            return fail(e.span, "SplitView accepts only one SplitHandle");
                        }
                    }
                    if (e.ty == "TableColumn" && !table_view(kind))
                        || (e.ty == "TableRow" && kind != "TableView")
                    {
                        return fail(
                            e.span,
                            format!("{} must be a direct child of TableView", e.ty),
                        );
                    }
                    if matches!(kind, "MenuItem" | "MenuSeparator")
                        || kind == "MenuBar" && e.ty != "Menu"
                        || kind == "Menu"
                            && !matches!(e.ty.as_str(), "Menu" | "MenuItem" | "MenuSeparator")
                        || e.ty == "Menu"
                            && !matches!(
                                kind,
                                "MenuBar" | "Menu" | "ContextMenuArea" | "SystemTrayIcon"
                            )
                        || matches!(e.ty.as_str(), "MenuItem" | "MenuSeparator") && kind != "Menu"
                    {
                        return fail(e.span, format!("{} is not a valid child of {kind}", e.ty));
                    }
                    let row_delegate = !is_builtin(&e.ty) && {
                        let mut ancestor = Some(owner);
                        let mut found = false;
                        while let Some(key) = ancestor {
                            let element = &self.owners[key];
                            if matches!(element.kind.as_str(), "TableRow" | "TreeRow")
                                || (matches!(
                                    element.kind.as_str(),
                                    "SwipePage" | "Tab" | "StackItem"
                                ) && element.repeated)
                            {
                                found = true;
                                break;
                            }
                            ancestor = element.parent.as_deref();
                        }
                        found
                    };
                    if !is_builtin(&e.ty) && (e.repeat.is_some() || row_delegate) {
                        if e.repeat.is_some() && e.id.is_some() {
                            return fail(e.span, "repeated component instances must be anonymous");
                        }
                        if contains_element(
                            &e.ty,
                            &e.members,
                            definitions,
                            &mut BTreeSet::new(),
                            |kind| is_window(kind) || kind == "SecondaryWindow",
                        ) {
                            return fail(
                                e.span,
                                format!("{kind} delegates cannot contain a window"),
                            );
                        }
                    }
                    let required = match kind {
                        "RadioGroup" => Some("RadioButton"),
                        "TabWidget" => Some("Tab"),
                        "TabBar" => Some("TabButton"),
                        "SwipeView" => Some("SwipePage"),
                        "StackView" => Some("StackPage"),
                        _ => None,
                    };
                    if let Some(required) = required
                        && (delegate_base(&e.ty).unwrap_or(&e.ty) != required
                            || (kind != "RadioGroup" && e.condition.is_some())
                            || (kind == "StackView" && e.repeat.is_some()))
                    {
                        return fail(
                            e.span,
                            if kind == "RadioGroup" {
                                "RadioGroup requires RadioButton children".to_owned()
                            } else {
                                format!("{kind} requires static {required} children")
                            },
                        );
                    }
                    if kind == "StackLayout"
                        && e.ty != "StackItem"
                        && (e.repeat.is_some() || named_binding(members, "current-value").is_some())
                    {
                        return fail(
                            e.span,
                            "StackLayout requires StackItem children for repetition or current-value",
                        );
                    }
                    if builtins::navigation_group(kind)
                        && builtins::navigation_option(&e.ty)
                        && named_binding(members, "current-value").is_some()
                        && named_binding(&e.members, "value").is_none()
                    {
                        return fail(
                            e.span,
                            format!(
                                "{} requires value when {kind} selects by current-value",
                                e.ty
                            ),
                        );
                    }
                    if kind == "StackView" && e.id.is_none() {
                        return fail(e.span, "StackPage requires a route ID");
                    }
                    if builtins::navigation_group(kind)
                        && e.repeat.is_some()
                        && members
                            .iter()
                            .filter(|member| matches!(member, Member::Element(_)))
                            .count()
                            != 1
                    {
                        return fail(
                            e.span,
                            format!("a repeated {} must be the only option", e.ty),
                        );
                    }
                    if (delegate_base(kind).unwrap_or(kind) == "RadioButton"
                        && e.ty != "ToggleIndicator")
                        || (kind == "TabButton" && e.ty != "ButtonContent")
                    {
                        return fail(e.span, format!("{kind} cannot contain child elements"));
                    }
                    let virtual_radio = e.ty == "RadioDelegate"
                        && e.repeat.is_some()
                        && matches!(kind, "ListView" | "GridView");
                    if (delegate_base(&e.ty).unwrap_or(&e.ty) == "RadioButton" && kind != "RadioGroup"
                        && !virtual_radio
                        && !e.members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "group")))
                        || (e.ty == "Tab" && kind != "TabWidget")
                        || (e.ty == "TabButton" && kind != "TabBar")
                        || (e.ty == "SwipePage" && kind != "SwipeView")
                        || (e.ty == "StackItem" && kind != "StackLayout")
                        || (e.ty == "StackPage" && kind != "StackView")
                    {
                        return fail(
                            e.span,
                            format!("{} requires a matching selection container", e.ty),
                        );
                    }
                    if e.ty == "Row" && kind != "GridLayout" {
                        return fail(e.span, "Row must be a direct child of GridLayout");
                    }
                    if let Some(id) = &e.id {
                        check_name(id, e.span)?;
                    }
                    let child = key(e, owner, index);
                    check_element_type(definitions, e)?;
                    let source_type = e
                        .placement_scope
                        .as_ref()
                        .and_then(|placement| placement.source_component.as_deref())
                        .unwrap_or(&e.ty);
                    if let Some(definition) = definitions.get(source_type) {
                        self.reference(e.type_span, "", 0, definition.span, &definition.name);
                    }
                    self.register(
                        definitions,
                        &e.members,
                        &e.ty,
                        &child,
                        Some(owner),
                        e.span,
                        e.placement_scope.as_ref(),
                    )?;
                    if let Some(registered) = Rc::make_mut(&mut self.owners).get_mut(&child) {
                        registered.repeated = e.repeat.is_some();
                    }
                }
            }
        }
        Ok(())
    }
}
