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
            ItemKind::PageIndicator=>"count: 3;",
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
