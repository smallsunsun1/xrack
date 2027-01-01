use super::*;

#[test]
fn named_anchors_are_positions_independent_of_link_and_style_ranges() {
    use crate::StyledAnchor;
    let source =
        r##"<p><a href="#dock">Jump</a></p><p><a name="dock"></a>海岸 🚀<a name="end"></a></p>"##;
    let value = StyledText::from_html(source).unwrap();
    assert_eq!(value.text(), "Jump\n海岸 🚀");
    assert_eq!(value.anchor_position("dock"), Some(5));
    assert_eq!(value.anchor_position("end"), Some(value.text().len()));
    assert_eq!(value.links().len(), 1);
    assert_eq!(value.links()[0].href, "#dock");
    let clipped = value.clipped(5..value.text().len());
    assert_eq!(clipped.anchor_position("dock"), Some(0));
    assert_eq!(clipped.anchor_position("end"), Some(clipped.text().len()));
    assert_eq!(StyledText::from_html(&value.to_html()).unwrap(), value);
    assert_eq!(
        StyledText::from_markdown(&value.to_markdown()).unwrap(),
        value
    );
    let mut model = RichDocument::from_styled_text(value.clone()).unwrap();
    assert_eq!(model.styled_text().unwrap(), value);
    model.select_offsets(5, 5).unwrap();
    model.replace_selection("向").unwrap();
    assert_eq!(
        model.styled_text().unwrap().anchor_position("dock"),
        Some(8)
    );
    assert!(model.undo());
    assert_eq!(model.styled_text().unwrap(), value);
    assert!(model.redo());
    assert_eq!(model.replace_all("Jump", "See").unwrap(), 1);
    let current = model.styled_text().unwrap();
    assert_eq!(current.anchor_position("dock"), Some(7));
    let removed = current.with_typed_text(7..10, "", None).unwrap();
    assert_eq!(removed.anchor_position("dock"), None);
    let pasted = removed.with_fragment(0..0, &clipped).unwrap();
    assert_eq!(pasted.anchor_position("dock"), Some(0));
    assert!(
        value
            .with_anchors(vec![StyledAnchor {
                start: 6,
                name: "inside-scalar".into()
            }])
            .is_err()
    );
    assert!(
        value
            .with_anchors(vec![
                StyledAnchor {
                    start: 5,
                    name: "late".into()
                },
                StyledAnchor {
                    start: 0,
                    name: "early".into()
                }
            ])
            .is_err()
    );
    for html in [
        "<a name='bad target'></a>",
        "<a name=''></a>",
        "<a name='x'><a href='#x'>nested</a></a>",
    ] {
        assert!(StyledText::from_html(html).is_err(), "{html}");
    }
}

#[test]
fn typed_anchors_survive_adjacent_and_intersecting_formatting() {
    let text = StyledText::from_html(
        "<p><b>e<a name='first'></a>\u{301}二</b><a name='ab&amp;&quot;cd'></a>X</p>",
    )
    .unwrap();
    assert_eq!(text.anchor_position("first"), Some("e\u{301}".len()));
    let linked = text
        .with_link(0..text.text().len(), Some("#first"))
        .unwrap();
    assert_eq!(linked.anchors(), text.anchors());
    assert_eq!(linked.links().len(), 1);
    let exported = linked.to_html();
    assert!(!exported.contains("ab&\"cd"));
    assert_eq!(StyledText::from_html(&exported).unwrap(), linked);
    let empty = StyledText::from_html("<a name='empty'></a>").unwrap();
    assert_eq!(empty.anchor_position("empty"), Some(0));
    assert_eq!(StyledText::from_html(&empty.to_html()).unwrap(), empty);
    assert_eq!(
        empty
            .with_typed_text(0..0, "foo", None)
            .unwrap()
            .anchor_position("empty"),
        Some(3)
    );
    let lines =
        StyledText::from_html("<p>A<a name='a'></a></p><p><a name='b'></a></p><p>C</p>").unwrap();
    assert_eq!(
        RichDocument::from_styled_text(lines.clone())
            .unwrap()
            .styled_text()
            .unwrap(),
        lines
    );
}

#[test]
fn qt_clipboard_pre_preserves_wrapping_without_inventing_a_font() {
    let from_qt = |inner: &str| {
        let html = format!(
            r#"<html><head><meta name="qrichtext" content="1" /></head><body><pre style="margin-top:12px"><!--StartFragment-->{inner}<!--EndFragment--></pre></body></html>"#
        );
        StyledText::from_clipboard_html("left  right", &html).unwrap()
    };
    let text = from_qt("left  right");
    assert!(text.paragraph_style_at(0).no_wrap);
    assert!(text.runs().iter().all(|r| !r.style.monospace));
    let fixed = from_qt("<span style=\"font-family:'monospace'\">left  right</span>");
    assert!(fixed.runs()[0].style.monospace || fixed.runs()[0].style.font_family.is_some());
    assert!(
        StyledText::from_html("<pre>code</pre>").unwrap().runs()[0]
            .style
            .monospace
    );
}

#[test]
fn leading_local_style_and_email_autolinks_survive_safe_html_export() {
    let doc = StyledText::from_html(
        "<style>p.ok strong {color:#ba4411}</style><p class='ok'>Read <strong>now</strong></p>",
    )
    .unwrap();
    assert_eq!(doc.runs()[0].style.color, Some(crate::Color(0xba4411ff)));
    assert!(StyledText::from_html("<style>@import 'http://example.org';</style><p>X</p>").is_err());
    assert!(StyledText::from_html("<p>First</p><style>p{color:red}</style>").is_err());
    let note = StyledText::from_markdown("Ask <notes@example.org>").unwrap();
    assert_eq!(note.links()[0].href, "mailto:notes@example.org");
    assert_eq!(StyledText::from_html(&note.to_html()).unwrap(), note);
    assert_eq!(
        StyledText::from_markdown(&note.to_markdown()).unwrap(),
        note
    );
    let raw = StyledText::from_markdown_with_inline_images("Ask <notes@example.org>", |_| {
        Err("no images".into())
    })
    .unwrap();
    assert_eq!(note, raw);
}

