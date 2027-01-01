//! Recognize completion contexts, permitted children, expected values, and units.

use super::*;

pub(super) fn anchor_completion_allowed(index: &Index<'_>, scope: usize, property: &str) -> bool {
    if !xrack_ir::semantic::is_anchor_property(property) {
        return true;
    }
    let Role::Element { kind, .. } = index.scopes[scope].role else {
        return false;
    };
    let Some(parent) = index.element(index.scopes[scope].parent) else {
        return false;
    };
    match index.scopes[parent].role {
        Role::Element { kind: parent, .. } | Role::Component { base: parent, .. } => {
            xrack_ir::semantic::anchor_placement_allowed(parent, kind)
        }
        _ => true,
    }
}

pub(super) fn view_clause(head: &[&Token<'_>]) -> Option<(usize, ViewClause)> {
    let kind = match head.first()?.text {
        "if" => ViewClause::Conditional,
        "for" if head.iter().any(|token| token.text == "in") => ViewClause::Repeated,
        _ => return None,
    };
    let (mut nested, mut ternary) = (0usize, 0usize);
    for (i, token) in head.iter().enumerate().skip(1) {
        match token.text {
            "(" | "[" => nested += 1,
            ")" | "]" => nested = nested.checked_sub(1)?,
            "?" if nested == 0 => ternary += 1,
            ":" if nested == 0 && ternary > 0 => ternary -= 1,
            ":" if nested == 0 && i > 1 => return Some((i, kind)),
            _ => {}
        }
    }
    None
}

pub(crate) fn view_child_trigger(header: &str) -> bool {
    if !header.ends_with(':') {
        return false;
    }
    let tokens = editor_tokens::scan(header);
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let head = statement_head(&code);
    view_clause(head).is_some_and(|(separator, _)| {
        code.last()
            .is_some_and(|last| last.range.end == header.len())
            && separator + 1 == head.len()
    })
}

pub(crate) fn game_literal_trigger(
    text: &str,
    cursor: usize,
    workspace: Option<&Workspace<'_>>,
) -> Vec<Value> {
    let tokens = editor_tokens::scan(text);
    let source = Source::new(text);
    if let Some(workspace) = workspace
        && let Some(items) = imports::actor::complete(&source, &tokens, cursor, workspace)
            .or_else(|| imports::resource_values(text, &source, &tokens, cursor, workspace))
            .or_else(|| imports::blend_point_clip_values(text, &source, &tokens, cursor, workspace))
            .or_else(|| {
                imports::animation_player_clip_values(text, &source, &tokens, cursor, workspace)
            })
    {
        return items;
    }
    if !state_machine::may_apply(text) {
        return vec![];
    }
    let code = tokens.iter().filter(|t| t.code()).collect::<Vec<_>>();
    state_machine::complete(text, &source, &tokens, &code, cursor).unwrap_or_default()
}

pub(crate) fn import_path_trigger(text: &str, cursor: usize) -> bool {
    imports::module_import_at(&editor_tokens::scan(text), cursor).is_some()
}

pub(super) fn statement_head<'a, 't>(code: &'t [&'t Token<'a>]) -> &'t [&'t Token<'a>] {
    &code[code
        .iter()
        .rposition(|token| matches!(token.text, "{" | "}" | ";"))
        .map_or(0, |i| i + 1)..]
}

pub(super) fn child_types<'a>(
    index: &Index<'a>,
    scope: usize,
    items: &mut Items<'a>,
    named: bool,
    clause: Option<ViewClause>,
) {
    items.element_snippet = true;
    if named
        && clause.is_none()
        && let Ok(library) = xrack_parser::collection_library()
    {
        for component in &library.components {
            if let Some((name, _)) = component.name.split_once('<') {
                items.add(name, CLASS, &component.name);
            }
        }
    }
    let role = index.scopes[scope].role;
    let parent = index.element(scope).map(|owner| index.scopes[owner].role);
    let kind = match parent {
        Some(Role::Component { base, .. } | Role::Element { kind: base, .. }) => base,
        _ => "",
    };
    match (kind, clause) {
        ("TableColumn", None) if !named => {
            items.builtin_elements(xrack_ir::semantic::visual_template_item)
        }
        ("TableColumn", _) => {}
        ("TreeView", Some(ViewClause::Repeated)) => {
            items.add("TreeRow", CLASS, "TreeView row template")
        }
        ("TreeView", None) => items.add("EmptyState", CLASS, "TreeView empty state"),
        ("TableView", Some(ViewClause::Repeated)) => {
            items.add("TableRow", CLASS, "TableView row template")
        }
        ("TableView" | "StandardTableView", None) => {
            items.add("TableColumn", CLASS, "table column")
        }
        ("TreeView" | "TableView" | "StandardTableView", _) => {}
        ("RadioGroup", _) => items.add("RadioButton", CLASS, "RadioGroup option"),
        _ => {
            let static_named = named && clause.is_none();
            let root =
                static_named && matches!(role, Role::Component { base, .. } if base != "global");
            // An imported base may inherit a Window.
            let window = root && (!is_builtin(kind) || xrack_ir::semantic::is_window(kind));
            if root {
                items.add(
                    "SoundEffect",
                    CLASS,
                    "nonvisual object · preloads a local WAV",
                );
            }
            items.spatial_child_items(kind);
            items.elements(index, |child| match child {
                "TreeRow" | "TableRow" | "TableColumn" => false,
                "Window" | "ApplicationWindow" if clause.is_some() => false,
                "SecondaryWindow" => window,
                "Action" => root || static_named && kind == "ActionGroup",
                "Repeater3D" | "Loader3D" => {
                    root || static_named && matches!(role, Role::Element { .. })
                }
                _ => !nonvisual_element(child) || root,
            });
        }
    }
}

pub(super) fn expected_type(
    index: &Index<'_>,
    scope: usize,
    head: &[&Token<'_>],
    kind: &str,
) -> Option<Type> {
    let declaration = match head {
        [keyword, marker, _, colon, ..]
            if keyword.text == "let" && marker.text == "mut" && colon.text == ":" =>
        {
            &head[1..]
        }
        _ => head,
    };
    if let [_, _, colon, ty @ ..] = declaration
        && head[0].text == "let"
        && colon.text == ":"
    {
        let end = ty
            .iter()
            .position(|token| token.text == "=")
            .unwrap_or(ty.len());
        return read_type(&ty[..end]);
    }
    if let Some(start) = head.iter().position(|t| t.text == "property") {
        return property_type(&head[start + 1..]).map(|(ty, _)| ty);
    }
    let name = head.first()?.text;
    if !head.get(1).is_some_and(|t| matches!(t.text, ":" | "<-")) {
        return None;
    }
    let members = match index.scopes[scope].role {
        Role::RecordValue(record) => index.record(record).iter().collect(),
        _ => index.members(scope, false),
    };
    xrack_ir::builtin_schema::named(kind)
        .and_then(|spec| spec.property(name))
        .and_then(|prop| index.property_type(scope, prop))
        .or_else(|| members.into_iter().find(|m| m.name == name)?.ty.clone())
}

pub(super) fn expected_value_type(
    index: &Index<'_>,
    scope: usize,
    head: &[&Token<'_>],
) -> Option<Type> {
    if matches!(head, [keyword] if keyword.text == "if") {
        return Some(Type::Bool);
    }
    if !head
        .last()
        .is_some_and(|token| matches!(token.text, ":" | "<-" | "="))
    {
        return None;
    }
    let kind = match index.scopes[scope].role {
        Role::Component { base, .. } | Role::Element { kind: base, .. } => base,
        _ => "",
    };
    expected_type(index, scope, head, kind)
}

pub(super) fn numeric_unit(
    source: &Source<'_>,
    code: &[&Token<'_>],
    cursor: usize,
    index: &Index<'_>,
    scope: usize,
) -> Option<Value> {
    let i = code.partition_point(|token| token.range.end < cursor);
    let token = code.get(i).filter(|token| token.range.start < cursor)?;
    let (number_index, number) = if name(token.text) {
        let previous = i.checked_sub(1)?;
        let number = code
            .get(previous)
            .filter(|number| number.range.end == token.range.start)?;
        (previous, *number)
    } else {
        (i, *token)
    };
    if !number.text.starts_with(|ch: char| ch.is_ascii_digit()) {
        return None;
    }
    let digits = ["px", "ms", "deg", "%"]
        .iter()
        .find_map(|unit| number.text.strip_suffix(unit))
        .unwrap_or(number.text);
    digits.parse::<f64>().ok()?;
    let start = number.range.start + digits.len();
    let following = code
        .get(number_index + 1)
        .filter(|token| name(token.text) && token.range.start == number.range.end);
    let end = following.map_or(number.range.end, |token| token.range.end);
    if cursor < start || cursor > end {
        return None;
    }
    let prior = &code[..number_index];
    let prior = if prior
        .last()
        .is_some_and(|token| matches!(token.text, "-" | "+"))
    {
        &prior[..prior.len() - 1]
    } else {
        prior
    };
    let head = statement_head(prior);
    let unit = if matches!(index.scopes[scope].role, Role::Animation)
        && matches!(head, [field, colon] if matches!(field.text, "duration" | "delay") && colon.text == ":")
    {
        "ms"
    } else {
        match expected_value_type(index, scope, head)? {
            Type::Length => "px",
            Type::Float | Type::Percent => "%",
            _ => return None,
        }
    };
    let typed = if cursor <= number.range.end {
        &number.text[digits.len()..cursor - number.range.start]
    } else {
        let token = following?;
        &token.text[..cursor - token.range.start]
    };
    (typed != unit && unit.starts_with(typed)).then(|| {
        json!({
            "label": unit, "kind": KEYWORD, "detail": "numeric unit",
            "textEdit": { "range": source.range(start, end), "newText": unit },
        })
    })
}
