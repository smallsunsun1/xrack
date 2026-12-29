use super::*;

#[test]
fn rich_blocks_preserve_one_hard_boundary_and_authored_empty_paragraphs() {
    for (html, plain) in [
        ("<p>第一段</p><p>第二段</p>", "第一段\n第二段"),
        ("<p></p><p>Next</p><p></p>", "\nNext\n"),
        ("<div><p>One</p><p>Two</p></div>", "One\nTwo"),
        ("<h2>Title</h2><p>Body</p>", "Title\nBody"),
        ("<p>A<br>B</p><p>C</p>", "A\nB\nC"),
        ("<p>One</p><p></p><p>Two</p>", "One\n\nTwo"),
    ] {
        let doc = StyledText::from_html(html).unwrap();
        assert_eq!(doc.text(), plain, "{html}");
        assert_eq!(
            StyledText::from_html(&doc.to_html()).unwrap(),
            doc,
            "{html}"
        );
    }
    let code = StyledText::from_markdown("A\n\n```rust\nlet a = 3;\n  B\n```\n\nC").unwrap();
    assert_eq!(code.text(), "A\nlet a = 3;\n  B\nC");
    assert!(code.runs()[0].style.monospace);
}

#[test]
fn rich_blocks_nested_quote_and_rule_work_in_streaming_literal_and_dynamic_text() {
    let source = "**收到**\n\n> Earlier\n>\n> > Nested\n\n---\n\n[查看](#log)";
    let doc = StyledText::markdown_or_plain(source);
    assert_eq!(doc.text(), "收到\nEarlier\nNested\n\n查看");
    assert_eq!(doc.links()[0].href, "#log");
    assert!(doc.runs()[0].style.bold);
    assert_eq!(doc.paragraph_style_at(7).quote_depth, 1);
    assert_eq!(doc.paragraph_style_at(15).quote_depth, 2);
    assert!(doc.paragraph_style_at(22).rule);
    let mut stream = crate::MarkdownStream::default();
    for (i, _) in source.char_indices() {
        let partial = &source[..i];
        assert_eq!(stream.update(partial), StyledText::from_markdown(partial));
    }
    assert_eq!(stream.update(source).unwrap(), doc);
    assert_eq!(StyledText::from_html(&doc.to_html()).unwrap(), doc);
    let html = StyledText::from_html("<blockquote><p>Earlier</p></blockquote><p>Now</p>").unwrap();
    assert_eq!(html.text(), "Earlier\nNow");
    assert_eq!(html.paragraph_style_at(0).quote_depth, 1);
    assert_eq!(html.paragraph_style_at(8).quote_depth, 0);
    assert!(
        StyledText::from_html(&format!(
            "{}A{}",
            "<blockquote>".repeat(9),
            "</blockquote>".repeat(9)
        ))
        .is_err()
    );
}

#[test]
fn rich_blocks_cascade_and_alignment_survive_html_and_clipboard() {
    use crate::{Color, ParagraphLineHeight, TextHorizontalAlignment};
    let html = r##"<html><head><style>p.note { color:red;font-size:22px; margin:5px 12px; }
    p {color:#0f0;} #line {color:#184b88;} </style></head><body><p class="note" id="line"
    style="text-align:justify;line-height:150%;text-indent:-8px;background-color:#cceeff">AB <span style="color:blue">CD</span></p><p style="line-height:18pt">EF</p></body></html>"##;
    let doc = StyledText::from_html(html).unwrap();
    assert_eq!(doc.text(), "AB CD\nEF");
    let p = doc.paragraph_style_at(0);
    assert_eq!(p.alignment, Some(TextHorizontalAlignment::Justify));
    assert_eq!(p.margin_left.pixels(), 12.);
    assert_eq!(p.margin_right.pixels(), 12.);
    assert_eq!(p.first_line_indent.pixels(), -8.);
    assert_eq!(p.background, Some(Color(0xcceeffff)));
    assert_eq!(p.line_height.resolve(20.), 30.);
    assert!(
        matches!(doc.paragraph_style_at(6).line_height, ParagraphLineHeight::Fixed(n) if n.pixels()==24.)
    );
    assert_eq!(doc.runs()[0].style.color, Some(Color(0x184b88ff)));
    assert_eq!(doc.runs()[0].style.font_size.unwrap().pixels(), 22.);
    assert_eq!(doc.runs()[1].style.color, Some(Color(0x0000ffff)));
    let encoded = doc.to_html();
    assert_eq!(StyledText::from_html(&encoded).unwrap(), doc, "{encoded}");
    assert_eq!(
        StyledText::from_clipboard_html(doc.text(), &encoded),
        Some(doc)
    );
}

#[test]
fn rich_blocks_dynamic_preview_preserves_safe_neighbors_and_never_loads_images() {
    let a = StyledText::markdown_or_plain("**Before** ![Hills](private.png) [After](#x)");
    assert_eq!(a.text(), "Before Hills After");
    assert!(a.runs()[0].style.bold);
    assert_eq!(a.links()[0].href, "#x");
    let source = "<i>A</i><span style='color:red;unknown-prop:22'>B</span><u>C</u>";
    let b = StyledText::html_or_plain(source);
    assert!(StyledText::from_html(source).is_err());
    assert_eq!(b.text(), "ABC");
    assert!(b.runs()[0].style.italic && b.runs()[2].style.underline);
    for s in [
        "<head><style>#x { background:url(bad) }</style></head><p>Hello</p>",
        "<head><style>@import 'a.css'</style></head><p>Hello</p>",
        "<p style='line-height:NaN'>Bad</p>",
        "<p style='line-height:0'>Bad</p>",
        "<p style='text-indent:infinitypx'>Bad</p>",
        "<head><style>p {color:red</style></head><p>Bad</p>",
    ] {
        assert!(StyledText::from_html(s).is_err(), "{s}");
    }
}

#[test]
fn rich_blocks_typing_replaces_empty_rule_and_undo_restores_it() {
    let before = StyledText::horizontal_rule();
    let flat = before.with_typed_text(1..1, "note", None).unwrap();
    assert_eq!(flat.text(), "\nnote\n");
    assert!(!flat.paragraph_style_at(1).rule);
    let mut doc = RichDocument::from_styled_text(before.clone()).unwrap();
    doc.select_offsets(1, 1).unwrap();
    doc.replace_selection("note").unwrap();
    assert_eq!(doc.styled_text().unwrap(), flat);
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), before);
}