#[test]
fn markdown_literals_share_markup_validation_with_the_document_importer() {
    for source in [
        "**Read** <a name='here'></a><u>now</u>",
        "<table><tr><td>One</td><td>Two</td></tr></table>",
        "<p style='text-align:right'>Indexed <strong>value</strong></p>",
    ] {
        let literal = StyledText::from_markdown(source).unwrap();
        let hosted = StyledText::from_markdown_with_inline_images(source, |_| {
            panic!("unexpected image in {source}")
        })
        .unwrap();
        assert_eq!(literal, hosted, "{source}");
    }
    for source in [
        "<img src='unresolved.png'>",
        "<script>unsupported</script>",
        "<div><strong>unfinished",
    ] {
        assert!(StyledText::from_markdown(source).is_err(), "{source}");
        assert!(
            StyledText::from_markdown_with_inline_images(source, |_| Err("missing".into()))
                .is_err(),
            "{source}"
        );
    }
}

#[test]
fn qt_selections_may_use_a_table_in_place_of_either_or_both_fragment_markers() {
    let table = "<table style='float:left'><tr><td><p>A</p></td></tr></table>";
    let paste = |body: &str, plain: &str| {
        StyledText::from_clipboard_html(
            plain,
            &format!(
                "<html><head><meta name=\"qrichtext\" content=\"1\" /></head><body>{body}</body></html>"
            ),
        )
    };
    for (body, plain, count) in [
        (
            format!("{table}<p>East<!--EndFragment--></p>"),
            "\nA\nEast",
            1,
        ),
        (
            format!("{table}<p>East<!--EndFragment--></p>"),
            "\nA\n\nEast",
            1,
        ),
        (
            format!("<p><!--StartFragment-->West</p>{table}"),
            "West\nA\n",
            1,
        ),
        (
            format!("{table}<p>North</p>{table}<p>南<!--EndFragment--></p>"),
            "\nA\nNorth\nA\n\n南",
            2,
        ),
        (format!("{table}<p>North</p>{table}"), "\nA\nNorth\nA\n", 2),
    ] {
        let doc = paste(&body, plain).unwrap_or_else(|| panic!("{body} {plain:?}"));
        assert_eq!(doc.text(), plain);
        assert_eq!(doc.tables().count(), count);
        assert_eq!(
            doc.tables().next().unwrap()[0]
                .style
                .cell
                .unwrap()
                .table
                .float,
            Some(FloatSide::Left)
        );
    }
    assert!(
        paste(
            &format!("{table}<p>East<!--EndFragment--> hidden</p>"),
            "\nA\nEast"
        )
        .is_none()
    );
    assert!(
        paste(
            &format!("outside<p><!--StartFragment-->East</p>{table}"),
            "East\nA\n"
        )
        .is_none()
    );
    assert!(
        paste(
            &format!("{table}<p>East<!--EndFragment--></p>"),
            "\nA\nWest"
        )
        .is_none()
    );
}

#[test]
fn markdown_code_keeps_physical_lines_without_changing_the_next_paragraph() {
    let doc = StyledText::from_markdown("Intro\n\n~~~rust\nlet x = 1;\n  two\n~~~\n\nEnd").unwrap();
    let force = |needle: &str| {
        doc.paragraph_style_at(doc.text().find(needle).unwrap())
            .no_wrap
    };
    assert!(!force("Intro") && force("let") && force("two") && !force("End"));
    assert_eq!(StyledText::from_html(&doc.to_html()).unwrap(), doc);
}

#[test]
fn flow_and_page_hints_preserve_text_positions_and_survive_portable_markup() {
    let seed = "<p style='white-space:nowrap;page-break-before:always'>A B</p><p style='white-space:normal;page-break-before:auto'>C</p><pre>D E\nF G</pre><table width='32%' style='float:right;page-break-after:always'><tr><td>Hi</td></tr></table>";
    let doc = StyledText::from_html(seed).unwrap();
    let at = |s: &str| doc.paragraph_style_at(doc.text().find(s).unwrap());
    assert!(doc.text().starts_with("A\u{a0}B\nC\nD E\nF G"));
    assert!(at("A").no_wrap && at("A").page_breaks.before);
    assert_eq!(at("C").page_breaks, PageBreaks::default());
    assert!(!at("C").no_wrap);
    assert!(at("D").no_wrap && at("F").no_wrap);
    let table = at("Hi").cell.unwrap().table;
    assert_eq!(table.float, Some(FloatSide::Right));
    assert!(table.page_breaks.after && !table.page_breaks.before);
    assert_eq!(StyledText::from_html(&doc.to_html()).unwrap(), doc);
    assert_eq!(StyledText::from_markdown(&doc.to_markdown()).unwrap(), doc);
    for source in [
        "<p style='page-break-before:left'>a</p>",
        "<table style='float:middle'><tr><td>x</td></tr></table>",
        "<p style='white-space:squash'>no</p>",
    ] {
        assert!(StyledText::from_html(source).is_err(), "{source}");
    }
}

#[test]
fn inline_images_support_both_html_positioning_forms_with_css_precedence() {
    let parse = |source: &str| {
        StyledText::from_html_with_inline_images(source, |_| {
            Ok(crate::ImageAsset::Loaded(
                crate::LoadedImage::from_rgba8([1, 1], vec![4, 9, 25, 255]).unwrap(),
            ))
        })
    };
    let seed = r#"<p><img src="A" align="left" alt="One"><img src="B" align="left" style="float:right;vertical-align:middle" alt="Two"><img src="C" align="right" style="float:none"></p>"#;
    let doc = parse(seed).unwrap();
    let images = doc.inline_images();
    assert_eq!(images[0].image.float(), Some(FloatSide::Left));
    assert_eq!(images[0].image.advance(), 0.);
    assert_eq!(images[1].image.float(), Some(FloatSide::Right));
    assert_eq!(
        images[1].image.alignment(),
        Some(crate::TextVerticalAlignment::Center)
    );
    assert_eq!(images[2].image.float(), None);
    let payloads = images
        .iter()
        .map(|img| (img.start, "AA==".to_owned()))
        .collect::<Vec<_>>();
    let html = doc
        .html_fragment_with_png(0..doc.text().len(), &payloads)
        .unwrap();
    assert_eq!(parse(&html).unwrap(), doc);
    assert!(parse("<img src='key' style='float:inline'>").is_err());
}

