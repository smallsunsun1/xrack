use super::*;

#[test]
fn document_formatting_preserves_comments_strings_and_utf16_ranges() {
    let source = concat!(
        "\u{feff}// file 🙂\r\n",
        "import{Card as Tile}from\"widgets.xr\"; // keep\r\n",
        "/* block\r\n  keep 🙂 */\r\n",
        "component Demo inherits Window{property < int > count:2;\r\n",
        "Tile{width:5 px;text:\"中🙂 // /* literal */\";}\r\n",
        "if count<3:Button{clicked()=>{root.count+=-1;}}\r\n",
        "} // end 🙂",
    );
    let expected = concat!(
        "\u{feff}// file 🙂\r\n",
        "import { Card as Tile } from \"widgets.xr\"; // keep\r\n",
        "/* block\r\n  keep 🙂 */\r\n",
        "component Demo inherits Window {\r\n",
        "  property <int> count: 2;\r\n",
        "  Tile {\r\n",
        "    width: 5px;\r\n",
        "    text: \"中🙂 // /* literal */\";\r\n",
        "  }\r\n",
        "  if count < 3: Button {\r\n",
        "    clicked() => {\r\n",
        "      root.count += -1;\r\n",
        "    }\r\n",
        "  }\r\n",
        "} // end 🙂\r\n",
    );
    let open = |uri: &str, text: &str| {
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"text":text}
        }})
    };
    let request = |id, uri: &str| {
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/formatting","params":{
            "textDocument":{"uri":uri},"options":{"tabSize":2,"insertSpaces":true}
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        open(URI, source),
        request(2, URI),
        open("untitled:formatted.xr", expected),
        request(3, "untitled:formatted.xr"),
        open(
            "untitled:incomplete.xr",
            "component Demo inherits Window { Text { text: \"missing",
        ),
        request(4, "untitled:incomplete.xr"),
    ]);
    let response = |id| &messages.iter().find(|message| message["id"] == id).unwrap()["result"];
    assert_eq!(
        response(1)["capabilities"]["documentFormattingProvider"],
        true
    );
    let edits = response(2).as_array().unwrap();
    assert_eq!(edits.len(), 1, "{response:?}", response = response(2));
    assert_eq!(edits[0]["newText"], expected);
    assert_eq!(
        edits[0]["range"]["end"],
        json!({"line":7,"character":"} // end 🙂".encode_utf16().count()})
    );
    assert_eq!(response(3), &json!([]));
    assert_eq!(response(4), &json!([]));
}

#[test]
fn formatting_keeps_xrack_grammar_and_honors_indentation_options() {
    let source = r#"struct Entry{label:string, count:int}
component Demo inherits Window{
property<[Entry]> rows:[Entry{label:"a",count:1}];
property<float> ratio <- root.count%2+1.5e-2;
property<brush> ink <- @linear-gradient(-90 deg,#111 0%,#fff);
button:=Button{clicked=>{Log.write(LogLevel.info,Strings.format("{{{}}}",1));}}
for row[i] in root.rows:Text{text <- i>0?row.label:"🙂";}
states[active when true:{width:20 px;in{animate width{duration:2 ms;}}}]
}"#;
    let options = json!({"tabSize":8,"insertSpaces":false,"insertFinalNewline":false});
    let edits = formatting::edits(source, &options);
    let formatted = edits[0]["newText"]
        .as_str()
        .unwrap_or_else(|| panic!("{edits}"));
    assert!(
        formatted.contains("\n\tlabel: string,\n\tcount: int\n}"),
        "{formatted}"
    );
    assert!(
        formatted.contains("\n\tproperty <[Entry]> rows: [Entry { label: \"a\", count: 1 }];"),
        "{formatted}"
    );
    assert!(formatted.contains("root.count % 2 + 1.5e-2"), "{formatted}");
    assert!(
        formatted.contains("@linear-gradient(-90deg, #111 0%, #fff)"),
        "{formatted}"
    );
    assert!(
        formatted
            .contains("for row[i] in root.rows: Text {\n\t\ttext <- i > 0 ? row.label : \"🙂\";"),
        "{formatted}"
    );
    assert!(
        formatted.contains("\n\tstates [\n\t\tactive when true: {"),
        "{formatted}"
    );
    assert!(
        formatted.contains(r#"Log.write(LogLevel.info, Strings.format("{{{}}}", 1));"#),
        "{formatted}"
    );
    assert!(!formatted.ends_with('\n'));
    assert_eq!(formatting::edits(formatted, &options), json!([]));
}

#[test]
fn initializers_format_and_formulas_report_read_only_writes() {
    let source = r#"export component Demo inherits Window {
    property <string> draft: "A";
    out property <string> title-text <- root.draft;
    callback rename();
    rename => { root.draft = "B"; }
}"#;
    let report = analysis::analyze(URI, source, None);
    assert!(report.diagnostics.get(URI).is_none_or(Vec::is_empty));
    let invalid = source.replace("root.draft = ", "root.title-text = ");
    let report = analysis::analyze(URI, &invalid, None);
    let diagnostic = &report.diagnostics[URI][0];
    assert_eq!(diagnostic["code"], "semantic");
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("read-only")
    );

    let unformatted = source.replace("title-text <- root.draft", "title-text< -root.draft");
    let edits = formatting::edits(&unformatted, &json!({}));
    let formatted = edits[0]["newText"].as_str().unwrap();
    assert!(formatted.contains("title-text <- root.draft;"));
    assert!(
        complete_at("component Demo inherits Window { property <int> count <- ro| }")
            .iter()
            .any(|item| item["label"] == "root")
    );
}

#[test]
fn formatting_supports_view_blocks_and_inline_callbacks() {
    let source = r#"export component App inherits Window{
callback rename(name:string)=>{let label:string=name;root.title=label;}
if true { Text{text <- if false {"a"} else {"b"};} } else {for item[i] in 2 {Text{text <- i+" "+item;}}}
}"#;
    let edits = formatting::edits(source, &json!({}));
    let formatted = edits[0]["newText"]
        .as_str()
        .unwrap_or_else(|| panic!("{edits}"));
    for expected in [
        "callback rename(name: string) => {\n        let label: string = name;",
        "if true {\n        Text {",
        "text <- if false {\n                \"a\"\n            } else {",
        "} else {\n        for item[i] in 2 {",
    ] {
        assert!(formatted.contains(expected), "{formatted}");
    }
    assert_eq!(formatting::edits(formatted, &json!({})), json!([]));
}
