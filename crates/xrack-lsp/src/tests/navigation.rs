use super::*;

#[test]
fn navigation_items_complete_actual_selection_state() {
    for (source, property) in [
        (
            "component App inherits Window { TabBar { for label in labels: TabButton { text: self.che|",
            "checked",
        ),
        (
            "component App inherits Window { TabWidget { page := Tab {} } Label { text: page.ac|",
            "active",
        ),
        (
            "component App inherits Window { SwipeView { page := SwipePage {} } Label { text: page.ac|",
            "active",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{source}: {items:?}"
        );
    }
}

#[test]
fn stack_commands_offer_signatures_and_only_their_own_page_ids() {
    let source = concat!(
        "component App inherits Window { nav := StackView { home := StackPage {} ",
        "details := StackPage {} } other := StackView { debug := StackPage {} } ",
        "go := Button { clicked => { nav."
    );
    for (name, args) in [
        ("push", "page: string, argument: string = \"\""),
        ("replace", "page: string, argument: string = \"\""),
        ("pop", ""),
        ("pop-to", "page: string, argument: string (optional)"),
        ("reset", "page: string, argument: string = \"\""),
        (
            "push-pages",
            "path: [string], arguments: [string] (optional)",
        ),
        ("reset-to", "path: [string], arguments: [string] (optional)"),
    ] {
        let items = complete_at(&format!("{source}{name}|"));
        let signature = format!("{name}({args})");
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == signature),
            "{items:?}"
        );
        let line = format!("{source}{name}(");
        let help = completion::signature_help(&line, (0, line.len()), None);
        assert_eq!(help["signatures"][0]["label"], signature);
    }
    let unfinished = complete_at(&format!("{source}push(\"d|"));
    assert_eq!(unfinished.len(), 1);
    assert_eq!(unfinished[0]["textEdit"]["newText"], "details\"");
    let with_argument = complete_at(&format!("{source}push(\"d|\", \"details\"); }} }} }}"));
    assert_eq!(with_argument[0]["label"], "details");
    for line in ["push(\"home\", \"d|\")", "reset-to([\"home\"], [\"d|\"])"] {
        assert!(complete_at(&format!("{source}{line}; }} }} }}")).is_empty());
    }
    let second = format!("{source}replace(\"details\", ");
    let help = completion::signature_help(&second, (0, second.len()), None);
    assert_eq!(help["activeParameter"], 1, "{help}");
    let conditional = complete_at(
        "component App inherits Window { nav := StackView { home := StackPage {} } \
         callback restore() => { if true { for item in 1 { nav.reset-t| } } } }",
    );
    assert!(conditional.iter().any(|item| item["label"] == "reset-to"));
    let path = complete_at(&format!(
        "{source}reset-to([\"|\", /* keep */ \"home\"]); }} }} }}"
    ));
    assert_eq!(path.len(), 1);
    assert_eq!(path[0]["textEdit"]["newText"], "details");
    for (arguments, allowed) in [
        (r#"["57", "81"]"#, true),
        (r#"["57", "57"]"#, false),
        ("root.values", true),
        (r#"[root.choose(1, 2), "57"]"#, true),
    ] {
        let path = complete_at(&format!(
            "{source}reset-to([\"details\", \"d|\"], {arguments}); }} }} }}"
        ));
        assert_eq!(
            path.iter().any(|item| item["label"] == "details"),
            allowed,
            "{arguments}: {path:?}"
        );
    }
    let root = complete_at(
        r#"component Navigation inherits StackView {
        initial-page: "de|";
        home := StackPage {} details := StackPage {}
    }"#,
    );
    assert_eq!(root[0]["label"], "details");
    let nested = complete_at(&format!(
        "{source}push-pages([root.compute(1, \"d|\", 3)]); }} }} }}"
    ));
    assert!(nested.is_empty());
    let other = complete_at(
        r#"component App inherits Window {
            nav := StackView { a := StackPage {} }
            callback go() => { nav.reset("a"); }
        }
        component Other inherits Window {
            nav := StackView { b := StackPage {} }
            callback go() => { nav.reset("|"); }
        }"#,
    );
    assert_eq!(other.len(), 1);
    assert_eq!(other[0]["label"], "b");
}

