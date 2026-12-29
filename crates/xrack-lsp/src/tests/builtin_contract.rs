//! Use real documents and semantic analysis as an independent completion oracle.
use super::*;
use xrack_ir::{builtin_schema, semantic};
use xrack_parser::builtins::ItemKind;

fn check(source: &str) -> Result<(), String> {
    let doc = xrack_parser::parse(source).map_err(|e| format!("{e:?}"))?;
    semantic::analyze(&doc)
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

/// Standalone items, windows, and controls with required children. Delegates
/// and parts that require a parent are tested separately in context.
fn probes() -> impl Iterator<Item = (ItemKind, String, &'static str)> {
    ItemKind::language_items().filter_map(|kind|{
        let extra=match kind {
            ItemKind::StackView=>"a := StackPage {}",
            ItemKind::ComboBox|ItemKind::Tumbler|ItemKind::PathView=>r#"model: ["only"];"#,
            kind if kind.is_indexed_selector()=>"count: 3;",
            ItemKind::SecondaryWindow=>"Child {}",
            _=>"",
        };
        let (src,owner)=match kind{
            ItemKind::Window|ItemKind::ApplicationWindow=>(format!("export component Probe inherits {kind} {{ | }}"),"root"),
            _=>(format!("component Child inherits Window {{}} export component Probe inherits Window {{ ctl := {kind} {{ {extra} }} | }}"),"ctl"),
        };
        check(&src.replace('|',"")).ok()?;
        Some((kind,src,owner))
    })
}

#[test]
fn primitive_member_reads_agree_with_semantic_analysis() {
    let mut checked = 0;
    for (kind, src, owner) in probes() {
        let marker = src.replace('|', &format!("out property <bool> observed <- {owner}.|;"));
        let receiver = complete_at(&marker);
        for property in &builtin_schema::get(kind).unwrap().properties {
            let ty = property.ty.name();
            if !matches!(
                ty.as_ref(),
                "bool" | "float" | "int" | "string" | "color" | "length"
            ) {
                continue;
            }
            let name = property.name();
            let code = src.replace(
                '|',
                &format!("out property <{ty}> observed <- {owner}.{name};"),
            );
            let result = check(&code);
            let offered = receiver
                .iter()
                .any(|i| i["label"] == name && i["kind"] == 10);
            assert_eq!(offered, result.is_ok(), "{kind}.{name} {code} {result:?}");
            checked += 1;
        }
    }
    assert!(checked > 6000, "lost member coverage: {checked}");
}

#[test]
fn parameterless_commands_agree_in_both_directions() {
    // Try every command on each receiver. Independent probes cover commands
    // that would disappear from this test if accidentally dropped globally.
    let mut commands = BTreeSet::from([
        "close", "show", "open", "hide", "play", "pause", "stop", "restart",
    ]);
    for spec in builtin_schema::all() {
        for method in &spec.methods {
            if method.signature.parameters.is_empty() && method.signature.result.is_none() {
                commands.insert(method.signature.name);
            }
        }
    }
    let mut checked = 0;
    for (kind, src, owner) in probes() {
        let marker = src.replace(
            '|',
            &format!("invoke := Button {{ clicked => {{ {owner}.|; }} }}"),
        );
        let receiver = complete_at(&marker);
        for &command in &commands {
            let code = marker.replace('|', &format!("{command}()"));
            let result = check(&code);
            let offered = receiver
                .iter()
                .any(|i| i["label"] == command && i["kind"] == 3);
            assert_eq!(
                offered,
                result.is_ok(),
                "{kind}.{command} {code} {result:?}"
            );
            checked += 1;
        }
    }
    assert!(checked > 2000, "lost command coverage: {checked}");
}

fn expand_snippet(text: &str) -> String {
    let mut result = text.replace("$0", "");
    while let Some(start) = result.find("${") {
        let end = start + result[start..].find('}').unwrap();
        let (_, default) = result[start..end].split_once(':').unwrap();
        result.replace_range(start..=end, &default.to_owned());
    }
    result
}

#[test]
fn handler_snippets_compile_on_their_receivers() {
    let mut checked = 0;
    for (kind, source, owner) in probes() {
        let marker = if owner == "root" {
            source
        } else {
            source.replace("} | }", "| } }")
        };
        for item in complete_at(&marker) {
            if item["kind"] != 3 {
                continue;
            }
            let Some(snippet) = item["textEdit"]["newText"].as_str() else {
                continue;
            };
            if !snippet.contains("=>") {
                continue;
            }
            let filled = marker.replace('|', &expand_snippet(snippet));
            if let Err(err) = check(&filled) {
                panic!("{kind} {}: {filled} {err}", item["label"]);
            }
            checked += 1;
        }
    }
    assert!(checked > 100, "lost handler coverage: {checked}");
}

#[test]
fn completion_and_compiler_agree_on_model_dependent_members() {
    for (kind, model, property, ty, can_bind, can_read) in [
        (
            "ComboBox",
            r#"model: ["a"];"#,
            "current-value",
            "string",
            true,
            true,
        ),
        (
            "Tumbler",
            r#"model: ["a"];"#,
            "current-value",
            "string",
            false,
            false,
        ),
        (
            "Tumbler",
            r#"model: ["a"];"#,
            "current-index",
            "int",
            true,
            false,
        ),
        (
            "Tumbler",
            r#"model: ["a"];"#,
            "current-text",
            "string",
            false,
            false,
        ),
        ("Tumbler", r#"model: ["a"];"#, "count", "int", false, false),
        (
            "PathView",
            "count: 2;",
            "current-value",
            "string",
            false,
            false,
        ),
        ("PathView", "count: 2;", "current-index", "int", true, false),
        (
            "PathView",
            "count: 2;",
            "current-text",
            "string",
            false,
            false,
        ),
        ("PathView", "count: 2;", "count", "int", true, false),
    ] {
        let value = if ty == "int" { "0" } else { r#""a""# };
        let body = if property == "count" && model.starts_with("count:") {
            ""
        } else {
            model
        };
        let binding =
            format!("export component Probe inherits Window {{ ctl := {kind} {{ {body} | }} }}");
        let read = format!(
            "export component Probe inherits Window {{ ctl := {kind} {{ {model} }} out property <{ty}> observed <- ctl.|; }}"
        );
        for (src, insert, valid) in [
            (binding, format!("{property}: {value};"), can_bind),
            (read, property.to_owned(), can_read),
        ] {
            let filled = src.replace('|', &insert);
            let doc = xrack_parser::parse(&filled).unwrap();
            let checked = xrack_ir::semantic::analyze(&doc);
            assert_eq!(checked.is_ok(), valid, "{filled}: {:?}", checked.err());
            let hints = complete_at(&src);
            assert_eq!(
                hints.iter().any(|x| x["label"] == property),
                valid,
                "{src} / {property}"
            );
        }
    }
}

#[test]
fn window_dialog_and_media_commands_have_correct_contexts() {
    for (def, owner, commands) in [
        ("", "root", &["close", "maximize"][..]),
        ("ctl := PopupWindow {}", "ctl", &["show", "close"]),
        (
            "ctl := SecondaryWindow { Child {} }",
            "ctl",
            &["show", "hide", "close"],
        ),
        ("ctl := FileDialog {}", "ctl", &["open"]),
        ("ctl := MessageDialog {}", "ctl", &["open"]),
        ("ctl := MediaPlayer {}", "ctl", &["play", "stop", "pause"]),
    ] {
        let prefix = format!(
            "component Child inherits Window {{}} export component Probe inherits Window {{ {def}"
        );
        let src = format!("{prefix} b := Button {{ clicked => {{ {owner}.|; }} }} }}");
        let expr = format!("{prefix} out property <bool> ok <- {owner}.|; }}");
        let body = complete_at(&src);
        let value = complete_at(&expr);
        for &cmd in commands {
            let filled = src.replace('|', &format!("{cmd}()"));
            let doc = xrack_parser::parse(&filled).unwrap();
            xrack_ir::semantic::analyze(&doc).unwrap_or_else(|err| panic!("{filled} {err:?}"));
            assert!(body.iter().any(|x| x["label"] == cmd), "{src}: {cmd}");
            assert!(!value.iter().any(|x| x["label"] == cmd), "{expr}: {cmd}");
        }
    }
}

/// Exercise invalid states as well as the happy path. An incomplete model
/// reference is deliberately tested separately from a missing model.
#[test]
fn contextual_completions_follow_the_compiler() {
    let cases = [
        (
            "ctl := Tumbler { | }",
            "current-value",
            r#"current-value: "a";"#,
        ),
        (
            "ctl := PathView { | }",
            "value-selected",
            "value-selected(value) => {}",
        ),
        (
            "ctl := ComboBox { | }",
            "value-selected",
            "value-selected(value) => {}",
        ),
        (
            "ctl := Tumbler {} out property <int> n <- ctl.|;",
            "count",
            "count",
        ),
        (
            "ctl := PathView {} out property <string> n <- ctl.|;",
            "current-text",
            "current-text",
        ),
        (
            "ctl := ButtonGroup { exclusive: false; | }",
            "current-index",
            "current-index: 0;",
        ),
        (
            "ctl := ButtonGroup { | exclusive: false; }",
            "current-value",
            r#"current-value: "a";"#,
        ),
        (
            "ctl := ActionGroup { exclusive <- false; | }",
            "current-value",
            r#"current-value: "a";"#,
        ),
        (
            "ctl := ActionGroup { exclusive: false; } out property <string> n <- ctl.|;",
            "current-value",
            "current-value",
        ),
        (
            "ctl := ButtonGroup {} out property <CheckState> n <- ctl.|;",
            "check-state",
            "check-state",
        ),
        (
            "ctl := ButtonGroup {} b := Button { clicked => { ctl.|; } }",
            "set-check-state",
            "set-check-state(CheckState.checked)",
        ),
        (
            "for i in 3: Button { checkable: true; clicked => { self.|; } }",
            "focus",
            "focus()",
        ),
        (
            "for i in 3: Button { checkable: true; clicked => { self.|; } }",
            "clear-focus",
            "clear-focus()",
        ),
        (
            "b := Button {} pure callback sample() -> bool => { b.|; true }",
            "click",
            "click()",
        ),
        (
            "b := Button {} pure callback sample() -> bool; sample => { b.|; true }",
            "focus",
            "focus()",
        ),
        (
            "b := Button {} pure function sample() -> bool { b.|; true }",
            "toggle",
            "toggle()",
        ),
        (
            "b := Button {} pure callback sample() -> bool => { if true { b.|; } true }",
            "focus",
            "focus()",
        ),
        (
            "b := Button {} tap := Button { clicked => { let v = b.|; } }",
            "click",
            "click()",
        ),
    ];
    let mut mismatches = vec![];
    for (body, name, replacement) in cases {
        let source = format!("export component Probe inherits Window {{ {body} }}");
        let filled = source.replace('|', replacement);
        assert!(
            xrack_parser::parse(&filled).is_ok(),
            "broken fixture: {filled}"
        );
        assert!(check(&filled).is_err(), "unexpectedly accepted {filled}");
        if complete_at(&source)
            .iter()
            .any(|item| item["label"] == name)
        {
            mismatches.push(filled);
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

#[test]
fn contextual_members_remain_available_in_valid_positions() {
    for (body, name, replacement) in [
        (
            "ctl := ButtonGroup { | }",
            "current-index",
            "current-index: 0;",
        ),
        (
            "ctl := ActionGroup { | }",
            "current-value",
            r#"current-value: "a";"#,
        ),
        (
            "ctl := ButtonGroup { exclusive: false; } out property <CheckState> n <- ctl.|;",
            "check-state",
            "check-state",
        ),
        (
            "ctl := ButtonGroup { exclusive: false; } b := Button { clicked => { ctl.|; } }",
            "set-check-state",
            "set-check-state(CheckState.checked)",
        ),
        (
            "b := Button {} tap := Button { clicked => { b.|; } }",
            "click",
            "click()",
        ),
        (
            "for i in 3: Button { checkable: true; clicked => { self.|; } }",
            "toggle",
            "toggle()",
        ),
        (
            "ctl := ComboBox { | }",
            "current-value",
            r#"current-value: "a";"#,
        ),
    ] {
        let source = format!("export component Probe inherits Window {{ {body} }}");
        let filled = source.replace('|', replacement);
        check(&filled).unwrap_or_else(|err| panic!("{filled}: {err}"));
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == name),
            "{source}: {name}"
        );
    }
}

#[test]
fn command_signatures_respect_the_same_call_site_as_completion() {
    for (prefix, available) in [
        (
            "export component Probe inherits Window { ctl := Button {} b := Button { clicked => { ctl.focus(",
            true,
        ),
        (
            "export component Probe inherits Window { ctl := Button {} pure callback sample() -> bool => { ctl.focus(",
            false,
        ),
        (
            "export component Probe inherits Window { for i in 2: Button { checkable:true; clicked => { self.focus(",
            false,
        ),
    ] {
        let info = completion::signature_help(prefix, (0, prefix.len()), None);
        assert_eq!(
            info["signatures"][0]["label"] == "focus()",
            available,
            "{prefix}: {info}"
        );
    }
}

#[test]
fn callback_alias_candidates_match_the_target_context() {
    for (body, name, available) in [
        ("b := Button {} callback hit <-> b.|;", "clicked", true),
        (
            "b := Button {} pure callback hit <-> b.|;",
            "clicked",
            false,
        ),
        (
            "t := Tumbler { count: 3; } callback picked <-> t.|;",
            "value-selected",
            false,
        ),
        (
            "t := ComboBox {} callback picked <-> t.|;",
            "value-selected",
            false,
        ),
        (
            "callback emit(); pure callback pulse <-> root.|;",
            "emit",
            false,
        ),
        (
            "pure callback emit(); pure callback pulse <-> root.|;",
            "emit",
            true,
        ),
        (
            "private function hidden() {} callback pulse <-> root.|;",
            "hidden",
            false,
        ),
        ("callback pulse <-> root.|;", "pulse", false),
        (
            "for i in 2: Button { callback hit <-> self.|; }",
            "clicked",
            false,
        ),
        (
            "pure callback emit(); callback forwarded <-> root.emit; pure callback pulse <-> root.|;",
            "forwarded",
            true,
        ),
    ] {
        let marker = format!("export component Probe inherits Window {{ {body} }}");
        let source = marker.replace('|', name);
        xrack_parser::parse(&source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        let outcome = check(&source);
        assert_eq!(outcome.is_ok(), available, "{source}: {outcome:?}");
        let items = complete_at(&marker);
        assert_eq!(
            items.iter().any(|i| i["label"] == name),
            available,
            "{marker} {name}"
        );
    }
}

#[test]
fn indexed_selectors_have_the_shared_storage_and_event_contract() {
    use xrack_syntax::{
        ast::Type,
        item_schema::{Access, Capability},
    };
    let mut selectors = Vec::new();
    for kind in ItemKind::language_items().filter(|k| k.is_indexed_selector()) {
        selectors.push(kind);
        let schema = kind.declaration();
        assert!(schema.has(Capability::Focusable), "{kind}");
        for (key, ty, access) in [
            ("interactive", Type::Bool, Access::Binding),
            ("count", Type::Int, Access::Binding),
            ("current-index", Type::Int, Access::TwoWay),
        ] {
            let property = schema
                .property(key)
                .unwrap_or_else(|| panic!("{kind}.{key}"));
            assert_eq!(
                (property.ty(), property.access),
                (ty, access),
                "{kind}.{key}"
            );
        }
        let event = schema.event("changed").unwrap();
        assert!(
            matches!(
                event.parameters,
                xrack_syntax::item_schema::EventParameters::Fixed([Type::Int])
            ),
            "{kind}"
        );
        assert_eq!(event.optional_tail, 0, "{kind}");
        assert!(event.result.is_none(), "{kind}");
    }
    assert!(selectors.contains(&ItemKind::PageIndicator));
}

#[test]
fn every_language_item_declares_a_consistent_behavior() {
    use xrack_syntax::{
        ast::Type,
        item_schema::{Capability as Cap, ControlBehavior as B, ControlState as State},
    };
    for kind in ItemKind::language_items() {
        let schema = kind.declaration();
        let behavior = schema.behavior;
        assert_ne!(behavior, B::Internal, "{kind}");
        assert_eq!(
            behavior == B::Delegate,
            kind.delegate_base().is_some(),
            "{kind}"
        );
        for (capability, expected) in [
            (Cap::Clock, behavior == B::Clock),
            (Cap::Clickable, behavior == B::PushButton),
            (
                Cap::TextEditing,
                behavior.is_text_input() || behavior == B::ComboBox,
            ),
            (Cap::WheelChoice, behavior == B::WheelSelection),
            (Cap::RichTextEditing, behavior == B::MultilineEntry),
            (Cap::Table, behavior == B::TableSelection),
            (
                Cap::RowSelection,
                matches!(behavior, B::ListSelection | B::TreeView),
            ),
            (
                Cap::KeyedView,
                matches!(behavior, B::ListSelection | B::TableSelection),
            ),
            (
                Cap::IndexedView,
                matches!(behavior, B::ListSelection | B::TableSelection | B::TreeView),
            ),
            (Cap::Window, behavior == B::Window),
        ] {
            assert_eq!(schema.has(capability), expected, "{kind} {capability:?}");
        }
        let field = |name: &str, ty: Type| {
            let property = schema
                .property(name)
                .unwrap_or_else(|| panic!("missing {kind}.{name}"));
            assert_eq!(property.ty(), ty, "{kind}.{name}");
        };
        match behavior.state() {
            State::None => {}
            State::Fixed(name, ty) => field(name, ty),
            State::Checkable => field("checked", Type::Bool),
            State::CheckBox => {
                field("checked", Type::Bool);
                field("check-state", Type::CheckState);
            }
            State::Selection => field("current-index", Type::Int),
            State::ActionGroup => field("current-value", Type::String),
            State::ScrollPosition => field("position", Type::Float),
            State::Interval => {
                field("lower-value", Type::Float);
                field("upper-value", Type::Float);
            }
            State::Calendar => {
                field("date", Type::Date);
                field("display-month", Type::Date);
            }
            State::Picker(name, ty) => {
                field("open", Type::Bool);
                field(name, ty);
            }
        }
    }
}