#[test]
fn rich_blocks_preserve_one_hard_boundary_and_authored_empty_paragraphs() {
    for (html, plain) in [
        ("<p>第一段</p><p>第二段</p>", "第一段\n第二段"),
        ("<p></p><p>Next</p><p></p>", "Next\n"),
        (
            "<p style='-qt-paragraph-type:empty'><br/></p><p>Next</p><p></p>",
            "\nNext\n",
        ),
        ("<div><p>One</p><p>Two</p></div>", "One\nTwo"),
        ("<h2>Title</h2><p>Body</p>", "Title\nBody"),
        ("<p>A<br>B</p><p>C</p>", "A\nB\nC"),
        ("<p>One</p><p></p><p>Two</p>", "One\nTwo"),
        (
            "<p>One</p><p style='-qt-paragraph-type:empty'></p><p>Two</p>",
            "One\n\nTwo",
        ),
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
    assert_eq!(
        RichDocument::from_styled_text(code.clone())
            .unwrap()
            .styled_text()
            .unwrap(),
        code
    );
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

#[test]
fn links_and_underlines_can_change_independently_and_round_trip() {
    let md = StyledText::from_markdown("[See](#route) and `code`").unwrap();
    let html = StyledText::from_html(
        "<a href='#route'>See<span style='text-decoration:none'>More</span><u>Now</u></a>",
    )
    .unwrap();
    assert_eq!(html.links().len(), 1);
    let marks = |doc: &StyledText, end: usize| {
        doc.spans(0..end)
            .map(|(range, style, link)| {
                assert!(link.is_some());
                doc.text()[range].to_owned() + if style.underline { "+" } else { "-" }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(marks(&md, 3), ["See-"]);
    assert_eq!(marks(&html, html.text().len()), ["See+", "More-", "Now+"]);
    for styled in [html, md] {
        let source = styled.to_html();
        assert_eq!(StyledText::from_html(&source).unwrap(), styled, "{source}");
        assert_eq!(
            StyledText::from_clipboard_html(styled.text(), &source).unwrap(),
            styled
        );
        assert_eq!(
            StyledText::from_markdown(&styled.to_markdown()).unwrap(),
            styled
        );
    }
}

#[test]
fn normal_kerning_keeps_uniform_glyphs_while_fences_suppress_wrapping() {
    for (content, fenced) in [
        ("`cargo test`", false),
        ("    indented\n    code", false),
        ("```rust\nlet x=0;\n```", true),
    ] {
        let doc = StyledText::from_markdown(content).unwrap();
        assert!(doc.runs()[0].style.monospace);
        assert!(!doc.runs()[0].style.has_typography());
        assert_eq!(doc.has_typography(), fenced);
        assert_eq!(doc.paragraph_style_at(0).no_wrap, fenced);
        assert!(doc.to_html().contains("font-kerning:normal"));
    }
    for value in ["'kern' 0", "'kern' 1, 'liga' 0", "'smcp' 1"] {
        let doc = StyledText::from_html(&format!(
            "<span style=\"font-feature-settings:{value}\">AV</span>"
        ))
        .unwrap();
        assert!(doc.has_typography(), "{value}");
    }
}

#[test]
fn kerning_and_small_caps_preserve_other_features_and_mixed_case_storage() {
    let html = r#"<p style="font-kerning:none;font-variant:small-caps">AVenues <span style="font-variant:normal;font-kerning:normal">Alt</span></p><p style="font:italic small-caps 18px Serif">Trail</p>"#;
    let styled = StyledText::from_html(html).unwrap();
    assert_eq!(styled.text(), "AVenues Alt\nTrail");
    let tags = |i: usize| {
        styled.runs()[i]
            .style
            .font_features
            .as_ref()
            .unwrap()
            .settings()
    };
    assert_eq!(tags(0), &[(*b"kern", 0), (*b"smcp", 1)]);
    assert_eq!(tags(1), &[(*b"kern", 1), (*b"smcp", 0)]);
    assert_eq!(tags(2), &[(*b"smcp", 1)]);
    assert_eq!(StyledText::from_html(&styled.to_html()).unwrap(), styled);
    let custom = StyledText::from_html(
        r#"<span style="font-feature-settings:'liga' 0;font-kerning:none">ffi</span>"#,
    )
    .unwrap();
    assert_eq!(
        custom.runs()[0]
            .style
            .font_features
            .as_ref()
            .unwrap()
            .settings(),
        &[(*b"kern", 0), (*b"liga", 0)]
    );
    assert!(StyledText::from_html("<p style='font-kerning:never'>reject</p>").is_err());
}

#[test]
fn table_edges_preserve_cascade_width_color_and_style_in_all_text_formats() {
    use crate::TableBorderStyle as Style;
    let cases = [
        r##"<table cellspacing="12" style="border-collapse:collapse;border:2px dashed #315a2e"><tr><td rowspan="2" style="border-right:4px double red">A</td><td style="border-left:2px dashed blue">B</td></tr><tr><td style="border-left:6px dotted lime">C</td></tr></table>"##,
        r#"<table style="border-style:inset;border-color:red"><tr><td style="border-width:1px 2px 3px 4px;border-style:solid dotted double dashed;border-color:red green blue;border-left:groove 5px rgb(1, 2, 3);border-bottom-style:none">A</td></tr></table>"#,
        r#"<table><tr><td style="border:solid 2px red;border-right-style:dot-dash;border-bottom-style:dot-dot-dash;border-top-style:ridge;border-left-style:outset">B</td></tr></table>"#,
    ];
    for html in cases {
        let styled = StyledText::from_html(html).unwrap();
        let encoded = styled.to_html();
        assert_eq!(
            StyledText::from_html(&encoded).unwrap(),
            styled,
            "{encoded}"
        );
        assert_eq!(
            StyledText::from_clipboard_html(styled.text(), &encoded).unwrap(),
            styled
        );
        assert_eq!(
            StyledText::from_markdown(&styled.to_markdown()).unwrap(),
            styled
        );
    }
    let styled = StyledText::from_html(cases[1]).unwrap();
    let cell = styled.table_at(1).unwrap()[0].style.cell.unwrap();
    let b = cell.resolved_borders();
    assert_eq!(b.map(|v| v.pixels()), [1., 2., 0., 5.]);
    assert_eq!(b[2].width.unwrap().pixels(), 3.);
    assert_eq!(b[2].color, Some(crate::Color(0x0000ffff)));
    assert_eq!(b[3].color, Some(crate::Color(0x010203ff)));
    assert_eq!(b[3].style, Some(Style::Groove));
    for style in [
        "border-width:2px 3px 4px 5px 6px",
        "border-top:2px 3px",
        "border-top-width:1px 2px",
        "border-top-color:url(local)",
        "border-left-style:random",
        "border:1px solid rgb(1,2,3",
        "border-top-left:2px",
        "border-width:-3px",
    ] {
        let html = format!("<table><tr><td style='{style}'>X</td></tr></table>");
        assert!(StyledText::from_html(&html).is_err(), "{style}");
    }
}

#[test]
fn rich_table_span_import_and_portable_copy_use_only_editable_anchors() {
    let src = r##"<table width="90%" border="2" cellpadding="8" cellspacing="3"><tr><th colspan="2">Top</th><th rowspan="2" bgcolor="#f9d552">Side</th></tr><tr><td width="50%" style="padding:2px 3px;border:1px solid red">A<br>B</td><td><p>二</p><p><a href="#done">Three</a></p></td></tr></table>"##;
    let doc = StyledText::from_html(src).unwrap();
    assert_eq!(doc.text(), "\nTop\nSide\nA\u{2028}B\n二\u{2029}Three\n");
    let anchors = doc.table_at(1).unwrap();
    assert_eq!(anchors.len(), 4);
    let first = anchors[0].style.cell.unwrap();
    assert_eq!(first.table.width, TableWidth::Percent(9000));
    assert_eq!(first.table.border.width.unwrap().pixels(), 2.);
    assert_eq!(first.table.padding.unwrap().pixels(), 8.);
    assert_eq!(first.table.spacing.pixels(), 3.);
    assert_eq!((first.column_span, first.rows, first.columns), (2, 2, 3));
    let side = anchors[1].style;
    assert_eq!(side.cell.unwrap().row_span, 2);
    assert_eq!(
        side.cell.unwrap().format.background,
        Some(crate::Color(0xf9d552ff))
    );
    assert_eq!(
        anchors[2].style.cell.unwrap().format.padding.unwrap()[1].pixels(),
        3.
    );
    assert_eq!(
        doc.adjacent_cell(1, false),
        Some(anchors[1].start..anchors[1].end)
    );
    let html = doc.to_html();
    assert_eq!(StyledText::from_html(&html).unwrap(), doc, "{html}");
    assert_eq!(
        StyledText::from_clipboard_html(doc.text(), &html).unwrap(),
        doc
    );
    assert_eq!(
        RichDocument::from_styled_text(doc.clone())
            .unwrap()
            .styled_text()
            .unwrap(),
        doc
    );
    let merged = StyledText::from_html(
        "<table><tr><td rowspan='2' colspan='2'>A</td></tr><tr></tr></table>",
    )
    .unwrap();
    assert_eq!(merged.table_at(1).unwrap().len(), 1);
    assert_eq!(StyledText::from_html(&merged.to_html()).unwrap(), merged);
}

#[test]
fn rich_table_merge_split_resize_and_caret_preserve_both_sources() {
    use TableOperation::*;
    let orig=StyledText::from_html_with_inline_images(r##"<table><tr><td><i>A</i></td><td><a href="#map">北</a></td></tr><tr><td><img src="tile" alt="tile"></td><td>Z</td></tr></table>"##,
        |_|Ok(crate::ImageAsset::Loaded(crate::LoadedImage::from_rgba8([1,1],vec![255;4]).unwrap()))).unwrap();
    let merged = orig.edit_table(1, MergeRight).unwrap();
    let doc = merged.document;
    assert_eq!(&doc.text()[merged.selection], "A\u{2028}北");
    assert!(doc.runs()[0].style.italic);
    assert_eq!(doc.links()[0].href, "#map");
    assert_eq!(doc.inline_images()[0].image, orig.inline_images()[0].image);
    assert_eq!(doc.table_at(1).unwrap().len(), 3);
    assert!(doc.edit_table(1, MergeDown).is_err());
    let expanded = doc
        .edit_table(doc.text().find('\u{fffc}').unwrap(), InsertColumn)
        .unwrap();
    assert_eq!(
        expanded
            .document
            .paragraph_style_at(1)
            .cell
            .unwrap()
            .column_span,
        3
    );
    assert_eq!(
        expanded
            .document
            .edit_table(expanded.selection.start, RemoveColumn)
            .unwrap()
            .document,
        doc
    );
    let lower = doc
        .edit_table(doc.text().find('\u{fffc}').unwrap(), MergeRight)
        .unwrap()
        .document;
    let all = lower.edit_table(1, MergeDown).unwrap().document;
    assert_eq!(all.table_at(1).unwrap().len(), 1);
    let top = all.edit_table(1, RemoveRow).unwrap().document;
    assert_eq!(top.table_at(1).unwrap()[0].style.cell.unwrap().row_span, 1);
    let split = all.edit_table(1, Split).unwrap().document;
    assert_eq!(split.table_at(1).unwrap().len(), 4);
    assert!(
        split
            .text()
            .contains("A\u{2028}北\u{2028}\u{fffc}\u{2028}Z")
    );
    assert_eq!(split.links().len(), 1);
    assert_eq!(split.inline_images().len(), 1);
}

#[test]
fn rich_table_rejects_overlap_holes_and_out_of_range_spans_before_resolving_assets() {
    for source in [
        "<table><tr><td rowspan='0'>A</td></tr></table>",
        "<table><tr><td rowspan='2'>A</td></tr></table>",
        "<table><tr><td>A</td><td rowspan='2'>B</td></tr><tr><td colspan='2'>C</td></tr></table>",
        "<table><tr><td>A</td><td>B</td></tr><tr><td>C</td></tr></table>",
        "<table><tr><td colspan='64' rowspan='65'>A</td></tr></table>",
        "<table width='101%'><tr><td>x</td></tr></table>",
        "<table><tr><td style='padding:NaNpx'>x</td></tr></table>",
    ] {
        let html = format!("<img src='first'>{source}");
        assert!(
            StyledText::from_html_with_inline_images(&html, |_| panic!("no asset lookup")).is_err(),
            "{html}"
        );
    }
    let ordinary = StyledText::table(1, 2).unwrap();
    for (key, n) in [(0, 0), (1, 2), (2, u16::MAX), (3, 1)] {
        let mut entries = ordinary.paragraphs().to_vec();
        let cell = entries[0].style.cell.as_mut().unwrap();
        match key {
            0 => cell.column_span = n,
            1 => cell.row_span = n,
            2 => cell.column = n,
            _ => cell.anchors = n,
        }
        assert!(ordinary.with_paragraphs(entries).is_err());
    }
}

#[test]
fn opentype_settings_keep_explicit_tags_in_storage_undo_and_clipboard() {
    let input = r##"<p style="font-weight:600;word-spacing:6px;letter-spacing:0.5px"><span style="font-feature-settings:'liga' off, 'kern' 1;font-variation-settings:'wght' 651.5, 'wdth' 93.25">AV office عربى</span></p>"##;
    let value = StyledText::from_html(input).unwrap();
    let style = &value.runs()[0].style;
    assert_eq!(style.effective_weight(400), 600);
    assert_eq!(style.word_spacing.unwrap().pixels(), 6.);
    assert_eq!(style.letter_spacing.unwrap().pixels(), 0.5);
    assert_eq!(
        style.font_features.as_ref().unwrap().settings(),
        &[(*b"kern", 1), (*b"liga", 0)]
    );
    assert_eq!(
        style.font_variations.as_ref().unwrap().value(b"wght"),
        Some(651.5)
    );
    let html = value.to_html();
    assert_eq!(StyledText::from_html(&html).unwrap(), value, "{html}");
    assert_eq!(
        StyledText::from_clipboard_html(value.text(), &html),
        Some(value.clone())
    );
    let mut doc = RichDocument::from_styled_text(value.clone()).unwrap();
    doc.select_offsets(0, value.text().len()).unwrap();
    doc.toggle_mark(DocumentMark::Bold).unwrap();
    assert_eq!(
        doc.styled_text().unwrap().runs()[0]
            .style
            .effective_weight(400),
        400
    );
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), value);
    let other = OpenTypeFeatures::parse("liga=1,kern=1,liga=0").unwrap();
    assert_eq!(style.font_features.as_ref(), Some(&other));
    const TAGS: &[([u8; 4], u16)] = &[(*b"kern", 1), (*b"liga", 0)];
    let literal = OpenTypeFeatures::from_compiled(TAGS);
    assert_eq!(other, literal);
    assert_eq!(
        style.font_variations.as_ref(),
        FontVariations::parse("wdth=93.25, wght=651.5").as_ref()
    );
    let plain = value
        .with_format(0..value.text().len(), RichTextFormat::Clear)
        .unwrap();
    assert!(plain.runs().is_empty());
}

#[test]
fn opentype_input_checks_tags_limits_and_numeric_domains() {
    for item in [
        "kern=-1",
        "ker=1",
        "abcd=",
        "abcde=0",
        "'kern' 999999",
        "éé=1",
        "'liga 1",
        "kern=1,",
    ] {
        assert!(OpenTypeFeatures::parse(item).is_none(), "{item}");
    }
    for item in [
        "wght=NaN",
        "wdth=inf",
        "xtra=-40000",
        "bad=1",
        "wght",
        "wdth=2.5px",
        "opsz=1.0;",
    ] {
        assert!(FontVariations::parse(item).is_none(), "{item}");
    }
    for css in [
        "font-weight:0",
        "font-weight:1001",
        "word-spacing:NaNpx",
        "letter-spacing:600px",
        "font-feature-settings:bad",
        "font-variation-settings:wght=1e20",
    ] {
        let html = format!(r#"<span style="{css}">x</span>"#);
        assert!(StyledText::from_html(&html).is_err(), "{html}");
    }
    let many = (0..33)
        .map(|i| format!("t{i:03}=1"))
        .collect::<Vec<_>>()
        .join(",");
    assert!(OpenTypeFeatures::parse(&many).is_none());
    assert!(FontVariations::parse(&many).is_none());
    assert_eq!(
        FontVariations::parse("wght=0,GRAD=-2.25")
            .unwrap()
            .to_string(),
        "'GRAD' -2.25, 'wght' 0"
    );
}

#[test]
fn rich_table_plain_clipboard_accepts_only_equivalent_in_cell_newlines() {
    let html = "<table><tr><td>A<br>B</td><td><p>C</p><p>D</p></td></tr></table>";
    for text in ["A\nB\nC\nD", "\nA\nB\nC\nD\n", "A\r\nB\r\nC\r\nD"] {
        let doc = StyledText::from_clipboard_html(text, html).unwrap();
        assert!(doc.text().contains("A\u{2028}B\nC\u{2029}D"));
        assert_eq!(doc.table_at(1).unwrap().len(), 2);
    }
    for text in ["A\nB\nC\nX", "A B\nC\nD", "A\nB\nCD", "A\nB\nC\nD\n\n"] {
        assert!(StyledText::from_clipboard_html(text, html).is_none());
    }
    assert!(StyledText::from_clipboard_html("A\nB", "A\u{2028}B").is_none());
}

#[test]
fn rich_blocks_clipboard_rejoins_preformatted_lines_rules_and_nested_list_boundaries() {
    let pre = "<pre><!--StartFragment--><span style=\"font-family:'monospace'\">a</span></pre>\n<pre><span style=\"font-family:'monospace'\">  b</span><!--EndFragment--></pre>";
    let doc = StyledText::from_clipboard_html("a\n  b", pre).unwrap();
    assert_eq!(doc.runs().len(), 2);
    assert!(doc.runs().iter().all(|r| r.style.monospace));
    let hr = "<p><!--StartFragment-->a</p>\n<hr />\n<p>b<!--EndFragment--></p>";
    assert!(
        StyledText::from_clipboard_html("a\n\nb", hr)
            .unwrap()
            .paragraph_style_at(2)
            .rule
    );
    assert!(
        StyledText::from_clipboard_html("a\n\nb", &hr.replace("<hr />", "<hr onclick='go()'>"))
            .is_none()
    );
    let list = "<ol start='4'><li><!--StartFragment-->Tea\n<ul><li>Green</li></ul></li>\n<li>Milk<!--EndFragment--></li></ol>";
    let doc = StyledText::from_clipboard_html("Tea\nGreen\nMilk", list).unwrap();
    assert_eq!(doc.list_marker_at(10), Some(ListMarker::Numbered(5)));
}

#[test]
fn rich_blocks_dynamic_preview_isolates_invalid_or_incomplete_blocks() {
    let html =
        "<p><b>Left 👩‍💻</b></p>\n<p><a href='javascript:bad'>Middle</a></p>\n<p><i>Right</i></p>";
    let a = StyledText::html_or_plain(html);
    assert_eq!(
        a.text(),
        "Left 👩‍💻\n<p><a href='javascript:bad'>Middle</a></p>\nRight"
    );
    assert!(a.runs()[0].style.bold && a.runs()[1].style.italic);
    assert!(a.links().is_empty());
    assert!(!a.to_html().contains("<a href="));
    let unfinished = "<p><b>Left</b></p><p><i>unclosed";
    let b = StyledText::html_or_plain(unfinished);
    assert_eq!(b.text(), "Left\n<p><i>unclosed");
    assert!(b.runs()[0].style.bold);
    let source = "**前**\n\n[bad](javascript:bad)\n\n> [Next](#go)";
    let c = StyledText::markdown_or_plain(source);
    assert_eq!(c.text(), "前\n[bad](javascript:bad)\nNext");
    assert_eq!(c.links().len(), 1);
    assert_eq!(c.links()[0].href, "#go");
    assert_eq!(c.paragraph_style_at(c.text().len()).quote_depth, 1);
    assert!(c.runs()[0].style.bold);
    assert!(StyledText::from_html(html).is_err());
    let lone = "<p><img src='x' onerror='bad'></p>";
    assert_eq!(StyledText::html_or_plain(lone).text(), lone);
}

#[test]
fn rich_table_mixed_edits_keep_one_anchor_per_slot_and_valid_selections() {
    use TableOperation::*;
    let mut seed = 0x345108u32;
    let mut choose = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) as usize) % n
    };
    let ops = [
        InsertRow,
        InsertColumn,
        RemoveRow,
        RemoveColumn,
        ToggleHeader,
        MergeRight,
        MergeDown,
        Split,
        Width(TableWidth::Percent(8100)),
        ColumnWidth(TableWidth::Pixels(61)),
    ];
    for _ in 0..12 {
        let mut doc=StyledText::from_html(r##"<p>Pre</p><table><tr><th>A</th><th>北</th></tr><tr><td><a href="#leaf">جيد</a></td><td><i>👩‍💻</i></td></tr></table><p>End</p>"##).unwrap();
        for _ in 0..24 {
            let anchors = doc.table_at(4).unwrap();
            let cell = anchors[choose(anchors.len())];
            let shape = cell.style.cell.unwrap();
            let op = ops[choose(ops.len())];
            if op == RemoveRow && shape.rows == 1 || op == RemoveColumn && shape.columns == 1 {
                continue;
            }
            match doc.edit_table(cell.start, op) {
                Ok(update) => {
                    let current = update
                        .document
                        .table_cell_at(update.selection.start)
                        .unwrap();
                    assert_eq!(current.start..current.end, update.selection);
                    doc = update.document;
                }
                Err(_) if matches!(op, MergeRight | MergeDown | Split) => continue,
                Err(err) => panic!("{op:?}: {err}"),
            }
            let anchors = doc.table_at(4).unwrap();
            let shape = anchors[0].style.cell.unwrap();
            let mut coverage = vec![0; usize::from(shape.rows) * usize::from(shape.columns)];
            for (i, p) in anchors.iter().enumerate() {
                let c = p.style.cell.unwrap();
                assert_eq!((c.index(), c.count()), (i, anchors.len()));
                for r in c.row..c.row + c.row_span {
                    for col in c.column..c.column + c.column_span {
                        coverage[(r * c.columns + col) as usize] += 1;
                    }
                }
            }
            assert!(coverage.iter().all(|n| *n == 1));
            assert!(doc.text().starts_with("Pre\n") && doc.text().ends_with("\nEnd"));
            assert_eq!(StyledText::from_html(&doc.to_html()).unwrap(), doc);
        }
    }
}

#[test]
fn nested_grids_round_trip_each_paragraph_and_edit_only_the_target_grid() {
    use TableOperation::*;
    let source = r##"<table width="100%"><tr><td bgcolor="#fbe7cd"><p align="center">In</p><table width="75%"><tr><th>nested</th><td><p align="right">特</p><p style="color:blue;line-height:120%;background-color:#ffcccc">last</p></td></tr></table><p align="right">Out</p></td><td>B</td></tr></table>"##;
    let doc = StyledText::from_html(source).unwrap();
    assert_eq!(
        doc.text(),
        "\nIn\u{2029}nested\u{2029}特\u{2029}last\u{2029}\u{2029}Out\nB\n"
    );
    let at = doc.text().find("nested").unwrap();
    let last = doc.text().find("last").unwrap();
    let outer = doc.table_at(1).unwrap();
    assert_eq!(outer.len(), 2);
    assert_eq!(outer[0].end, doc.text().find("\nB").unwrap());
    let inner = doc.table_at(last).unwrap();
    assert_eq!(inner[0].start, at);
    assert_eq!(inner[1].start, doc.text().find('特').unwrap());
    assert_eq!(doc.table_cell_at(last), Some(&inner[1]));
    assert_eq!(doc.tables().count(), 2);
    assert_eq!(
        doc.paragraph_style_at(last).background,
        Some(crate::Color(0xffccccff))
    );
    assert_eq!(
        doc.paragraph_style_at(inner[1].start).alignment,
        Some(crate::TextHorizontalAlignment::Right)
    );
    assert!(doc.with_typed_text(at..last, "x", None).is_err());
    assert!(doc.with_typed_text(1..outer[0].end, "oops", None).is_err());
    let formatted = doc.edit_table(last, ToggleHeader).unwrap().document;
    assert!(formatted.paragraph_style_at(last).cell.unwrap().header);
    assert_eq!(formatted.table_at(1), doc.table_at(1));
    let resized = doc.edit_table(1, InsertRow).unwrap();
    assert_eq!(resized.document.table_at(at), doc.table_at(at));
    assert_eq!(resized.document.table_at(1).unwrap().len(), 4);
    let inserted = doc.edit_table(at, InsertColumn).unwrap();
    assert_eq!(inserted.document.table_at(at).unwrap().len(), 3);
    assert_eq!(inserted.document.table_at(1).unwrap().len(), 2);
    assert_eq!(
        inserted
            .document
            .edit_table(inserted.selection.start, RemoveColumn)
            .unwrap()
            .document,
        doc
    );
    let merged = doc.edit_table(1, MergeRight).unwrap().document;
    assert_eq!(merged.table_at(1).unwrap().len(), 1);
    assert_eq!(merged.table_at(at), doc.table_at(at));
    let removed = doc.edit_table(at, Remove).unwrap().document;
    assert_eq!(removed.text(), "\nIn\u{2029}\u{2029}Out\nB\n");
    let mut model = RichDocument::from_styled_text(doc.clone()).unwrap();
    model.select_offsets(last, last + 4).unwrap();
    model
        .format_paragraphs(ParagraphFormat::Alignment(Some(
            crate::TextHorizontalAlignment::Center,
        )))
        .unwrap();
    assert_eq!(
        model
            .styled_text()
            .unwrap()
            .paragraph_style_at(last)
            .alignment,
        Some(crate::TextHorizontalAlignment::Center)
    );
    assert_eq!(
        model
            .styled_text()
            .unwrap()
            .paragraph_style_at(inner[1].start),
        doc.paragraph_style_at(inner[1].start)
    );
    model.replace_selection("later").unwrap();
    assert!(model.styled_text().unwrap().text().contains("later"));
    assert!(model.undo() && model.undo());
    assert_eq!(model.styled_text().unwrap(), doc);
    for d in [
        &doc,
        &formatted,
        &resized.document,
        &removed,
        &merged,
        &inserted.document,
    ] {
        let html = d.to_html();
        assert_eq!(StyledText::from_html(&html).unwrap(), *d, "{html}");
        let plain = d.text().replace('\u{2029}', "\n");
        assert_eq!(
            StyledText::from_clipboard_html(&plain, &html).as_ref(),
            Some(d)
        );
    }
}

#[test]
fn inner_table_empty_carriers_and_depth_limit_are_checked_before_images() {
    let html =
        "<table><tr><td>In<table><tr><td>nested</td></tr></table></td><td>B</td></tr></table>";
    let doc = StyledText::from_html(html).unwrap();
    assert_eq!(doc.text().replace('\u{2029}', "\n"), "\nIn\nnested\n\nB\n");
    assert_eq!(StyledText::from_html(&doc.to_html()).unwrap(), doc);
    let mut parts = doc.paragraphs().to_vec();
    parts[1].style.cell.as_mut().unwrap().depth = 2;
    assert!(doc.with_paragraphs(parts).is_err());
    let mut nested = String::from("z");
    for n in 1..=TableCell::MAX_DEPTH {
        nested = format!("<table><tr><td>{nested}</td></tr></table>");
        let doc = StyledText::from_html(&nested).unwrap();
        assert_eq!(doc.tables().count(), usize::from(n));
        assert_eq!(StyledText::from_html(&doc.to_html()).unwrap(), doc);
    }
    let invalid = format!("<table><tr><td><img src='test'>{nested}</td></tr></table>");
    assert!(
        StyledText::from_html_with_inline_images(&invalid, |_| panic!("unexpected read")).is_err()
    );
}

#[test]
fn outer_margins_apply_only_to_direct_items_and_first_and_last_code_lines() {
    let cases = [
        (
            "<pre>foo\n  mid\nlast</pre>",
            vec![(12., 0.), (0., 0.), (0., 12.)],
        ),
        (
            "<ul><li>one</li><li>two<ul><li>nested</li></ul></li></ul>",
            vec![(12., 0.), (0., 12.), (0., 0.)],
        ),
        (
            "<ol style='margin:5px 0 7px'><li>one</li><li>two</li></ol>",
            vec![(5., 0.), (0., 7.)],
        ),
        ("<ul><li style='margin:0'>one</li></ul>", vec![(0., 0.)]),
        (
            "<dl><dt>Term</dt><dd>Value</dd></dl>",
            vec![(8., 0.), (0., 8.)],
        ),
        (
            "<p style='margin:0'>First</p><p>Second</p>",
            vec![(0., 0.), (12., 12.)],
        ),
    ];
    for (html, want) in cases {
        let doc = StyledText::from_html(html).unwrap();
        let got = paragraph_ranges(doc.text())
            .map(|r| {
                let style = doc.paragraph_style_at(r.start);
                (style.space_before.pixels(), style.space_after.pixels())
            })
            .collect::<Vec<_>>();
        assert_eq!(got, want, "{html}");
        assert_eq!(
            StyledText::from_html(&doc.to_html()).unwrap(),
            doc,
            "{html}"
        );
    }
    let table = StyledText::from_html(
        "<table><tr><td><ul><li>first</li><li>end</li></ul></td></tr></table>",
    )
    .unwrap();
    assert_eq!(table.paragraph_style_at(1).space_before.pixels(), 12.);
    assert_eq!(
        table
            .paragraph_style_at(table.text().find("end").unwrap())
            .space_after
            .pixels(),
        12.
    );
    assert_eq!(StyledText::from_html(&table.to_html()).unwrap(), table);
}

#[test]
fn attribute_and_sibling_selectors_remain_local_and_preserve_specificity() {
    let source = r##"<html lang="en-US"><head><style>
        html[lang|=en] > body p[title='First, day'] { line-height: 0.635cm }
        p.a + p[class~=note] > a[href^="#"] { color: green }
        p.a ~ p > a[href] { font-weight:bold }
        p.a + p > a[href$="map"] { font-style:italic }
        p[title*="day"], #target { color:red }
        #target { color:blue }
    </style></head><body><p title="First, day" class="a">A</p><p class="note new"><a href="#map">B</a></p><p><a href="#map">C</a></p><div><p><a id="target" href="#map">D</a></p></div></body></html>"##;
    let value = StyledText::from_html(source).unwrap();
    let style = |s: &str| {
        let i = value.text().find(s).unwrap();
        value.spans(i..i + 1).next().unwrap().1
    };
    assert_eq!(style("A").color, Some(crate::Color(0xff0000ff)));
    assert_eq!(value.paragraph_style_at(0).line_height.resolve(18.), 24.);
    assert_eq!(style("B").color, Some(crate::Color(0x008000ff)));
    assert!(style("B").bold && style("B").italic && style("B").underline);
    assert!(style("C").bold && !style("C").italic);
    assert_eq!(style("D").color, Some(crate::Color(0x0000ffff)));
    assert!(!style("D").bold && !style("D").italic);
    assert_eq!(StyledText::from_html(&value.to_html()).unwrap(), value);
    let sibling = StyledText::from_html(
        "<head><style>br + span {color:red}</style></head><p>A<br><span>B</span><span>C</span></p>",
    )
    .unwrap();
    assert_eq!(sibling.runs().len(), 1);
    assert_eq!(
        &sibling.text()[sibling.runs()[0].start..sibling.runs()[0].end],
        "B"
    );
}

#[test]
fn font_shorthand_case_mapping_and_local_child_selectors_keep_source_offsets() {
    let html = r##"<html><head><style>section span.note {color:steelblue} .box > span.note {font:italic bold 18px 'Segoe UI'} section .tag.note {text-transform:uppercase;text-decoration:underline overline} #end {font-size:125%}</style></head><body><section class="box"><span class="tag note">Straße</span> <span id="end">tail</span></section></body></html>"##;
    let doc = StyledText::from_html(html).unwrap();
    assert_eq!(doc.text(), "Straße tail");
    let first = &doc.runs()[0].style;
    assert!(first.bold && first.italic && first.underline && first.overline);
    assert_eq!(first.color, Some(crate::Color(0x4682b4ff)));
    assert_eq!(first.font_size.unwrap().pixels(), 18.);
    assert_eq!(first.font_family.as_ref().unwrap().as_str(), "Segoe UI");
    let (value, map) = first.transform.shape_text("Straße");
    assert_eq!(value, "STRASSE");
    assert_eq!(map, [0, 1, 2, 3, 4, 4, 6]);
    assert_eq!(
        doc.runs()
            .last()
            .unwrap()
            .style
            .font_scale
            .unwrap()
            .factor(),
        1.25
    );
    assert_eq!(StyledText::from_html(&doc.to_html()).unwrap(), doc);
    for bad in [
        "p > > b",
        "a[href=]",
        "a[title='missing]",
        "a[][]",
        "p + > span",
        "span[lang~=]",
        "p ~",
        ".x:focus",
        "#a#b",
        "a b c d e f g h i",
    ] {
        let s = format!("<head><style>{bad} {{color:blue}}</style></head><p>T</p>");
        assert!(StyledText::from_html(&s).is_err());
    }
}

#[test]
fn list_labels_flow_across_cell_paragraphs_and_restart_in_the_next_cell() {
    let html = "<table><tr><td><ol start='25' type='A'><li>X</li><li>Y</li><li>Z</li></ol></td><td><ol type='i' start='4'><li>R</li><li>S</li></ol></td></tr></table>";
    let doc = StyledText::from_html(html).unwrap();
    for (name, label) in [
        ("X", "Y."),
        ("Y", "Z."),
        ("Z", "AA."),
        ("R", "iv."),
        ("S", "v."),
    ] {
        assert_eq!(
            doc.list_marker_at(doc.text().find(name).unwrap())
                .unwrap()
                .to_string(),
            label
        );
    }
    assert_eq!(StyledText::from_html(&doc.to_html()).unwrap(), doc);
    let other = StyledText::from_html(
        "<ul type='square'><li>Bold</li></ul><ul type='circle'><li>Thin</li></ul>",
    )
    .unwrap();
    assert_eq!(other.list_marker_at(0).unwrap().to_string(), "▪");
    assert_eq!(other.list_marker_at(5).unwrap().to_string(), "◦");
    assert_eq!(StyledText::from_html(&other.to_html()).unwrap(), other);
}

#[test]
fn qt_structural_wrappers_preserve_mixed_fragments_and_reject_text_injection() {
    let head = "<html><head><meta name=\"qrichtext\" content=\"1\" /></head><body>";
    let html = format!(
        "{head}<p><!--StartFragment--><b>Now</b></p><table><tr><td>First</td></tr></table><p>After<!--EndFragment--></p></body></html>"
    );
    let plain = "Now\nFirst\n\nAfter";
    let doc = StyledText::from_clipboard_html(plain, &html).unwrap();
    assert_eq!(doc.text(), plain);
    assert!(doc.runs()[0].style.bold);
    assert_eq!(doc.tables().count(), 1);
    assert!(StyledText::from_clipboard_html(plain, &html.replace("Now", "Other")).is_none());
    let marked = format!(
        "{head}<ol><li><!--StartFragment-->Top<ul><li>Inner<!--EndFragment--></li></ul></li></ol></body></html>"
    );
    let nested = StyledText::from_clipboard_html("Top\nInner", &marked).unwrap();
    assert_eq!(nested.paragraph_style_at(4).list.unwrap().depth, 2);
    let pre = StyledText::from_clipboard_html("A\tB", "<pre>A\tB</pre>").unwrap();
    assert!(pre.runs()[0].style.monospace);
}