#[test]
fn stack_route_refactoring_tracks_only_literal_page_references() {
    let source = r#"component App inherits Window {
        nav := StackView {
            initial-page: "home";
            home := StackPage {}
            details := StackPage {}
        }
        other := StackView { unrelated := StackPage {} }
        button := Button {
            text: "home";
            clicked => {
                /* 🧭 */ nav.pop-to("home");
                nav.reset-to(["home", "details"], ["home", "details"]);
                nav.replace("home", "home");
                nav.push("home" + "-extra");
            }
        }
    }
    component Other inherits Window {
        nav := StackView { initial-page: "home"; home := StackPage {} }
    }"#;
    let marker = source.replace("pop-to(\"home\")", "pop-to(\"ho|me\")");
    let declaration = location_at(URI, &source.replacen("home :=", "|home :=", 1), "home");
    assert_eq!(
        request_at("textDocument/definition", URI, &marker, None),
        declaration
    );
    let highlights = request_at("textDocument/documentHighlight", URI, &marker, None);
    assert_eq!(highlights.as_array().unwrap().len(), 5);
    let cursor = marker.find('|').unwrap();
    let original = analysis::Source::new(source);
    let (line, character) = original.coordinates(cursor);
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":URI,"version":1,"text":source}
        }}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/rename","params":{
            "textDocument":{"uri":URI},"position":{"line":line,"character":character},"newName":"inbox"
        }}),
        json!({"jsonrpc":"2.0","id":3,"method":"textDocument/references","params":{
            "textDocument":{"uri":URI},"position":declaration["range"]["start"],"context":{"includeDeclaration":false}
        }}),
        json!({"jsonrpc":"2.0","id":4,"method":"textDocument/rename","params":{
            "textDocument":{"uri":URI},"position":declaration["range"]["start"],"newName":"details"
        }}),
    ]);
    let reply = |id| messages.iter().find(|msg| msg["id"] == id).unwrap();
    assert_eq!(reply(3)["result"].as_array().unwrap().len(), 4);
    assert!(reply(4)["error"].is_object(), "{}", reply(4));
    let response = reply(2);
    let edits = response["result"]["changes"][URI]
        .as_array()
        .unwrap_or_else(|| panic!("{response}"));
    assert_eq!(edits.len(), 5);
    let mut edited = source.to_string();
    for edit in edits.iter().rev() {
        let range = &edit["range"];
        let offset = |point: &Value| {
            original
                .offset_at(
                    point["line"].as_u64().unwrap() as usize,
                    point["character"].as_u64().unwrap() as usize,
                )
                .unwrap()
        };
        let span = offset(&range["start"])..offset(&range["end"]);
        assert_eq!(&source[span.clone()], "home");
        edited.replace_range(span, edit["newText"].as_str().unwrap());
    }
    assert!(edited.contains("initial-page: \"inbox\""));
    assert!(edited.contains("inbox := StackPage"));
    assert!(edited.contains("nav.pop-to(\"inbox\")"));
    assert!(edited.contains("nav.reset-to([\"inbox\", \"details\"], [\"home\", \"details\"])"));
    assert!(edited.contains("nav.replace(\"inbox\", \"home\")"));
    assert!(edited.contains("text: \"home\""));
    assert!(edited.contains("nav.push(\"home\" + \"-extra\")"));
    assert!(edited.contains("initial-page: \"home\"; home := StackPage"));
}

#[test]
fn stack_route_path_completes_as_a_read_only_string_list() {
    let source = concat!(
        "component Demo inherits Window { nav := StackView { home := StackPage {} } ",
        "out property <[string]> saved <- nav.route-path; }"
    );
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let items = complete_at(&source.replace("nav.route-path;", "nav.route-p|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "route-path" && item["detail"] == "read-only [string]"),
        "{items:?}"
    );
    let hover = request_at(
        "textDocument/hover",
        URI,
        &source.replace("nav.route-path", "nav.route-|path"),
        None,
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .is_some_and(|text| text.contains("route-path: [string]")),
        "{hover}"
    );
    let members = complete_at("component Demo inherits Window { nav := StackView { route-| } }");
    assert!(members.iter().all(|item| item["label"] != "route-path"));
    let write = source.replace("home :=", "route-path: [\"home\"]; home :=");
    assert!(!analysis::analyze(URI, &write, None).diagnostics.is_empty());
}

#[test]
fn stack_page_completions_offer_lifecycle_and_read_only_state() {
    let state = complete_at(concat!(
        "component Demo inherits Window { nav := StackView { home := StackPage {} } ",
        "Text { text: home.| } }",
    ));
    for property in [
        "active",
        "stack-index",
        "argument",
        "entries",
        "entry-index",
    ] {
        assert!(
            state.iter().any(|item| item["label"] == property),
            "{state:?}"
        );
    }
    let members = complete_at(
        "component Demo inherits Window { nav := StackView { home := StackPage { | } } }",
    );
    for event in ["leave-requested", "activated", "deactivated", "removed"] {
        assert!(members.iter().any(|item| item["label"] == event));
    }
    for property in [
        "active",
        "stack-index",
        "argument",
        "entries",
        "entry-index",
    ] {
        assert!(!members.iter().any(|item| item["label"] == property));
    }
}

#[test]
fn stack_arguments_are_read_only_and_validate_array_lengths() {
    let source = r#"component App inherits Window {
        nav := StackView { home := StackPage {} detail := StackPage {} }
        out property <string> active-id <- nav.current-argument;
        out property <string> detail-id <- detail.argument;
        out property <int> detail-entry <- detail.entry-index;
        out property <[string]> records <- detail.entries;
        out property <[string]> saved <- nav.route-arguments;
        callback open() => { nav.reset-to(["home", "detail"], ["", "57"]); }
    }"#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for (name, ty) in [
        ("current-argument", "string"),
        ("route-arguments", "[string]"),
    ] {
        let items = complete_at(&source.replace(&format!("nav.{name}"), "nav.|"));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == format!("read-only {ty}")),
            "{items:?}"
        );
    }
    let invalid = source.replace(r#"["", "57"]"#, r#"["57"]"#);
    let repeated = source.replace(r#"["home", "detail"]"#, r#"["detail", "detail"]"#);
    assert!(
        analysis::analyze(URI, &repeated, None)
            .diagnostics
            .is_empty()
    );
    let duplicate = repeated.replace(r#"["", "57"]"#, r#"["57", "57"]"#);
    assert!(
        !analysis::analyze(URI, &duplicate, None)
            .diagnostics
            .is_empty()
    );
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn repeated_tabs_offer_model_fields_and_a_read_only_count() {
    let source = r#"
        struct Document { id: string, label: string }
        component App inherits Window {
            in property <[Document]> docs;
            tabs := TabWidget {
                current-value <- "one";
                for doc in root.docs : Tab { value <- doc.id; title <- doc.label; }
            }
            PageIndicator { count <- tabs.count; }
        }
    "#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let entries = complete_at(&source.replace("doc.label", "doc.|"));
    assert!(entries.iter().any(|item| item["label"] == "label"));
    let count = complete_at(&source.replace("tabs.count", "tabs.cou|"));
    assert!(count.iter().any(|item| {
        item["label"] == "count"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("read-only int"))
    }));
    let bindings = complete_at("component App inherits Window { TabWidget { co| } }");
    assert!(!bindings.iter().any(|item| item["label"] == "count"));
}

#[test]
fn swipe_page_inherits_typed_record_completion_from_its_model() {
    let source = r#"
        struct Document { id: string, title: string }
        component App inherits Window {
            in property <[Document]> documents;
            SwipeView {
                current-value <- "initial";
                for document in root.documents : SwipePage {
                    value <- document.id;
                    Label { text <- document.title; }
                }
            }
        }
    "#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let entries = complete_at(&source.replace("document.title", "document.|"));
    assert!(entries.iter().any(|item| item["label"] == "id"));
    assert!(entries.iter().any(|item| item["label"] == "title"));
}

#[test]
fn stack_layout_completes_index_and_read_only_selection_properties() {
    let bindings = complete_at("component App inherits Window { StackLayout { current-i| } }");
    assert!(
        bindings
            .iter()
            .any(|item| item["label"] == "current-index" && item["detail"] == "int")
    );
    let fields = complete_at(
        "component App inherits Window { layers := StackLayout {} Label { text: layers.active-i|; } }",
    );
    assert!(fields.iter().any(|item| item["label"] == "active-index"));
    let bindings = complete_at("component App inherits Window { StackLayout { active-i| } }");
    assert!(!bindings.iter().any(|item| item["label"] == "active-index"));
    let fields = complete_at(
        "component App inherits Window { StackLayout { page := StackItem {} Rectangle { visible: page.ac|; } } }",
    );
    assert!(fields.iter().any(|item| item["label"] == "active"));
}

#[test]
fn swipe_view_completes_an_integer_transition_duration() {
    for (control, available) in [
        ("SwipeView", true),
        ("StackView", true),
        ("TabWidget", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {control} {{ transition-d| }} }}"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "transition-duration" && item["detail"] == "int"),
            available,
            "{control}"
        );
    }
}

#[test]
fn tab_close_properties_and_handler_complete_in_both_tab_containers() {
    for (group, tab) in [("TabBar", "TabButton"), ("TabWidget", "Tab")] {
        let binding = complete_at(&format!(
            "component App inherits Window {{ tabs := {group} {{ tabs-clos| }} }}"
        ));
        assert!(
            binding
                .iter()
                .any(|item| item["label"] == "tabs-closable" && item["detail"] == "bool")
        );
        let binding = complete_at(&format!(
            "component App inherits Window {{ {group} {{ {tab} {{ clos| }} }} }}"
        ));
        assert!(
            binding
                .iter()
                .any(|item| item["label"] == "closable" && item["detail"] == "bool")
        );
        let event = complete_at(&format!(
            "component App inherits Window {{ tabs := {group} {{ tab-close-r| }} }}"
        ));
        assert!(
            event
                .iter()
                .any(|item| item["label"] == "tab-close-requested")
        );
    }
}

#[test]
fn reselecting_tabs_offers_an_index_and_window_scroll_command() {
    for (kind, header) in [("TabBar", "TabButton"), ("TabWidget", "Tab")] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ tab-res| }} }}"
        ));
        assert!(
            items.iter().any(|item| item["label"] == "tab-reselected"
                && item["detail"] == "event handler (int)"
                && item["textEdit"]["newText"] == "tab-reselected(${1:index}) => {\n\t$0\n}"),
            "{items:?}"
        );
        let source = format!(
            "component App inherits Window {{ out property <int> last: -1; tabs := {kind} {{ {header} {{}} tab-reselected(index) => {{ root.last = index; root.scroll-to-top(); }} }} }}"
        );
        let analysis = analysis::analyze(URI, &source, None);
        assert!(
            analysis.diagnostics.get(URI).is_none_or(Vec::is_empty),
            "{:?}",
            analysis.diagnostics
        );
        let items = complete_at(&source.replace("scroll-to-top();", "scroll-to-t|"));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "scroll-to-top" && item["detail"] == "scroll-to-top()")
        );
        let (before, _) = source.split_once("scroll-to-top();").unwrap();
        let call = format!("{before}scroll-to-top(");
        let help = completion::signature_help(&call, (0, call.len()), None);
        assert_eq!(help["signatures"][0]["label"], "scroll-to-top()");
        let invalid = source.replace("tab-reselected(index)", "tab-reselected(index, value)");
        assert!(
            analysis::analyze(URI, &invalid, None).diagnostics[URI]
                .iter()
                .any(|diagnostic| diagnostic["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("one int parameter")))
        );
    }
    assert!(
        !complete_at("component App inherits Window { SwipeView { tab-res| } }")
            .iter()
            .any(|item| item["label"] == "tab-reselected")
    );
}

#[test]
fn declared_window_callback_shadows_scroll_command_in_signature_help() {
    let line = "component App inherits Window { callback scroll-to-top(id: int); b := Button { clicked => { root.scroll-to-top(";
    let help = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(help["signatures"][0]["label"], "scroll-to-top(id: int)");
}

#[test]
fn tab_reordering_completion_and_diagnostics_use_compiler_types() {
    let widget_property = complete_at("component App inherits Window { TabWidget { reorder| } }");
    assert!(
        widget_property
            .iter()
            .any(|item| item["label"] == "reorderable" && item["detail"] == "bool")
    );
    let property = complete_at("component App inherits Window { TabBar { reorder| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "reorderable" && item["detail"] == "bool")
    );
    let event = complete_at("component App inherits Window { TabBar { tab-mov| } }");
    assert!(event.iter().any(|item| item["label"] == "tab-moved"));
    let valid = r#"component App inherits Window {
        in-out property <[string]> entries: ["a", "b"];
        out property <int> last-move: 0;
        tabs := TabBar {
            reorderable <- true;
            for label in root.entries: TabButton { text <- label; }
            tab-moved(from, to) => { root.last-move = from * 10 + to; }
        }
    }"#;
    assert!(
        analysis::analyze(URI, valid, None)
            .diagnostics
            .get(URI)
            .is_none_or(Vec::is_empty)
    );
    let literal = valid.replace("root.entries:", r#"["a", "b"]:"#);
    assert!(
        analysis::analyze(URI, &literal, None).diagnostics[URI]
            .iter()
            .any(|item| {
                item["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("writable list property"))
            })
    );
}

#[test]
fn navigation_value_completion_shows_the_derived_index() {
    for group in ["TabBar", "TabWidget", "SwipeView"] {
        let values = complete_at(&format!(
            "component App inherits Window {{ {group} {{ current-v| }} }}"
        ));
        assert!(
            values
                .iter()
                .any(|item| item["label"] == "current-value" && item["detail"] == "string"),
            "{group}"
        );
        let bindings = complete_at(&format!(
            "component App inherits Window {{ {group} {{ current-value: \"a\"; current-i| }} }}"
        ));
        assert!(
            !bindings.iter().any(|item| item["label"] == "current-index"),
            "{group}"
        );
        let read = complete_at(&format!(
            "component App inherits Window {{ nav := {group} {{ current-value: \"a\"; }} Text {{ text: nav.current-i| }} }}"
        ));
        assert!(
            read.iter().any(|item| item["label"] == "current-index"
                && item["detail"]
                    .as_str()
                    .is_some_and(|text| text.contains("read-only"))),
            "{group}"
        );
    }
}

#[test]
fn keyed_navigation_completes_and_shows_scroll_signature() {
    let members = complete_at(
        "component App inherits Window { rows := GridView {} Button { clicked => { rows.| } } }",
    );
    for name in ["selected-view-index", "select-key", "position-view-at-key"] {
        assert!(
            members.iter().any(|item| item["label"] == name),
            "{name}: {members:?}"
        );
    }
    let source = "component App inherits Window { rows := GridView {} Button { clicked => { rows.position-view-at-key(";
    let info = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        info["signatures"][0]["label"],
        "position-view-at-key(key: int, alignment: ScrollAlignment)"
    );
}
