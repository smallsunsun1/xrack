use super::*;

#[test]
fn plain_gap_edits_match_rebuilding_marks_links_paragraphs_and_boundary_cases() {
    let source = StyledText::from_html(concat!(
        "<p><a href='#one'>Here</a> plain words <b>next</b></p>",
        "<p align='right'>tail <i>end</i></p>"
    ))
    .unwrap();
    let at = source.text().find("words").unwrap();
    for (range, updated) in [
        (at..at, "more "),
        (at..at + 2, ""),
        (at..at + 3, "WOW"),
        (at..at, "🏆"),
    ] {
        let fast = source.splice_plain_gap(&range, updated).unwrap();
        let expected = source
            .with_fragment(range.clone(), &StyledText::from_plain_text(updated))
            .unwrap();
        assert_eq!(fast, expected);
        assert_eq!(fast.inline_edit_since(&source), Some(at));
        assert_eq!(
            source.with_typed_text(range, updated, None).unwrap(),
            expected
        );
        assert!(std::ptr::eq(fast.links(), source.links()));
    }
    for (range, insert) in [
        (0..1, "A"),
        (4..4, "plain"),
        (at..at, "\u{301}"),
        (at..at, "\n"),
    ] {
        assert!(source.splice_plain_gap(&range, insert).is_none());
    }
    assert_eq!(source.text(), "Here plain words next\ntail end");
}

#[test]
fn plain_gap_shifts_follow_unicode_graphemes_and_refuse_crossing_clusters() {
    let source = StyledText::from_html(
        "<p><b>AB</b> 河畔 👩‍💻 العربية e\u{301}  <a href='#tail'>后</a> <i>记</i></p>",
    )
    .unwrap();
    let pairs = [
        ("畔", "岸边"),
        ("👩‍💻", "🏞️"),
        ("العربية", "الماء"),
        ("e\u{301}", "é"),
    ];
    let mut current = source;
    for (word, replacement) in pairs {
        let i = current.text().find(word).unwrap();
        let range = i..i + word.len();
        let shifted = current.splice_plain_gap(&range, replacement).unwrap();
        let rebuilt = current
            .with_fragment(range.clone(), &StyledText::from_plain_text(replacement))
            .unwrap();
        assert_eq!(shifted.shifted_runs_from(&current), Some(1));
        assert!(
            shifted
                .spans(0..shifted.text().len())
                .eq(rebuilt.spans(0..rebuilt.text().len()))
        );
        assert_eq!(shifted, rebuilt);
        assert_eq!(
            current.with_typed_text(range, replacement, None).unwrap(),
            rebuilt
        );
        current = shifted;
    }
    for (left, insert, right) in [
        ("e", "\u{301}", "z"),
        ("👩", "\u{200d}", "💻"),
        ("a", "🇨", "🇳"),
        ("ᄒ", "ᅡ", "ᆫ"),
    ] {
        let note = StyledText::from_html(&format!("<b>L</b> {left}{right} <i>R</i>")).unwrap();
        let at = "L ".len() + left.len();
        assert!(note.splice_plain_gap(&(at..at), insert).is_none());
        let general = note.with_typed_text(at..at, insert, None).unwrap();
        assert_eq!(general.text(), format!("L {left}{insert}{right} R"));
        assert_eq!(general.runs().last().unwrap().end, general.text().len());
    }
}

#[test]
fn planned_images_validate_every_occurrence_before_loading_by_asset_identity() {
    for (format, source) in [
        (
            DocumentMarkup::Html,
            r#"<p>Text<img src="maps/north.png" alt="First"><img src="maps/../maps/north.png#pin" alt="Second"><img src="a.png" alt="Third"></p>"#,
        ),
        (
            DocumentMarkup::Markdown,
            "Text ![First](maps/north.png) ![Second](maps/../maps/north.png#pin) ![Third](a.png)",
        ),
    ] {
        for mode in [DocumentImages::Inline, DocumentImages::Blocks] {
            let input = DocumentImport::parse(source, format, mode).unwrap();
            assert_eq!(
                input.images().map(|r| r.alt).collect::<Vec<_>>(),
                ["First", "Second", "Third"]
            );
            let plan = input
                .plan(|r| {
                    assert_eq!(r.placement, mode);
                    r.same_origin_https("https://assets.example/docs/item.html")
                })
                .unwrap();
            assert_eq!(
                plan.keys(),
                [
                    "https://assets.example/docs/maps/north.png",
                    "https://assets.example/docs/a.png"
                ]
            );
            let mut calls = Vec::new();
            let doc = plan
                .document(|key| {
                    calls.push(key.clone());
                    Ok(pixel())
                })
                .unwrap();
            assert_eq!(calls.len(), 2);
            let mut alts = Vec::new();
            for block in doc.blocks() {
                match &block.kind {
                    DocumentBlockKind::Paragraph(text) => {
                        alts.extend(text.inline_images().iter().map(|x| x.image.alt()))
                    }
                    DocumentBlockKind::Image { alt, .. } => alts.push(alt.as_str()),
                }
            }
            assert_eq!(alts, ["First", "Second", "Third"]);
        }
    }
}

#[test]
fn image_preflight_rejects_cross_origin_or_denied_sources_and_preserves_each_size() {
    for name in [
        "//other.example/icon",
        "https://other.example/icon",
        "https://user@assets.example/icon",
        "file:///icon",
        "data:text/plain,hi",
        "http://assets.example/a",
    ] {
        let html = format!("<img src='ok'><img src='{name}'>");
        let result = DocumentImport::parse(&html, DocumentMarkup::Html, DocumentImages::Inline)
            .and_then(|import| {
                import.plan(|image| image.same_origin_https("https://assets.example/items/"))
            })
            .and_then(|plan| {
                plan.styled_text(|_| panic!("load before all resources were accepted"))
            });
        assert!(matches!(result, Err(DocumentError::Image(_))), "{name}");
    }
    let input = DocumentImport::parse(
        "<img src='asset:pin' alt='small' width='16'><img src='asset:pin' alt='large' width='32'>",
        DocumentMarkup::Html,
        DocumentImages::Inline,
    )
    .unwrap();
    let mut sizes = Vec::new();
    let plan = input
        .plan(|r| {
            sizes.push(r.size);
            Ok(7u32)
        })
        .unwrap();
    assert_eq!(sizes, [[Some(16.), None], [Some(32.), None]]);
    let loaded = plan
        .keys()
        .iter()
        .map(|id| (*id, pixel()))
        .collect::<std::collections::HashMap<_, _>>();
    let text = plan
        .styled_text(|key| {
            loaded
                .get(key)
                .cloned()
                .ok_or_else(|| "not available".into())
        })
        .unwrap();
    assert_eq!(
        text.inline_images()
            .iter()
            .map(|x| x.image.width())
            .collect::<Vec<_>>(),
        [16., 32.]
    );
    let plan = DocumentImport::parse(
        "![x](asset)",
        DocumentMarkup::Markdown,
        DocumentImages::Blocks,
    )
    .unwrap()
    .source_keys()
    .unwrap();
    assert!(plan.styled_text(|_| panic!("wrong placement")).is_err());
    assert!(
        DocumentImport::parse(
            "<img src='good'><script>oops</script>",
            DocumentMarkup::Html,
            DocumentImages::Blocks
        )
        .is_err()
    );
}

#[test]
fn image_export_recovers_native_markdown_when_verified_and_escapes_html_keys() {
    let image = pixel();
    let doc = StyledText::from_markdown_with_inline_images(
        "**Day** ![a \\[b\\]](original.png) end",
        |_| Ok(image.clone()),
    )
    .unwrap();
    let native = doc
        .to_markup_with_images(DocumentMarkup::Markdown, |_| Ok("images/map.png".into()))
        .unwrap();
    assert!(
        native.contains("![a \\[b\\]](<images/map.png>)"),
        "{native}"
    );
    assert!(!native.contains("original"));
    assert_eq!(
        StyledText::from_markdown_with_inline_images(&native, |_| Ok(image.clone())).unwrap(),
        doc
    );
    let key = "images/Foo \"Bar\" & <Snow>.png";
    let html = doc
        .to_markup_with_images(DocumentMarkup::Html, |_| Ok(key.into()))
        .unwrap();
    assert!(
        html.contains("&quot;Bar&quot; &amp; &lt;Snow&gt;"),
        "{html}"
    );
    assert_eq!(
        StyledText::from_html_with_inline_images(&html, |k| {
            assert_eq!(k, key);
            Ok(image.clone())
        })
        .unwrap(),
        doc
    );
    for dangerous in [
        "file:///secret",
        "javascript:run()",
        "//other.example/1",
        "../escape",
        "C:\\assets\\x",
        "data:text/html;base64,Cg==",
    ] {
        assert!(
            doc.to_markup_with_images(DocumentMarkup::Html, |_| Ok(dangerous.to_string()))
                .is_err(),
            "{dangerous}"
        );
    }
    assert!(!doc.to_html().contains("src="));
}

#[test]
fn position_and_dimension_overrides_fall_back_to_generated_html_in_markdown() {
    let image = pixel();
    let source = "<p>First <img alt='north' src='m' style='vertical-align:top;width:21px;height:22px'> last</p>";
    let doc = StyledText::from_html_with_inline_images(source, |_| Ok(image.clone())).unwrap();
    let markup = doc
        .to_markup_with_images(DocumentMarkup::Markdown, |_| Ok("asset:map".into()))
        .unwrap();
    assert!(
        markup.contains("<img") && markup.contains("width=\"21\""),
        "{markup}"
    );
    let read =
        StyledText::from_markdown_with_inline_images(&markup, |_| Ok(image.clone())).unwrap();
    assert_eq!(read, doc);
}

#[test]
fn nested_semantic_marks_accept_the_same_declarations_as_spans() {
    for tag in [
        "i", "cite", "del", "sub", "sup", "nobr", "em", "var", "kbd", "tt", "samp", "ins",
        "strike", "dfn",
    ] {
        let markup = format!("<p>north <{tag} style='color:#258b80'>field</{tag}> west</p>");
        let text = StyledText::from_html(&markup).unwrap();
        assert_eq!(text.text(), "north field west");
        assert_eq!(text.runs()[0].style.color, Some(crate::Color(0x258b80ff)));
        assert_eq!(
            StyledText::from_html(&text.to_html()).unwrap(),
            text,
            "{tag}"
        );
    }
}

fn pixel() -> ImageAsset {
    ImageAsset::Loaded(crate::LoadedImage::from_rgba8([1, 1], vec![255, 40, 60, 255]).unwrap())
}

#[test]
fn markdown_and_html_import_preserve_structure_links_emphasis_and_alt_text() {
    let doc=RichDocument::from_markdown_with_images(
        "# 北风\n\n**first** and <u>under</u>\n\n![**红** kite 🙂](kite.png)\n\n[after](#ref) العربية",
        |source| {assert_eq!(source,"kite.png");Ok(pixel())}).unwrap();
    assert!(!doc.can_undo());
    let parts = doc.sections().unwrap();
    let [
        DocumentSection::Text {
            content: before, ..
        },
        DocumentSection::Image { alt, .. },
        DocumentSection::Text { content: after, .. },
    ] = parts.as_slice()
    else {
        panic!("unexpected {parts:?}")
    };
    assert_eq!(before.text(), "北风\nfirst and under");
    assert!(
        before
            .runs()
            .iter()
            .any(|r| r.style.underline && &before.text()[r.start..r.end] == "under")
    );
    assert_eq!(alt, "红 kite 🙂");
    assert_eq!(after.text(), "after العربية");
    assert_eq!(after.links()[0].href, "#ref");
    assert!(doc.styled_text().is_err());
    let html = r##"<!DOCTYPE html><html lang="zh"><head><meta charset="utf-8"><title>Ignored</title></head>
        <body><p>One &amp; <strong>two <em>🙂</em></strong><br>三</p>
        <img src='map.png' alt='北 &amp; 南'>
        <p><a href="#go"><span style="color: #124abc; text-decoration: underline">Link</span></a></p>
        </body></html>"##;
    let doc = RichDocument::from_html_with_images(html, |url| {
        assert_eq!(url, "map.png");
        Ok(pixel())
    })
    .unwrap();
    let parts = doc.sections().unwrap();
    let [
        DocumentSection::Text { content: a, .. },
        DocumentSection::Image { alt, .. },
        DocumentSection::Text { content: b, .. },
    ] = parts.as_slice()
    else {
        panic!("unexpected {parts:?}")
    };
    assert_eq!(a.text(), "One & two 🙂\n三");
    assert!(a.runs().iter().any(|r| r.style.bold && r.style.italic));
    assert_eq!(alt, "北 & 南");
    assert_eq!(b.text(), "Link");
    assert_eq!(b.links()[0].href, "#go");
    assert_eq!(b.runs()[0].style.color, Some(crate::Color(0x124abcff)));
    assert!(b.runs()[0].style.underline);
    let list = StyledText::from_html("<ol start=4><li>first</li><li>second</li></ol>").unwrap();
    assert_eq!(list.text(), "first\nsecond");
    assert_eq!(list.list_marker_at(0), Some(ListMarker::Numbered(4)));
    assert_eq!(list.list_marker_at(6), Some(ListMarker::Numbered(5)));
}

#[test]
fn rejected_markup_never_invokes_the_resolver_or_silently_drops_an_image() {
    for fragment in [
        "<script>alert(1)</script>",
        "<img src='a.png' onerror='bad'>",
        "<a href='javascript:bad'>Click</a>",
        "<style>p{color:red}</style>",
        "<span style='background:url(a)'>x</span>",
        "<i>mismatch</b>",
        "<strong>open",
        "<a href='#url'><img src='a.png'></a>",
    ] {
        let source = format!("<img src='ok.png'>{fragment}");
        let result = RichDocument::from_html_with_images(&source, |_| panic!("unexpected I/O"));
        assert!(result.is_err(), "{fragment}");
    }
    assert!(StyledText::from_html("<img src='x'>").is_err());
    assert!(StyledText::from_markdown("![alt](x)").is_err());
    assert!(
        RichDocument::from_markdown_with_images("![a](bad.png)", |_| Err("missing".into()))
            .is_err()
    );
    assert!(
        RichDocument::from_blocks([DocumentBlockKind::Paragraph(StyledText::from_plain_text(
            "a\nb"
        ))])
        .is_err()
    );
}

#[test]
fn images_split_editable_sections_without_hidden_offsets_or_extra_history() {
    let mut doc = RichDocument::from_styled_text(
        StyledText::from_markdown("[**kite kite**](#bird)").unwrap(),
    )
    .unwrap();
    let original = doc.styled_text().unwrap();
    doc.select_offsets(5, 4).unwrap();
    let id = doc.insert_image_at_selection(pixel(), "A kite").unwrap();
    assert_eq!(doc.blocks().len(), 3);
    let first = doc.blocks()[0].id;
    let last = doc.blocks()[2].id;
    assert_eq!(doc.section_selection().unwrap(), (last, 0, 0));
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), original);
    assert!(!doc.can_undo());
    assert_eq!(doc.selection_offsets().unwrap(), (5, 4));
    assert!(doc.redo());
    assert_eq!(doc.blocks()[1].id, id);
    assert!(doc.set_image_alt(id, "红色风筝").unwrap());
    assert!(!doc.set_image_alt(id, "红色风筝").unwrap());
    let with_image = doc.sections().unwrap();
    assert!(!doc.find_in_sections("kite\nkite", true).unwrap());
    assert!(doc.find_in_sections("kite", false).unwrap());
    assert_eq!(doc.section_selection().unwrap(), (last, 0, 4));
    assert!(doc.find_in_sections("kite", true).unwrap());
    assert_eq!(doc.section_selection().unwrap(), (first, 0, 4));
    assert_eq!(doc.replace_all_in_sections("kite", "红\nkite").unwrap(), 2);
    assert_eq!(doc.blocks()[2].id, id);
    let ids: std::collections::HashSet<_> = doc.blocks().iter().map(|b| b.id).collect();
    assert_eq!(ids.len(), doc.blocks().len());
    assert!(doc.undo());
    assert_eq!(doc.sections().unwrap(), with_image);
    assert!(doc.sync_section(last, "wrong section").is_err());
    doc.select_section(last, 4, 0).unwrap();
    assert!(doc.sync_section(last, "天空").unwrap());
    assert_eq!(doc.blocks()[1].id, id);
    assert_eq!(paragraph(&doc.blocks()[0]).unwrap().text(), "kite");
    assert_eq!(paragraph(&doc.blocks()[2]).unwrap().text(), "天空");
    assert!(doc.undo());
    assert_eq!(doc.sections().unwrap(), with_image);
}

#[test]
fn rich_section_sync_preserves_ids_images_and_same_string_pastes() {
    let part = |text: &str| DocumentBlockKind::Paragraph(StyledText::from_plain_text(text));
    let mut doc = RichDocument::from_blocks([
        part("A"),
        DocumentBlockKind::Image {
            source: pixel(),
            alt: "leaf".into(),
        },
        part("B"),
        part("C"),
    ])
    .unwrap();
    let ids = doc.blocks().iter().map(|b| b.id).collect::<Vec<_>>();
    let rich = StyledText::from_html("<p><b>B</b></p><p>C</p>").unwrap();
    assert!(doc.sync_styled_section(ids[2], &rich).is_err());
    doc.select_section(ids[2], 1, 0).unwrap();
    assert!(doc.sync_styled_section(ids[2], &rich).unwrap());
    assert!(!doc.sync_styled_section(ids[2], &rich).unwrap());
    assert_eq!(doc.blocks().iter().map(|b| b.id).collect::<Vec<_>>(), ids);
    assert!(paragraph(&doc.blocks()[2]).unwrap().runs()[0].style.bold);
    let original = doc.sections().unwrap();
    let after =
        StyledText::from_html("<p><b>B</b></p><table><tr><td>cell</td></tr></table><p>C</p>")
            .unwrap();
    assert!(doc.sync_styled_section(ids[2], &after).unwrap());
    assert_eq!(doc.blocks().last().unwrap().id, ids[3]);
    assert_eq!(doc.blocks()[1].id, ids[1]);
    assert!(doc.undo());
    assert_eq!(doc.sections().unwrap(), original);
    assert!(doc.undo());
    assert!(paragraph(&doc.blocks()[2]).unwrap().runs().is_empty());
    assert_eq!(doc.section_selection().unwrap(), (ids[2], 1, 0));
    assert!(doc.redo());
    assert_eq!(doc.sections().unwrap(), original);
}

#[test]
fn section_offsets_and_search_stay_local_between_adjacent_pictures() {
    let image = || DocumentBlockKind::Image {
        source: pixel(),
        alt: "North".to_owned(),
    };
    let paragraph = |s: &str| DocumentBlockKind::Paragraph(StyledText::from_plain_text(s));
    let mut doc = RichDocument::from_blocks([
        paragraph("North"),
        image(),
        image(),
        paragraph("北"),
        paragraph(""),
        paragraph("👩‍💻 South"),
        image(),
    ])
    .unwrap();
    let first = doc.blocks()[0].id;
    let second = doc.blocks()[3].id;
    let joined = "北\n\n👩‍💻 South";
    for (i, _) in joined.grapheme_indices(true) {
        doc.select_section(second, joined.len(), i).unwrap();
        assert_eq!(doc.section_selection().unwrap(), (second, joined.len(), i));
    }
    let old = doc.selection();
    assert!(doc.select_section(second, 1, 2).is_err());
    assert!(doc.select_section(second, 0, joined.len() + 1).is_err());
    assert!(doc.select_section(doc.blocks()[4].id, 0, 0).is_err());
    assert_eq!(doc.selection(), old);
    doc.select_section(first, 0, 0).unwrap();
    assert!(doc.find_in_sections("北\r\n\r\n👩‍💻", false).unwrap());
    assert_eq!(
        doc.section_selection().unwrap(),
        (second, 0, "北\n\n👩‍💻".len())
    );
    assert!(!doc.find_in_sections("North", false).unwrap());
    assert!(doc.find_in_sections("North", true).unwrap());
    assert_eq!(doc.section_selection().unwrap(), (first, 0, 5));
    assert!(!doc.can_undo());
}

#[test]
fn replacing_a_complete_link_previews_and_commits_its_own_style() {
    let value = StyledText::from_markdown("plain [**blue**](#ink) end").unwrap();
    let preview = value.with_preedit(6..10, "蓝色").unwrap();
    assert_eq!(preview.text(), "plain 蓝色 end");
    assert!(preview.runs()[0].style.bold);
    assert_eq!(preview.links()[0].href, "#ink");
    assert_eq!((preview.links()[0].start, preview.links()[0].end), (6, 12));
    let mut doc = RichDocument::from_styled_text(value.clone()).unwrap();
    doc.select_offsets(10, 6).unwrap();
    doc.replace_selection("蓝色").unwrap();
    assert_eq!(doc.styled_text().unwrap(), preview);
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), value);
}

#[test]
fn marked_text_preserves_inline_style_and_leaves_the_document_untouched() {
    let styled = StyledText::from_markdown("plain [**left**](#target) *يمين* 👩‍💻").unwrap();
    let mut doc = RichDocument::from_styled_text(styled.clone()).unwrap();
    let start = styled.text().find("left").unwrap() + 1;
    let end = start + 2;
    doc.select_offsets(end, start).unwrap();
    let revision = doc.revision();
    let preview = styled.with_preedit(start..end, "输入🙂").unwrap();
    assert!(
        preview
            .runs()
            .iter()
            .any(|r| r.style.bold && &preview.text()[r.start..r.end] == "l输入🙂t")
    );
    assert!(
        preview
            .runs()
            .iter()
            .any(|r| r.style.italic && &preview.text()[r.start..r.end] == "يمين")
    );
    let link = &preview.links()[0];
    assert_eq!(&preview.text()[link.start..link.end], "l输入🙂t");
    assert_eq!(link.href, "#target");
    assert_eq!(doc.revision(), revision);
    assert_eq!(doc.selection_offsets().unwrap(), (end, start));
    assert!(!doc.can_undo());
    assert_eq!(doc.styled_text().unwrap(), styled);
    doc.replace_selection("输入🙂").unwrap();
    assert_eq!(doc.styled_text().unwrap(), preview);
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), styled);
}

#[test]
fn preedit_uses_grapheme_safe_ranges_and_does_not_extend_link_endpoints() {
    let marked = StyledText::from_markdown("[**e**](#accent)👩‍💻").unwrap();
    let joined = marked.with_preedit(1..1, "\u{301}").unwrap();
    assert_eq!(joined.text(), "e\u{301}👩‍💻");
    assert_eq!(joined.runs()[0].end, 3);
    assert_eq!(joined.links()[0].end, 3);
    let after = marked.with_preedit(1..1, "字").unwrap();
    assert_eq!(after.links()[0].end, 1);
    assert_eq!(after.runs()[0].end, 4);
    for range in [2..2, 5..5, 0..usize::MAX] {
        assert!(matches!(
            marked.with_preedit(range, "x"),
            Err(DocumentError::InvalidPosition)
        ));
    }
    let multiline = StyledText::from_parts(
        "x\nAB".to_owned(),
        vec![StyledRun {
            start: 2,
            end: 4,
            style: TextStyle {
                italic: true,
                ..Default::default()
            },
        }],
        vec![],
    )
    .unwrap();
    let second = multiline.with_preedit(2..2, "中").unwrap();
    assert_eq!(second.runs()[0].start, 2);
    assert_eq!(second.runs()[0].end, second.text().len());
    assert!(second.runs()[0].style.italic);
}

#[test]
fn editor_offsets_round_trip_empty_and_unicode_paragraphs() {
    let mut doc = RichDocument::from_text("🌻\r\n\r\n北e\u{301}👩‍💻\n");
    let text = doc.plain_text().unwrap();
    assert_eq!(text, "🌻\n\n北e\u{301}👩‍💻\n");
    for offset in 0..=text.len() {
        let expected =
            offset == text.len() || text.grapheme_indices(true).any(|(i, _)| i == offset);
        let pos = doc.position_at(offset);
        assert_eq!(pos.is_ok(), expected, "{offset}");
        if let Ok(position) = pos {
            assert_eq!(doc.offset_of(position).unwrap(), offset);
        }
    }
    let original = doc.selection();
    assert!(doc.select_offsets(0, 1).is_err());
    assert!(doc.select_offsets(usize::MAX, 0).is_err());
    assert_eq!(doc.selection(), original);
    doc.select_offsets(text.len(), 0).unwrap();
    assert_eq!(doc.selection_offsets().unwrap(), (text.len(), 0));
    assert!(!doc.sync_text("🌻\r\n\r\n北e\u{301}👩‍💻\n").unwrap());
    assert!(!doc.can_undo());
}

#[test]
fn formatting_preserves_links_gaps_and_other_marks_across_paragraphs() {
    let initial = StyledText::from_parts(
        "abc\ndef",
        vec![StyledRun {
            start: 1,
            end: 6,
            style: TextStyle {
                italic: true,
                ..Default::default()
            },
        }],
        vec![StyledLink {
            start: 1,
            end: 6,
            href: "place".into(),
        }],
    )
    .unwrap();
    let mut doc = RichDocument::from_styled_text(initial).unwrap();
    let before = doc.styled_text().unwrap();
    assert_eq!(before.links().len(), 2);
    assert_eq!(before.links()[1].start, 4);
    doc.select_offsets(6, 0).unwrap();
    doc.toggle_mark(DocumentMark::Bold).unwrap();
    let marked = doc.styled_text().unwrap();
    assert_eq!(marked.links(), before.links());
    assert_eq!(marked.runs().len(), 3);
    assert!(marked.runs().iter().all(|run| run.style.bold));
    assert!(!marked.runs()[0].style.italic);
    assert!(marked.runs()[1].style.italic);
    doc.toggle_mark(DocumentMark::Bold).unwrap();
    assert_eq!(doc.styled_text().unwrap(), before);
    assert!(doc.undo());
    assert_eq!(doc.selection_offsets().unwrap(), (6, 0));
    assert_eq!(doc.styled_text().unwrap(), marked);
    doc.select_offsets(2, 2).unwrap();
    doc.toggle_mark(DocumentMark::Italic).unwrap();
    assert!(doc.can_redo());
    assert!(doc.redo());
    assert_eq!(doc.styled_text().unwrap(), before);
}

#[test]
fn sync_preserves_neighbors_and_uses_the_selection_for_ambiguous_edits() {
    let mut doc = RichDocument::from_text("before\naaa\nafter");
    let id = doc.blocks()[2].id;
    doc.select_offsets(7, 8).unwrap();
    doc.toggle_mark(DocumentMark::Underline).unwrap();
    assert!(doc.sync_text("before\naa\nafter").unwrap());
    assert!(doc.styled_text().unwrap().runs().is_empty());
    assert_eq!(doc.blocks()[2].id, id);
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap().runs()[0].start, 7);
    assert!(doc.sync_text("before\naaa\n北风\nafter").unwrap());
    assert_eq!(doc.blocks()[3].id, id);
    assert!(!doc.can_redo());
    assert_eq!(doc.styled_text().unwrap().runs()[0].start, 7);
}

#[test]
fn search_and_replace_are_grapheme_safe_and_one_history_entry() {
    let mut doc = RichDocument::from_text("e\u{301} e 👩‍💻\nkit\nkit");
    assert!(!doc.find_next("👩", true).unwrap());
    assert!(doc.find_next("e", false).unwrap());
    assert_eq!(doc.selection_offsets().unwrap(), (4, 5));
    assert!(!doc.find_next("e", false).unwrap());
    assert!(doc.find_next("e", true).unwrap());
    let selected = doc.selection();
    assert_eq!(doc.replace_all("kit", "kite\nline").unwrap(), 2);
    assert_eq!(
        doc.plain_text().unwrap(),
        "e\u{301} e 👩‍💻\nkite\nline\nkite\nline"
    );
    assert!(doc.undo());
    assert_eq!(doc.selection(), selected);
    assert!(!doc.can_undo());
    assert_eq!(doc.replace_all("", "x").unwrap(), 0);
    assert!(doc.can_redo());
    assert_eq!(doc.replace_all("e", "").unwrap(), 1);
    assert!(!doc.can_redo());
    assert_eq!(doc.plain_text().unwrap(), "e\u{301}  👩‍💻\nkit\nkit");
}

#[test]
fn replace_all_keeps_untouched_blocks_and_matches_plain_replacement() {
    for source in [
        "",
        "\n",
        "\n\n",
        "ab\ncd\n",
        "a\nb\na\nb",
        "banana",
        "abba\nba",
        "a\n\nb\ncc",
    ] {
        for needle in ["a", "b", "ab", "\n", "\nb", "b\n", "a\nb", "\n\n", "ana"] {
            for replacement in ["", "xy", "a", "\n", "\n\n", "ab\nx", "北风"] {
                let mut doc = RichDocument::from_text(source);
                doc.replace_all(needle, replacement).unwrap();
                assert_eq!(
                    doc.plain_text().unwrap(),
                    source.replace(needle, replacement),
                    "{source:?} {needle:?} {replacement:?}"
                );
                let ids: std::collections::HashSet<_> = doc.blocks().iter().map(|b| b.id).collect();
                assert_eq!(ids.len(), doc.blocks().len());
                assert!(doc.selection_offsets().is_ok());
            }
        }
    }
}

#[test]
fn color_formatting_round_trips_mixed_marks_links_and_reverse_unicode_selections() {
    use SelectionAttribute::{Empty, Mixed, Uniform};
    let text =
        StyledText::from_markdown("**北风** [kite](https://example.org)\n\n*👩‍🚀* tail").unwrap();
    let mut doc = RichDocument::from_styled_text(text).unwrap();
    let before = doc.styled_text().unwrap();
    let end = before.text().find(" tail").unwrap();
    let start = "北".len();
    let ink = crate::Color(0x2060cfff);
    assert_eq!(doc.selection_color().unwrap(), Empty);
    doc.select_offsets(end, start).unwrap();
    assert_eq!(doc.selection_color().unwrap(), Uniform(None));
    assert_eq!(doc.selection_mark(DocumentMark::Bold).unwrap(), Mixed);
    doc.set_text_color(Some(ink)).unwrap();
    assert_eq!(doc.selection_color().unwrap(), Uniform(Some(ink)));
    let colored = doc.styled_text().unwrap();
    assert_eq!(before.links(), colored.links());
    assert_eq!(before.text(), colored.text());
    doc.set_text_color(Some(ink)).unwrap();
    assert!(doc.undo());
    assert!(!doc.can_undo());
    assert_eq!(doc.styled_text().unwrap(), before);
    assert_eq!(doc.selection_offsets().unwrap(), (end, start));
    assert!(doc.redo());
    doc.select_offsets(0, end).unwrap();
    assert_eq!(doc.selection_color().unwrap(), Mixed);
    doc.set_text_color(None).unwrap();
    assert_eq!(doc.styled_text().unwrap(), before);
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), colored);
    doc.select_offsets(start, start).unwrap();
    doc.set_text_color(Some(ink)).unwrap();
    assert!(doc.can_redo());
}

#[test]
fn formatted_fragment_crosses_paragraphs_and_restores_backward_selection() {
    let source =
        StyledText::from_html(r##"<b>North</b> <a href="#old">old</a><br>tail <i>南</i>"##)
            .unwrap();
    let mut doc = RichDocument::from_styled_text(source.clone()).unwrap();
    let a = source.text().find(" 南").unwrap();
    let b = source.text().find("old").unwrap();
    doc.select_offsets(a, b).unwrap();
    let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
    let fragment = StyledText::from_html(r##"<a href="#new"><u>新</u></a><br><s>👩‍💻</s>"##).unwrap();
    doc.replace_selection_with_styled_text(&fragment).unwrap();
    let updated = doc.styled_text().unwrap();
    assert_eq!(updated.text(), "North 新\n👩‍💻 南");
    assert_eq!(updated.links().len(), 1);
    assert_eq!(updated.links()[0].href, "#new");
    assert_eq!(updated.runs().len(), 4);
    assert_eq!(doc.blocks().iter().map(|x| x.id).collect::<Vec<_>>(), ids);
    let end = b + fragment.text().len();
    assert_eq!(doc.selection_offsets().unwrap(), (end, end));
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), source);
    assert_eq!(doc.selection_offsets().unwrap(), (a, b));
    assert!(!doc.can_undo());
    assert!(doc.redo());
    assert_eq!(doc.styled_text().unwrap(), updated);
}

#[test]
fn formatted_splices_preserve_exact_ranges_for_repeated_text_and_graphemes() {
    let source = StyledText::from_html(r##"<b>a</b><a href="#old">a</a>a"##).unwrap();
    let italic = StyledText::from_html("<i>a</i>").unwrap();
    let new = source.with_fragment(1..2, &italic).unwrap();
    assert_eq!(new.text(), "aaa");
    assert!(new.links().is_empty());
    assert_eq!(new.runs()[1].start, 1);
    assert!(new.runs()[1].style.italic);
    let mut doc = RichDocument::from_styled_text(source.clone()).unwrap();
    doc.select_offsets(2, 1).unwrap();
    doc.replace_selection_with_styled_text(&italic).unwrap();
    assert_eq!(doc.styled_text().unwrap(), new);
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), source);
    assert_eq!(doc.selection_offsets().unwrap(), (2, 1));
    let joined = source
        .with_fragment(1..1, &StyledText::from_plain_text("\u{301}"))
        .unwrap();
    assert_eq!(joined.runs()[0].end, 3);
    assert_eq!(joined.links()[0].start, 3);
    assert!(joined.with_fragment(1..3, &italic).is_err());
    let crlf = StyledText::from_runs(
        "x\r\ny\rz",
        vec![StyledRun {
            start: 3,
            end: 6,
            style: TextStyle {
                italic: true,
                ..Default::default()
            },
        }],
    )
    .unwrap();
    let normalized = crlf.normalized_lines().unwrap();
    assert_eq!(normalized.text(), "x\ny\nz");
    assert_eq!(normalized.runs()[0].start, 2);
}

#[test]
fn formatted_mixed_range_toggles_skip_line_breaks_and_keep_link_targets() {
    use RichTextFormat::*;
    let source =
        StyledText::from_html(r##"<a href="#stay"><b>北</b><i>风</i></a><br>南"##).unwrap();
    let all = 0..source.text().len();
    let bold = source
        .with_format(all.clone(), Toggle(DocumentMark::Bold))
        .unwrap();
    assert_eq!(bold.links(), source.links());
    assert!(
        bold.runs()
            .iter()
            .all(|run| run.style.bold && !bold.text()[run.start..run.end].contains('\n'))
    );
    let off = bold
        .with_format(all.clone(), Toggle(DocumentMark::Bold))
        .unwrap();
    assert_eq!(off.runs().len(), 2);
    assert!(
        off.runs()
            .iter()
            .all(|run| !run.style.bold && run.style.underline)
    );
    assert_eq!(off.runs()[0].start..off.runs()[0].end, 0..3);
    assert!(!off.runs()[0].style.italic);
    assert_eq!(off.runs()[1].start..off.runs()[1].end, 3..6);
    assert!(off.runs()[1].style.italic);
    let cleared = off.with_format(all, Clear).unwrap();
    assert!(cleared.runs().is_empty());
    assert_eq!(cleared.links(), source.links());
    assert!(source.with_format(1..3, Clear).is_err());
}

#[test]
fn formatted_clipboard_pairs_are_bounded_and_never_replace_plain_text_with_unrelated_html() {
    let source = StyledText::from_html(
        r##"<a href="#safe"><strong>北</strong><em>风</em></a><br><u>👩‍💻</u>"##,
    )
    .unwrap();
    let html = format!(
        "Version:1.0\r\n<html><!--StartFragment-->{}<!--EndFragment--></html>",
        source.to_html()
    );
    assert_eq!(
        StyledText::from_clipboard_html("北风\r\n👩‍💻", &html),
        Some(source)
    );
    let qt = "<span style=\"font-weight:700; color:#123456;\">Test</span>";
    let formatted = StyledText::from_clipboard_html("Test", qt).unwrap();
    assert_eq!(
        formatted.runs()[0].style.color,
        Some(crate::Color(0x123456ff))
    );
    assert!(formatted.runs()[0].style.bold);
    for bad in [
        "<b>other</b>",
        "<b>Test",
        "<script>Test</script>",
        "Test<img src='https://example.org/p.png'>",
        "<a href='javascript:alert(1)'>Test</a>",
        "<a href='private/local'>Test</a>",
        "<a href='https://user@example.org/'>Test</a>",
        "<span style='display:none'>Test</span>",
        "<i onclick='alert(1)'>Test</i>",
        "<!--StartFragment-->Test",
    ] {
        assert!(
            StyledText::from_clipboard_html("Test", bad).is_none(),
            "{bad}"
        );
    }
    assert!(
        StyledText::from_clipboard_html("Test", &format!("Test<!--{}-->", "a".repeat(1024 * 1024)))
            .is_none()
    );
    assert!(
        StyledText::from_clipboard_html(
            "Test",
            &format!("{}Test{}", "<b>".repeat(150), "</b>".repeat(150))
        )
        .is_none()
    );
}

#[test]
fn formatted_clipboard_recognizes_inline_spans_across_fragment_boundaries() {
    let split = r##"<a href="#url"><b>North</b></a><a href="#url"> and </a><a href="#url"><i>South</i></a>"##;
    let fragment = StyledText::from_clipboard_html("North and South", split).unwrap();
    let inserted = StyledText::default()
        .with_fragment(0..0, &fragment)
        .unwrap();
    assert_eq!(inserted.links().len(), 1);
    assert_eq!(inserted.links()[0].end, inserted.text().len());
    let body = concat!(
        "<html><body><p><!--StartFragment-->",
        "<span style=\"font-family:'monospace';\">  code  </span></p>\n",
        "<p style=\"margin-top:12px; -qt-block-indent:0; text-indent:0px;\">",
        "<span style=\"font-weight:700;\">中文</span><!--EndFragment--></p></body></html>"
    );
    let plain = "  code  \r\n中文";
    let value = StyledText::from_clipboard_html(plain, body).unwrap();
    assert_eq!(value.text(), "  code  \n中文");
    assert_eq!(value.runs().len(), 2);
    assert!(value.runs()[0].style.monospace && value.runs()[1].style.bold);
    for invalid in [
        body.replace("margin-top:12px", "background:url(https://example.test/p)"),
        body.replace("margin-top:12px", "margin-top:bad"),
        body.replace("<p style", "<p onclick='bad' style"),
        body.replace("</p>\n", "</p>hidden"),
        body.replace("</p>\n", "</p></p>"),
    ] {
        assert!(StyledText::from_clipboard_html(plain, &invalid).is_none());
    }
    assert!(StyledText::from_html("A</p><p>B").is_err());
    assert!(StyledText::from_clipboard_html("trailing", "trailing</p>").is_none());
}

#[test]
fn formatted_style_changes_share_storage_and_keep_adjacent_link_identities() {
    let source = StyledText::from_parts(
        "abcdef",
        vec![StyledRun {
            start: 1,
            end: 5,
            style: TextStyle {
                bold: true,
                ..Default::default()
            },
        }],
        vec![
            StyledLink {
                start: 0,
                end: 3,
                href: "#url".into(),
            },
            StyledLink {
                start: 3,
                end: 6,
                href: "#url".into(),
            },
        ],
    )
    .unwrap();
    for start in 0..=6 {
        for end in start..=6 {
            let marked = source
                .with_format(start..end, RichTextFormat::Toggle(DocumentMark::Italic))
                .unwrap();
            assert_eq!(marked.links().len(), 2);
            assert!(
                std::ptr::eq(marked.text(), source.text())
                    && std::ptr::eq(marked.links(), source.links())
            );
            for (range, style, _) in marked.spans(0..6) {
                for i in range {
                    assert_eq!(style.bold, (1..5).contains(&i));
                    assert_eq!(style.italic, (start..end).contains(&i));
                }
            }
            let cleared = marked
                .with_format(start..end, RichTextFormat::Toggle(DocumentMark::Italic))
                .unwrap();
            assert_eq!(cleared, source);
        }
    }
    let mut document = RichDocument::from_styled_text(source).unwrap();
    let before = document.styled_text().unwrap();
    document.select_offsets(1, 5).unwrap();
    document.toggle_mark(DocumentMark::Italic).unwrap();
    assert_eq!(document.styled_text().unwrap().links(), before.links());
}

#[test]
fn formatted_crlf_rebases_one_link_over_multiple_lines_without_splitting_it() {
    let input = "朝\r\n昼\r夜";
    let value = StyledText::from_parts(
        input,
        vec![],
        vec![StyledLink {
            start: 0,
            end: input.len(),
            href: "#day".into(),
        }],
    )
    .unwrap();
    let normalized = value.normalized_lines().unwrap();
    assert_eq!(normalized.text(), "朝\n昼\n夜");
    assert_eq!(normalized.links().len(), 1);
    assert_eq!(normalized.links()[0].end, normalized.text().len());
}

#[test]
fn formatted_plain_paste_uses_left_affinity_and_protects_link_endpoints() {
    let document =
        StyledText::from_html(r##"<a href="#north"><b>North</b></a><br><i>South</i>"##).unwrap();
    for range in [0..0, 0..5, 0..11, 6..6, 6..11] {
        let index = range.start;
        let result = document.with_plain_paste(range, "X", None).unwrap();
        let (_, style, link) = result.spans(index..index + 1).next().unwrap();
        assert_eq!(style, TextStyle::default());
        assert!(link.is_none());
    }
    let inner = document.with_plain_paste(1..4, "X", None).unwrap();
    assert_eq!(inner.text(), "NXh\nSouth");
    assert_eq!(inner.links()[0].end, 3);
    assert!(inner.runs()[0].style.bold);
    let edge = document.with_plain_paste(5..5, "X", None).unwrap();
    assert_eq!(edge.links()[0].end, 5);
    assert_eq!(edge.runs()[0].end, 6);
    let typing = TextStyle {
        underline: true,
        ..Default::default()
    };
    let pending = document
        .with_plain_paste(0..0, "X", Some(typing.clone()))
        .unwrap();
    assert_eq!(pending.runs()[0].style, typing);
}

#[test]
fn formatted_background_is_independent_from_foreground_and_undo() {
    let source=StyledText::from_html(r##"<span style="color:#012345;background-color:#fff09a"><b>北</b>风</span><br><a href="#n">南</a>"##).unwrap();
    let highlight = crate::Color(0xfff09aff);
    assert!(source.has_highlights());
    assert_eq!(source.runs()[0].style.background, Some(highlight));
    let html = source.to_html();
    assert_eq!(
        StyledText::from_clipboard_html(source.text(), &html),
        Some(source.clone())
    );
    let mut doc = RichDocument::from_styled_text(source.clone()).unwrap();
    doc.select_offsets(source.text().len(), 0).unwrap();
    assert_eq!(
        doc.selection_background().unwrap(),
        SelectionAttribute::Mixed
    );
    doc.set_text_background(Some(highlight)).unwrap();
    assert_eq!(
        doc.selection_background().unwrap(),
        SelectionAttribute::Uniform(Some(highlight))
    );
    assert_eq!(doc.styled_text().unwrap().links(), source.links());
    doc.set_text_background(None).unwrap();
    let cleared = doc.styled_text().unwrap();
    assert!(!cleared.has_highlights());
    assert_eq!(
        cleared.runs()[0].style.color,
        Some(crate::Color(0x012345ff))
    );
    assert!(cleared.runs()[0].style.bold);
    assert!(doc.undo() && doc.undo());
    assert_eq!(doc.styled_text().unwrap(), source);
    assert_eq!(doc.selection_offsets().unwrap(), (source.text().len(), 0));
    assert!(
        StyledText::from_html("<span style='background-color:url(http://example.org)'>x</span>")
            .is_err()
    );
}

#[test]
fn typography_html_css_and_clipboard_round_trip_with_one_continuous_link() {
    use crate::TextBaseline::*;
    let html = r##"<span style="font-family:'Noto Sans CJK SC';font-size:18pt;color:#193355;background-color:#ffefe0"><a href="#source"><b>北</b>H<sub>2</sub>O · km<sup>2</sup></a></span>"##;
    let value = StyledText::from_html(html).unwrap();
    assert_eq!(value.text(), "北H2O · km2");
    let single = |byte: usize| value.spans(byte..value.text().len()).next().unwrap().1;
    assert_eq!(value.links().len(), 1);
    assert!(single(0).bold);
    let first = value.text().find('2').unwrap();
    assert_eq!(single(first).baseline, Subscript);
    assert_eq!(single(first + 1).baseline, Normal);
    assert_eq!(single(value.text().len() - 1).baseline, Superscript);
    for run in value.runs() {
        assert_eq!(run.style.font_size.unwrap().pixels(), 24.);
        assert_eq!(
            run.style.font_family.as_ref().unwrap().as_str(),
            "Noto Sans CJK SC"
        );
    }
    let out = value.to_html();
    assert!(
        out.contains("font-size:24px") && out.contains("font-family:'Noto Sans CJK SC'"),
        "{out}"
    );
    assert_eq!(StyledText::from_html(&out).unwrap(), value);
    assert_eq!(
        StyledText::from_clipboard_html(value.text(), &out),
        Some(value.clone())
    );
    let css=StyledText::from_html("<span style=\"font-size:13.5px;vertical-align:super\">X<span style='vertical-align:baseline'>Y</span>Z</span>").unwrap();
    assert_eq!(css.runs()[0].style.font_size.unwrap().pixels(), 13.5);
    assert_eq!(css.runs()[1].style.baseline, Normal);
    assert_eq!(css.runs()[2].style.baseline, Superscript);
    assert_eq!(StyledText::from_html(&css.to_html()).unwrap(), css);
}

#[test]
fn typography_strict_font_inputs_do_not_resolve_resources_or_keep_partial_styles() {
    for css in [
        "font-size:0px",
        "font-size:513px",
        "font-size:-2pt",
        "font-size:1001%",
        "font-size:-1em",
        "font-size:NaNpx",
        "font-size:infpt",
        "font-size:calc(4px)",
        "font-family:",
        "font-family:url(foo)",
        "font-family:../x",
        "font-family:Arial, ../serif",
        "font-family:'missing",
        "vertical-align:middle",
        "vertical-align:-2px",
    ] {
        let html = format!("<span style=\"color:#ffeedd;{css}\">X</span>");
        assert!(StyledText::from_html(&html).is_err(), "{html}");
        assert!(StyledText::from_clipboard_html("X", &html).is_none());
        let preview = StyledText::html_or_plain(&html);
        if css.starts_with("vertical-align:") {
            assert_eq!(preview.text(), "X");
            assert_eq!(
                preview.runs()[0].style.color,
                Some(crate::Color(0xffeeddff))
            );
            assert_eq!(
                preview.runs()[0].style.baseline,
                crate::TextBaseline::Normal
            );
        } else {
            assert_eq!(preview.text(), html);
        }
    }
    let long = "a".repeat(257);
    assert!(FontFamilyName::new(&long).is_none());
    assert_eq!(
        FontFamilyName::new(" 思源宋体 ").unwrap().as_str(),
        "思源宋体"
    );
    assert_eq!(
        FontFamilyName::new("Arial").unwrap(),
        FontFamilyName::from_compiled("Arial")
    );
    for n in [1., 12.25, 16.875, 512.] {
        let size = InlineFontSize::from_pixels(n).unwrap();
        assert_eq!(InlineFontSize::from_units(size.units()), Some(size));
        assert_eq!(f64::from(size.pixels()), n);
    }
    for n in [f64::NAN, f64::INFINITY, -1., 512.1] {
        assert!(InlineFontSize::from_pixels(n).is_none());
    }
}

#[test]
fn typography_document_and_preedit_preserve_directed_selection_links_and_typing() {
    use TextBaseline::*;
    let original = StyledText::from_html(r##"<a href="#x">北风</a><br><i>H</i>2O"##).unwrap();
    let mut doc = RichDocument::from_styled_text(original.clone()).unwrap();
    let end = original.text().len();
    doc.select_offsets(end, 0).unwrap();
    let family = FontFamilyName::new("serif").unwrap();
    let size = InlineFontSize::from_pixels(28.).unwrap();
    doc.set_font_family(Some(family.clone())).unwrap();
    doc.set_font_size(Some(size)).unwrap();
    doc.set_baseline(Superscript).unwrap();
    assert_eq!(
        doc.selection_font_family().unwrap(),
        SelectionAttribute::Uniform(Some(family.clone()))
    );
    assert_eq!(
        doc.selection_font_size().unwrap(),
        SelectionAttribute::Uniform(Some(size))
    );
    assert_eq!(
        doc.selection_baseline().unwrap(),
        SelectionAttribute::Uniform(Superscript)
    );
    let value = doc.styled_text().unwrap();
    assert_eq!(value.links(), original.links());
    let marked = value.with_preedit(0..3, "be\u{301}i").unwrap();
    assert_eq!(marked.runs()[0].style.font_family.as_ref(), Some(&family));
    assert_eq!(marked.runs()[0].style.font_size, Some(size));
    assert_eq!(doc.styled_text().unwrap(), value);
    assert!(doc.undo() && doc.undo() && doc.undo());
    assert_eq!(doc.styled_text().unwrap(), original);
    assert_eq!(doc.selection_offsets().unwrap(), (end, 0));
    assert!(doc.redo() && doc.redo() && doc.redo());
    let swap = value
        .with_format(0..end, RichTextFormat::ToggleBaseline(Subscript))
        .unwrap();
    assert!(swap.runs().iter().all(|r| r.style.baseline == Subscript));
    let mixed = swap
        .with_format(0..3, RichTextFormat::ToggleBaseline(Superscript))
        .unwrap();
    let uniform = mixed
        .with_format(0..end, RichTextFormat::ToggleBaseline(Subscript))
        .unwrap();
    assert_eq!(uniform, swap);
    let restored = uniform
        .with_format(0..end, RichTextFormat::ToggleBaseline(Subscript))
        .unwrap();
    assert!(restored.runs().iter().all(|r| r.style.baseline == Normal));
    assert_eq!(restored.links(), original.links());
}

#[test]
fn paragraph_formats_round_trip_headings_empty_lines_and_links_without_changing_text() {
    use crate::TextHorizontalAlignment::*;
    let html = r##"<h2 align="right">北<span style="font-size:18px">风</span></h2><p style="-qt-paragraph-type:empty"></p><p style="text-align:center"><a href="#map">South</a></p>"##;
    let value = StyledText::from_html(html).unwrap();
    assert_eq!(value.text(), "北风\n\nSouth");
    assert_eq!(value.paragraphs().len(), 3);
    let paragraph = ParagraphStyle {
        space_before: ParagraphSpace::from_pixels(12.).unwrap(),
        space_after: ParagraphSpace::from_pixels(12.).unwrap(),
        ..Default::default()
    };
    assert_eq!(
        value.paragraph_style_at(0),
        ParagraphStyle {
            alignment: Some(Right),
            heading: Some(HeadingLevel::H2),
            space_before: ParagraphSpace::from_pixels(16.).unwrap(),
            ..paragraph
        }
    );
    assert_eq!(value.paragraph_style_at(7), paragraph);
    assert_eq!(value.paragraph_style_at(8).alignment, Some(Center));
    let shown = value.resolve_headings(16.);
    assert_eq!(shown.text(), value.text());
    assert_eq!(shown.links(), value.links());
    assert_eq!(shown.runs()[0].style.font_size.unwrap().pixels(), 24.);
    assert!(shown.runs()[0].style.bold);
    assert_eq!(shown.runs()[1].style.font_size.unwrap().pixels(), 18.);
    assert_eq!(value.runs().len(), 2);
    assert_eq!(value.runs()[1].start..value.runs()[1].end, 8..13);
    assert!(value.runs()[1].style.underline);
    assert!(value.runs()[1].style.font_size.is_none());
    let encoded = value.to_html();
    assert_eq!(StyledText::from_html(&encoded).unwrap(), value, "{encoded}");
    assert_eq!(
        StyledText::from_clipboard_html(value.text(), &encoded),
        Some(value.clone())
    );
    let clipped = value.clipped(3..10);
    assert_eq!(clipped.text(), "风\n\nSo");
    assert_eq!(
        clipped.paragraph_style_at(0).heading,
        Some(HeadingLevel::H2)
    );
    assert_eq!(clipped.paragraph_style_at(5).alignment, Some(Center));
    assert_eq!(
        StyledText::from_html(&value.html_fragment(3..10).unwrap()).unwrap(),
        clipped
    );
    let mut doc = RichDocument::from_styled_text(value.clone()).unwrap();
    doc.select_offsets(8, 0).unwrap();
    doc.format_paragraphs(ParagraphFormat::Alignment(Some(Left)))
        .unwrap();
    let edited = doc.styled_text().unwrap();
    assert_eq!(edited.paragraph_style_at(0).alignment, Some(Left));
    assert_eq!(edited.paragraph_style_at(7).alignment, Some(Left));
    assert_eq!(edited.paragraph_style_at(8).alignment, Some(Center));
    assert_eq!(edited.links(), value.links());
    assert!(doc.undo());
    assert_eq!(doc.selection_offsets().unwrap(), (8, 0));
    assert_eq!(doc.styled_text().unwrap(), value);
    assert!(doc.redo());
    assert_eq!(doc.styled_text().unwrap(), edited);
}

#[test]
fn paragraph_splice_rules_agree_for_flat_and_block_documents() {
    use crate::TextHorizontalAlignment::*;
    let input = StyledText::from_plain_text("First\nNext")
        .with_paragraph_format(1..1, ParagraphFormat::Heading(Some(HeadingLevel::H1)))
        .unwrap()
        .with_paragraph_format(0..5, ParagraphFormat::Alignment(Some(Center)))
        .unwrap()
        .with_paragraph_format(6..6, ParagraphFormat::Alignment(Some(Right)))
        .unwrap();
    let first = input.paragraph_style_at(0);
    let second = input.paragraph_style_at(6);
    for (range, inserted) in [
        (0..0, "Title\n"),
        (5..5, "\n"),
        (2..2, "\n"),
        (1..4, "A"),
        (0..6, ""),
        (5..6, ""),
        (0..10, "new"),
        (6..10, "end"),
        (10..10, "\n"),
    ] {
        let flat = input
            .with_typed_text(range.clone(), inserted, None)
            .unwrap();
        let mut doc = RichDocument::from_styled_text(input.clone()).unwrap();
        doc.select_offsets(range.end, range.start).unwrap();
        doc.replace_selection(inserted).unwrap();
        assert_eq!(doc.styled_text().unwrap(), flat, "{range:?} {inserted:?}");
        assert!(doc.undo());
        assert_eq!(doc.styled_text().unwrap(), input);
    }
    let split = input.with_typed_text(5..5, "\n", None).unwrap();
    assert_eq!(split.paragraph_style_at(0), first);
    assert_eq!(
        split.paragraph_style_at(6),
        ParagraphStyle {
            list: None,
            alignment: Some(Center),
            heading: None,
            ..Default::default()
        }
    );
    assert_eq!(split.paragraph_style_at(7), second);
    let removed = input.with_typed_text(0..6, "", None).unwrap();
    assert_eq!(removed.paragraph_style_at(0), second);
    let merged = input.with_typed_text(5..6, "", None).unwrap();
    assert_eq!(merged.paragraph_style_at(0), first);
    let fragment = StyledText::from_plain_text("a\nb\n")
        .with_paragraph_format(0..3, ParagraphFormat::Heading(Some(HeadingLevel::H3)))
        .unwrap();
    let pasted = input.with_fragment(6..6, &fragment).unwrap();
    assert_eq!(pasted.paragraph_style_at(6).heading, Some(HeadingLevel::H3));
    assert_eq!(pasted.paragraph_style_at(10), second);
    let mut doc = RichDocument::from_styled_text(input.clone()).unwrap();
    doc.select_offsets(6, 6).unwrap();
    doc.replace_selection_with_styled_text(&fragment).unwrap();
    assert_eq!(doc.styled_text().unwrap(), pasted);
}

#[test]
fn paragraph_validation_preserves_crlf_and_empty_paragraphs() {
    let text = StyledText::from_plain_text("X\r\n\r\n中\n");
    let style = ParagraphStyle {
        list: None,
        alignment: Some(crate::TextHorizontalAlignment::Right),
        heading: None,
        ..Default::default()
    };
    let record = |start, end| StyledParagraph { start, end, style };
    for bad in [
        vec![record(1, 1)],
        vec![record(0, 2)],
        vec![record(2, 3)],
        vec![record(0, 1), record(0, 1)],
        vec![record(0, 1), record(5, 7)],
        vec![record(5, 8), record(3, 3)],
        vec![record(0, 9999)],
    ] {
        assert!(text.with_paragraphs(bad).is_err());
    }
    let rich = text
        .with_paragraphs(vec![record(0, 1), record(3, 3), record(5, 8), record(9, 9)])
        .unwrap();
    let normalized = rich.normalized_lines().unwrap();
    assert_eq!(normalized.text(), "X\n\n中\n");
    assert_eq!(
        normalized.paragraphs(),
        &[record(0, 1), record(2, 2), record(3, 6), record(7, 7)]
    );
    assert_eq!(
        StyledText::from_html(&normalized.to_html()).unwrap(),
        normalized
    );
    let empty = StyledText::default()
        .with_paragraph_format(0..0, ParagraphFormat::Alignment(style.alignment))
        .unwrap();
    assert_eq!(empty.paragraph_style_at(0), style);
    assert_eq!(
        empty
            .with_typed_text(0..0, "A", None)
            .unwrap()
            .paragraph_style_at(0),
        style
    );
}

#[test]
fn paragraph_spacing_imports_checked_margins_and_preserves_compact_blocks() {
    for px in [-0.001, 513., f64::NAN, f64::INFINITY] {
        assert!(ParagraphSpace::from_pixels(px).is_none());
    }
    let source = r#"<p style="margin-top:23px;margin-bottom:12pt">First</p><p style="margin-top:15px;margin-bottom:12.5px">More</p><p style="margin-top:0">End</p>"#;
    let value = StyledText::from_html(source).unwrap();
    assert_eq!(value.text(), "First\nMore\nEnd");
    for (at, gap) in [(0, 0.), (3, 0.), (6, 16.), (11, 12.5), (99, 0.)] {
        assert_eq!(value.paragraph_gap_before(at), gap);
    }
    assert_eq!(StyledText::from_html(&value.to_html()).unwrap(), value);
    let fragment = "<p style='margin-bottom:12px;'><!--StartFragment-->First</p>\n<p style='margin-top:12px'>Second<!--EndFragment--></p>";
    let pasted = StyledText::from_clipboard_html("First\r\nSecond", fragment).unwrap();
    assert_eq!(pasted.paragraph_gap_before(6), 12.);
    assert_eq!(pasted.to_html().matches("<p ").count(), 2);
    assert_eq!(StyledText::from_html(&pasted.to_html()).unwrap(), pasted);
    let mut doc = RichDocument::from_styled_text(value.clone()).unwrap();
    doc.select_offsets(11, 0).unwrap();
    let change = ParagraphFormat::SpaceBefore(ParagraphSpace::from_pixels(24.).unwrap());
    doc.format_paragraphs(change).unwrap();
    let flat = value.with_paragraph_format(0..11, change).unwrap();
    assert_eq!(doc.styled_text().unwrap(), flat);
    assert_eq!(flat.paragraph_gap_before(6), 24.);
    assert_eq!(flat.paragraph_gap_before(11), 12.5);
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), value);
    for bad in [
        "auto",
        "-1px",
        "calc(2px)",
        "513px",
        "NaNpx",
        "12%",
        "infpt",
    ] {
        assert!(StyledText::from_html(&source.replace("23px", bad)).is_err());
        assert!(
            StyledText::from_clipboard_html("First\nSecond", &fragment.replace("12px", bad))
                .is_none()
        );
    }
}

#[test]
fn paragraph_import_and_clipboard_recover_the_initial_block_only() {
    use crate::TextHorizontalAlignment::*;
    let source = "<html><body><p align=\"right\" style=\"margin-top:12px;\"><!--StartFragment-->Right</p>\n<p style=\"margin-bottom:1px;\">Left<!--EndFragment--></p></body></html>";
    let doc = StyledText::from_clipboard_html("Right\r\nLeft", source).unwrap();
    assert_eq!(doc.paragraph_style_at(0).alignment, Some(Right));
    assert_eq!(doc.paragraph_style_at(6).alignment, None);
    assert_eq!(StyledText::from_html(&doc.to_html()).unwrap(), doc);
    for bad in [
        source.replace("right", "remote"),
        source.replace("align=", "onload="),
        source.replace("margin-top:12px", "background:url(file.png)"),
    ] {
        assert!(StyledText::from_clipboard_html("Right\nLeft", &bad).is_none());
    }
    let headings = StyledText::from_markdown("# First\n\n### Third").unwrap();
    assert_eq!(
        headings.paragraph_style_at(0).heading,
        Some(HeadingLevel::H1)
    );
    assert_eq!(
        headings.paragraph_style_at(7).heading,
        Some(HeadingLevel::H3)
    );
    assert_eq!(
        StyledText::from_html(&headings.to_html()).unwrap(),
        headings
    );
    let mut stream = crate::MarkdownStream::default();
    for text in ["# First\n\nPart 1\n\n", "# First\n\nPart 1\n\n### Third"] {
        assert_eq!(
            stream.update(text).unwrap(),
            StyledText::from_markdown(text).unwrap()
        );
    }
}

#[test]
fn structured_lists_preserve_nested_numbering_and_partial_copy() {
    let source = r##"<ol start="4"><li><b>Red</b><ul><li>北</li><li>👩‍💻</li></ul></li><li><a href="#go">Blue</a></li></ol>"##;
    let doc = StyledText::from_html(source).unwrap();
    assert_eq!(doc.text(), "Red\n北\n👩‍💻\nBlue");
    let blue = doc.text().find("Blue").unwrap();
    assert_eq!(doc.list_marker_at(0), Some(ListMarker::Numbered(4)));
    assert_eq!(doc.list_marker_at(4), Some(ListMarker::Bullet));
    assert_eq!(doc.paragraph_style_at(4).list.unwrap().depth, 2);
    assert_eq!(doc.list_marker_at(blue), Some(ListMarker::Numbered(5)));
    assert_eq!(doc.links()[0].start, blue);
    let html = doc.to_html();
    assert_eq!(StyledText::from_html(&html).unwrap(), doc, "{html}");
    assert_eq!(
        StyledText::from_clipboard_html(doc.text(), &html),
        Some(doc.clone())
    );
    let part = doc.html_fragment(blue..doc.text().len()).unwrap();
    let pasted = StyledText::from_clipboard_html("Blue", &part).unwrap();
    assert_eq!(pasted.list_marker_at(0), Some(ListMarker::Numbered(5)));
    let numbered = StyledText::from_markdown("3. One\n4. Two").unwrap();
    assert_eq!(numbered.text(), "One\nTwo");
    assert_eq!(numbered.list_marker_at(4), Some(ListMarker::Numbered(4)));
}

#[test]
fn structured_lists_task_state_and_numbering_follow_splits_splices_and_history() {
    let task = StyledText::from_markdown("- [ ] todo\n- [x] done").unwrap();
    assert_eq!(task.text(), "todo\ndone");
    assert_eq!(task.list_marker_at(0), Some(ListMarker::Task(false)));
    assert_eq!(task.list_marker_at(5), Some(ListMarker::Task(true)));
    let next = task.with_typed_text(9..9, "\nnew", None).unwrap();
    assert_eq!(next.list_marker_at(10), Some(ListMarker::Task(false)));
    assert_eq!(StyledText::from_html(&next.to_html()).unwrap(), next);
    let mut doc = RichDocument::from_styled_text(next.clone()).unwrap();
    doc.select_offsets(8, 5).unwrap();
    doc.format_paragraphs(ParagraphFormat::ToggleTask).unwrap();
    assert_eq!(
        doc.styled_text().unwrap().list_marker_at(5),
        Some(ListMarker::Task(false))
    );
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), next);
    assert_eq!(doc.selection_offsets().unwrap(), (8, 5));
    let source = StyledText::from_markdown("9. one\n10. two\n11. three").unwrap();
    assert_eq!(source.text(), "one\ntwo\nthree");
    let amended = source.with_typed_text(3..3, "\nmore", None).unwrap();
    assert_eq!(amended.list_marker_at(4), Some(ListMarker::Numbered(10)));
    assert_eq!(amended.list_marker_at(9), Some(ListMarker::Numbered(11)));
    assert_eq!(amended.list_marker_at(13), Some(ListMarker::Numbered(12)));
    let nested = amended
        .with_paragraph_format(4..8, ParagraphFormat::IndentList)
        .unwrap();
    assert_eq!(nested.list_marker_at(4), Some(ListMarker::Numbered(1)));
    assert_eq!(nested.list_marker_at(9), Some(ListMarker::Numbered(10)));
    assert_eq!(
        nested
            .with_paragraph_format(4..8, ParagraphFormat::OutdentList)
            .unwrap(),
        amended
    );
    let removed = amended.with_typed_text(4..9, "", None).unwrap();
    assert_eq!(removed, source);
}

#[test]
fn structured_lists_keep_starts_across_clips_prepend_delete_and_restarts() {
    let value = StyledText::from_html("<ol start='9'><li>A</li><li>B</li><li>C</li></ol>").unwrap();
    let part = value.clipped(2..5);
    assert_eq!(part.text(), "B\nC");
    assert_eq!(part.list_marker_at(0), Some(ListMarker::Numbered(10)));
    assert_eq!(part.list_marker_at(2), Some(ListMarker::Numbered(11)));
    assert_eq!(
        StyledText::default().with_fragment(0..0, &part).unwrap(),
        part
    );
    for (range, inserted, expected) in [
        (0..0, "\n", vec![9, 10, 11, 12]),
        (0..0, "D\nE\n", vec![9, 10, 11, 12, 13]),
        (0..2, "", vec![9, 10]),
        (0..4, "", vec![9]),
        (2..4, "", vec![9, 10]),
    ] {
        let flat = value
            .with_typed_text(range.clone(), inserted, None)
            .unwrap();
        let mut doc = RichDocument::from_styled_text(value.clone()).unwrap();
        doc.select_offsets(range.end, range.start).unwrap();
        doc.replace_selection(inserted).unwrap();
        assert_eq!(doc.styled_text().unwrap(), flat);
        assert_eq!(
            flat.paragraphs()
                .iter()
                .map(|p| flat.list_marker_at(p.start))
                .collect::<Vec<_>>(),
            expected
                .into_iter()
                .map(|v| Some(ListMarker::Numbered(v)))
                .collect::<Vec<_>>()
        );
        assert!(doc.undo());
        assert_eq!(doc.styled_text().unwrap(), value);
    }
    let tasks = StyledText::from_markdown("- [x] done")
        .unwrap()
        .with_typed_text(0..0, "\n", None)
        .unwrap();
    assert_eq!(tasks.list_marker_at(0), Some(ListMarker::Task(false)));
    assert_eq!(tasks.list_marker_at(1), Some(ListMarker::Task(true)));
    let reset = StyledText::from_html(
        "<ol start='4'><li>A</li></ol><ol start='7'><li>B</li><li>C</li></ol>",
    )
    .unwrap();
    for end in [2, 4] {
        assert_eq!(
            reset
                .with_typed_text(0..end, "", None)
                .unwrap()
                .list_marker_at(0),
            Some(ListMarker::Numbered(7))
        );
    }
}

#[test]
fn structured_lists_import_validates_container_depth_and_external_attributes() {
    for body in [
        "<li>x</li>",
        "<ol start='-1'><li>x</li></ol>",
        "<ul style='-qt-list-indent:9'><li>x</li></ul>",
        "<ol style='background:url(bad)'><li>x</li></ol>",
        "<ul><li onclick='alert(1)'>x</li></ul>",
    ] {
        assert!(StyledText::from_html(body).is_err(), "{body}");
        assert!(StyledText::from_clipboard_html("x", body).is_none());
    }
    let qt = r#"<html><body><ol start="4" style="margin-top:0px;-qt-list-indent:1;"><li><!--StartFragment-->Red</li>
<li>Blue<!--EndFragment--></li></ol></body></html>"#;
    let doc = StyledText::from_clipboard_html("Red\r\nBlue", qt).unwrap();
    assert_eq!(doc.list_marker_at(0), Some(ListMarker::Numbered(4)));
    assert_eq!(doc.list_marker_at(4), Some(ListMarker::Numbered(5)));
    assert!(
        StyledText::from_clipboard_html(
            "Red\nBlue",
            &qt.replace("<li><!--", "<li onclick='x'><!--")
        )
        .is_none()
    );
}

#[test]
fn inline_image_import_waits_for_validation_and_keeps_links_code_and_lists() {
    let markup = r##"<ol start="3"><li>走 <a href="#bridge"><b><img src="bridge" alt="Bridge &amp; river" width="18px"></b></a> 北</li><li><img src="sun" alt="日" height="27" width="28">东</li></ol>"##;
    let mut calls = Vec::new();
    let doc = StyledText::from_html_with_inline_images(markup, |name| {
        calls.push(name.to_owned());
        Ok(pixel())
    })
    .unwrap();
    assert_eq!(calls, ["bridge", "sun"]);
    assert_eq!(doc.text(), "走 \u{fffc} 北\n\u{fffc}东");
    assert_eq!(doc.inline_images().len(), 2);
    let first = doc.inline_image_at(4).unwrap();
    assert_eq!(
        (first.width(), first.height(), first.alt()),
        (18., 18., "Bridge & river")
    );
    assert_eq!(doc.inline_images()[1].image.height(), 27.);
    assert_eq!(doc.inline_images()[1].image.width(), 28.);
    assert_eq!(doc.list_marker_at(0), Some(ListMarker::Numbered(3)));
    assert_eq!(
        doc.list_marker_at(doc.text().len()),
        Some(ListMarker::Numbered(4))
    );
    assert_eq!((doc.links()[0].start, doc.links()[0].end), (4, 7));
    assert!(doc.runs()[0].style.bold);
    assert_eq!(
        doc.plain_text_with_alternatives(),
        "走 Bridge & river 北\n日东"
    );
    let external = doc.to_html();
    assert!(!external.contains("<img"));
    assert!(!external.contains(INLINE_OBJECT));
    assert!(external.contains("Bridge &amp; river"));
    let reread =
        StyledText::from_clipboard_html(&doc.plain_text_with_alternatives(), &external).unwrap();
    assert_eq!(reread.text(), doc.plain_text_with_alternatives());
    assert_eq!(reread.links()[0].href, "#bridge");
    let md = StyledText::from_markdown_with_inline_images(
        "- [x] **one** [![leaf](map)](#ref) `two`",
        |key| {
            assert_eq!(key, "map");
            Ok(pixel())
        },
    )
    .unwrap();
    assert_eq!(md.text(), "one \u{fffc} two");
    assert_eq!(md.list_marker_at(0), Some(ListMarker::Task(true)));
    assert_eq!(md.links()[0].end, 7);
    assert_eq!(md.plain_text_with_alternatives(), "one leaf two");
    assert!(md.runs().last().unwrap().style.monospace);
    for bad in [
        "<script>x</script>",
        "<b>",
        "<img src='x' width='50%'>",
        "<img src='x' height='0'>",
        "<img src='x' width='NaN'>",
        "<img src='x' onerror=run>",
        "<img src='x' alt='&#10;'>",
        "<img src='x'>\u{301}",
    ] {
        let mut resolved = 0;
        let source = format!("<img src='ok'> {bad}");
        assert!(
            StyledText::from_html_with_inline_images(&source, |_| {
                resolved += 1;
                Ok(pixel())
            })
            .is_err(),
            "{bad}"
        );
        assert_eq!(resolved, 0, "{bad}");
    }
    assert!(StyledText::from_html(markup).is_err());
    assert!(StyledText::from_clipboard_html(doc.text(), markup).is_none());
}

#[test]
fn inline_image_offsets_clip_splice_preedit_and_replay_are_grapheme_safe() {
    let image = InlineImage::new(pixel().into(), "Map <&>", 24.5, 31.25).unwrap();
    let fragment = StyledText::from_inline_image(image.clone());
    let start = "A👩‍💻".len();
    let original = StyledText::from_plain_text("A👩‍💻\r\nشرق");
    let value = original.with_fragment(start..start, &fragment).unwrap();
    assert_eq!(value.inline_image_at(start), Some(&image));
    assert_eq!(value.clipped(start..start + 3), fragment);
    assert_eq!(
        value.with_typed_text(start..start + 3, "", None).unwrap(),
        original
    );
    let next = value.with_preedit(0..1, "中").unwrap();
    assert_eq!(next.inline_image_at(start + 2), Some(&image));
    assert!(
        value
            .with_preedit(start..start + 3, "考")
            .unwrap()
            .inline_images()
            .is_empty()
    );
    let styled = value
        .with_format(
            0..value.text().len(),
            RichTextFormat::Toggle(DocumentMark::Bold),
        )
        .unwrap();
    assert!(std::ptr::eq(value.inline_images(), styled.inline_images()));
    assert_eq!(
        styled
            .with_format(0..styled.text().len(), RichTextFormat::Clear)
            .unwrap(),
        value
    );
    let twice = value
        .with_fragment(value.text().len()..value.text().len(), &fragment)
        .unwrap();
    let normalized = twice.normalized_lines().unwrap();
    assert_eq!(normalized.inline_images()[1].end(), normalized.text().len());
    let mut doc = RichDocument::from_styled_text(twice).unwrap();
    assert_eq!(doc.styled_text().unwrap(), normalized);
    doc.select_offsets(start + 3, start).unwrap();
    doc.replace_selection("中").unwrap();
    assert_eq!(doc.styled_text().unwrap().inline_images().len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), normalized);
    assert!(doc.redo());
    assert_eq!(doc.styled_text().unwrap().inline_images().len(), 1);
    let record = |start| StyledImage {
        start,
        image: image.clone(),
    };
    for invalid in [
        vec![record(0)],
        vec![record(start + 1)],
        vec![record(start), record(start)],
        vec![record(usize::MAX)],
    ] {
        assert_eq!(
            value.with_inline_images(invalid).unwrap_err(),
            StyledTextError::InvalidImageRange
        );
    }
    assert!(InlineImage::new(crate::Image::Empty, "empty", 12., 12.).is_err());
    assert!(InlineImage::new(pixel().into(), "x\nx", 12., 12.).is_err());
    for n in [-1., 0., 4097., f64::INFINITY, f64::NAN] {
        assert!(InlineImage::new(pixel().into(), "bad", 12., n).is_err());
    }
}

#[test]
fn inline_image_clipboard_uses_only_preloaded_assets_with_matching_plain_offsets() {
    use std::collections::HashMap;
    let html = r#"<p style="margin-top:0px; margin-bottom:0px;"><!--StartFragment-->A<img src="landscape.png" alt="Hills" width="58" height="36" />B<!--EndFragment--></p>"#;
    let plain = "A\u{fffc}B";
    let assets = HashMap::from([("landscape.png".to_owned(), pixel())]);
    let parse = |plain: &str, html: &str| {
        StyledText::from_clipboard_html_with_inline_images(plain, html, &assets)
    };
    assert!(StyledText::from_clipboard_html(plain, html).is_none());
    let checked = parse(plain, html).unwrap();
    assert_eq!(checked.text(), plain);
    assert_eq!(checked.plain_text_with_alternatives(), "AHillsB");
    let image = checked.inline_image_at(1).unwrap();
    assert_eq!((image.width(), image.height()), (58., 36.));
    assert_eq!(checked.inline_images()[0].end(), 4);
    for external in [
        "../landscape.png",
        "file:///landscape.png",
        "https://example.test/landscape.png",
        "data:image/png;base64,AA",
        "unavailable",
    ] {
        assert!(parse(plain, &html.replace("landscape.png", external)).is_none());
    }
    assert!(parse("AHillsB", html).is_none());
    assert!(parse("AB", html).is_none());
    assert!(parse(plain, &html.replace("alt=", "onload=")).is_none());
    assert!(
        parse(
            plain,
            &html.replace(">A<img", "><a href='file:///private'>A</a><img")
        )
        .is_none()
    );
    assert!(
        parse(
            &INLINE_OBJECT.repeat(129),
            &"<img src='landscape.png'>".repeat(129)
        )
        .is_none()
    );
    assert!(parse("AB", "<b>AB</b>").unwrap().runs()[0].style.bold);
}

#[test]
fn formatted_link_changes_preserve_reverse_selection_and_cut_only_covered_destinations() {
    let source=StyledText::from_html_with_inline_images(
        r##"<p style="margin-bottom:8px"><a href="#old"><b>North</b></a> gate</p><p style="margin-top:4px"><img src="map" alt="Map">岸</p>"##,
        |_|Ok(pixel())).unwrap();
    let replace = source.with_link(1..4, Some("#new")).unwrap();
    assert_eq!(
        replace
            .links()
            .iter()
            .map(|l| (l.start, l.end, l.href.as_ref()))
            .collect::<Vec<_>>(),
        [(0, 1, "#old"), (1, 4, "#new"), (4, 5, "#old")]
    );
    assert!(std::ptr::eq(replace.runs(), source.runs()));
    assert!(std::ptr::eq(replace.paragraphs(), source.paragraphs()));
    assert!(std::ptr::eq(
        replace.inline_images(),
        source.inline_images()
    ));
    assert_eq!(replace.selection_link(1..4), Some("#new"));
    assert_eq!(replace.selection_link(0..4), None);
    assert_eq!(replace.selection_link(5..5), Some("#old"));
    assert_eq!(replace.with_link(1..4, None).unwrap().links().len(), 2);
    assert_eq!(replace.with_link(0..5, Some("#old")).unwrap(), source);
    let selected = 2..source.text().len();
    let flat = source
        .with_link(selected.clone(), Some("https://example.test/map"))
        .unwrap();
    assert_eq!(flat.links().len(), 3);
    assert_eq!(
        flat.selection_link(selected.clone()),
        Some("https://example.test/map")
    );
    assert!(
        flat.links()
            .iter()
            .all(|link| !flat.text()[link.start..link.end].contains('\n'))
    );
    let mut blocks = RichDocument::from_styled_text(source.clone()).unwrap();
    blocks.select_offsets(selected.end, selected.start).unwrap();
    blocks
        .set_selection_link(Some("https://example.test/map"))
        .unwrap();
    assert_eq!(blocks.styled_text().unwrap(), flat);
    assert!(blocks.undo());
    assert_eq!(blocks.styled_text().unwrap(), source);
    assert_eq!(
        blocks.selection_offsets().unwrap(),
        (selected.end, selected.start)
    );
    assert!(blocks.redo());
    assert_eq!(blocks.styled_text().unwrap(), flat);
    for bad in [
        "",
        "file:///private",
        "https://a:b@example.test",
        "javascript:alert(1)",
        "/bad",
        "#x\ny",
        "https://example.test\\local",
    ] {
        assert!(blocks.set_selection_link(Some(bad)).is_err());
        assert_eq!(blocks.styled_text().unwrap(), flat);
    }
    assert!(blocks.undo());
    assert_eq!(blocks.styled_text().unwrap(), source);
}

#[test]
fn formatted_identical_plain_replacements_keep_paragraphs_objects_and_history_intact() {
    for source in [
        StyledText::from_html("<h2 dir='rtl'>X北</h2><p align='center'>Word</p><p>End</p>").unwrap(),
        StyledText::from_html("<p style='margin:0'>North X</p><ol start='5'><li>First</li><li>Second</li></ol>").unwrap(),
        StyledText::from_html("<p style='margin:0'>Hi</p><table><tr><th>A</th><th>B</th></tr><tr><td></td><td>2</td></tr></table>").unwrap(),
        StyledText::from_html_with_inline_images("<b>e\u{301}</b><i>ast</i> <img src='p'>",|_|Ok(pixel())).unwrap(),
    ]{
        let offsets:Vec<_>=source.text().grapheme_indices(true).map(|(at,_)|at)
            .chain(std::iter::once(source.text().len())).collect();
        let mut doc=RichDocument::from_styled_text(source.clone()).unwrap();
        let ids=doc.blocks().iter().map(|b|b.id).collect::<Vec<_>>();
        for (i,&start) in offsets.iter().enumerate(){
            for &end in &offsets[i+1..]{
                doc.select_offsets(end,start).unwrap();
                doc.replace_selection(&source.text()[start..end]).unwrap();
                assert_eq!(doc.selection_offsets().unwrap(),(end,end));
                assert_eq!(doc.styled_text().unwrap(),source);
                assert!(doc.blocks().iter().map(|b|b.id).eq(ids.iter().copied()));
                assert!(!doc.can_undo());
            }
        }
    }
    let mut doc = RichDocument::from_text("Keep me");
    doc.select_offsets(7, 0).unwrap();
    let bold = StyledText::from_html("<b>Keep me</b>").unwrap();
    doc.replace_selection_with_styled_text(&bold).unwrap();
    assert_eq!(doc.styled_text().unwrap(), bold);
    assert!(doc.undo());
    assert_eq!(doc.selection_offsets().unwrap(), (7, 0));
    doc.replace_selection("Keep me").unwrap();
    assert!(doc.redo());
    assert_eq!(doc.styled_text().unwrap(), bold);
}

#[test]
fn formatted_link_at_the_caret_handles_complete_words_emoji_and_crlf() {
    let doc = StyledText::from_plain_text("Red and e\u{301} 👩‍💻\r\nlast");
    for (at, word) in [
        (0, "Red"),
        (3, "Red"),
        (4, "and"),
        (8, "e\u{301}"),
        (12, "👩‍💻"),
        (doc.text().len(), "last"),
    ] {
        let linked = doc.with_link(at..at, Some("#x")).unwrap();
        let item = &linked.links()[0];
        assert_eq!(&doc.text()[item.start..item.end], word);
        assert_eq!(linked.with_link(at..at, None).unwrap(), doc);
    }
    assert!(doc.with_link(9..9, Some("#n")).is_err());
    let gap = StyledText::from_plain_text(" \n ");
    assert_eq!(gap.with_link(1..1, Some("#n")).unwrap(), gap);
    let doc = StyledText::from_plain_text("ab\r\ncd");
    let changed = doc
        .with_link(1..5, Some("mailto:docs@example.test"))
        .unwrap();
    assert_eq!(
        changed
            .links()
            .iter()
            .map(|l| (l.start, l.end))
            .collect::<Vec<_>>(),
        [(1, 2), (4, 5)]
    );
    let long = StyledText::from_plain_text("a\n".repeat(2000));
    assert!(
        long.with_link(
            0..long.text().len(),
            Some(&format!("#{}", "long".repeat(140)))
        )
        .is_err()
    );
}

#[test]
fn paragraph_direction_uses_block_markup_and_survives_splits_paste_and_clear() {
    use crate::LayoutDirection::*;
    let doc =
        StyledText::from_html(r#"<ol dir="rtl"><li>A</li><li style="direction:ltr">شرق</li></ol>"#)
            .unwrap();
    assert_eq!(doc.paragraph_direction_at(0, LeftToRight), RightToLeft);
    assert_eq!(doc.paragraph_direction_at(2, RightToLeft), LeftToRight);
    assert_eq!(StyledText::from_html(&doc.to_html()).unwrap(), doc);
    let split = doc.with_typed_text(1..1, "\nB", None).unwrap();
    assert_eq!(split.paragraph_direction_at(2, LeftToRight), RightToLeft);
    assert_eq!(split.paragraph_direction_at(4, RightToLeft), LeftToRight);
    let actual = split
        .with_paragraph_format(0..split.text().len(), ParagraphFormat::Direction(None))
        .unwrap();
    assert_eq!(actual.paragraph_direction_at(2, RightToLeft), LeftToRight);
    assert_eq!(actual.paragraph_direction_at(4, LeftToRight), RightToLeft);
    let markup = "<p dir='rtl'><!--StartFragment-->X</p><p dir='ltr'>Y<!--EndFragment--></p>";
    let pasted = StyledText::from_clipboard_html("X\r\nY", markup).unwrap();
    assert_eq!(pasted.paragraph_style_at(0).direction, Some(RightToLeft));
    assert_eq!(pasted.paragraph_style_at(2).direction, Some(LeftToRight));
    assert_eq!(StyledText::from_html(&pasted.to_html()).unwrap(), pasted);
    assert!(StyledText::from_clipboard_html("X\nY", &markup.replace("rtl", "reverse")).is_none());
    assert_eq!(
        ParagraphStyle::resolve_direction("123\r\nشرق", 1, RightToLeft),
        RightToLeft
    );
    assert_eq!(
        ParagraphStyle::resolve_direction("123\r\nشرق", 5, LeftToRight),
        RightToLeft
    );
    let mut doc = RichDocument::from_styled_text(pasted.clone()).unwrap();
    doc.select_offsets(3, 0).unwrap();
    doc.format_paragraphs(ParagraphFormat::Direction(None))
        .unwrap();
    let cleared = doc.styled_text().unwrap();
    for at in [0, 2] {
        assert_eq!(
            cleared.paragraph_style_at(at),
            ParagraphStyle {
                direction: None,
                ..pasted.paragraph_style_at(at)
            }
        );
    }
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), pasted);
}

#[test]
fn rich_table_cells_round_trip_html_clipboard_and_markdown_in_row_order() {
    let markup = r##"<table><thead><tr><th>Name</th><th align="right">Qty</th></tr></thead><tbody><tr><td><a href="#n"><i>北</i></a></td><td>2</td></tr></tbody></table>"##;
    let doc = StyledText::from_html(markup).unwrap();
    assert_eq!(doc.text(), "\nName\nQty\n北\n2\n");
    let cells = doc.table_at(1).unwrap();
    assert_eq!(cells.len(), 4);
    for (index, p) in cells.iter().enumerate() {
        let cell = p.style.cell.unwrap();
        assert_eq!((cell.rows, cell.columns, cell.header), (2, 2, index < 2));
        assert_eq!(cell.index(), index);
        assert_eq!(doc.table_at(p.start).unwrap(), cells);
        assert_eq!(
            doc.adjacent_cell(p.start, false),
            cells.get(index + 1).map(|p| p.start..p.end)
        );
        assert_eq!(
            doc.adjacent_cell(p.end, true),
            index.checked_sub(1).map(|i| cells[i].start..cells[i].end)
        );
    }
    assert_eq!(
        cells[1].style.alignment,
        Some(crate::TextHorizontalAlignment::Right)
    );
    assert_eq!(doc.selection_link(cells[2].start..cells[2].end), Some("#n"));
    assert!(doc.resolve_headings(19.).runs()[0].style.bold);
    let out = doc.to_html();
    assert!(
        out.starts_with("<table ") && out.ends_with("</table>"),
        "{out}"
    );
    assert_eq!(StyledText::from_html(&out).unwrap(), doc);
    assert_eq!(
        StyledText::from_clipboard_html(doc.text(), &out).unwrap(),
        doc
    );
    let selection = doc.table_range_at(1).unwrap();
    let clipboard = doc.html_fragment(selection.clone()).unwrap();
    let fragment =
        StyledText::from_clipboard_html(&doc.text()[selection.clone()], &clipboard).unwrap();
    assert_eq!(fragment, doc.clipped(selection));
    let single = doc.html_fragment(cells[2].start..cells[2].end).unwrap();
    assert!(!single.contains("<table"));
    assert_eq!(StyledText::from_html(&single).unwrap().text(), "北");
    let markdown = "| Name | Qty |\n| --- | ---: |\n| *[北](#n)* | 2 |";
    let table = StyledText::from_markdown(markdown).unwrap();
    assert_eq!(table.text(), doc.text());
    assert_eq!(
        table.paragraphs()[1].style.alignment,
        Some(crate::TextHorizontalAlignment::Right)
    );
    assert_eq!(
        table.paragraphs()[3].style.alignment,
        Some(crate::TextHorizontalAlignment::Right)
    );
    assert_eq!(StyledText::from_html(&table.to_html()).unwrap(), table);
    assert_eq!(StyledText::markdown_or_plain(markdown), table);
    let mut stream = crate::MarkdownStream::default();
    for text in [
        format!("Before\n\n{markdown}"),
        format!("Before\n\n{markdown}\n\nAfter"),
    ] {
        assert_eq!(
            stream.update(&text).unwrap(),
            StyledText::from_markdown(&text).unwrap()
        );
    }
}

#[test]
fn rich_table_rejects_partial_structure_and_rebases_edits_without_mutating_the_grid() {
    let original = StyledText::table(2, 2).unwrap();
    assert_eq!(original.text(), "\n\n\n\n\n");
    assert!(original.table_cell_at(0).is_none());
    assert_eq!(original.table_at(2).unwrap().len(), 4);
    let once = original.with_typed_text(1..1, "北", None).unwrap();
    let data = StyledText::from_html("<b>Blue</b>").unwrap();
    let twice = once.with_fragment(5..5, &data).unwrap();
    assert_eq!(twice.text(), "\n北\nBlue\n\n\n");
    assert_eq!(twice.table_at(6).unwrap()[1].end, 9);
    assert_eq!(twice.with_typed_text(5..9, "", None).unwrap(), once);
    assert!(twice.with_typed_text(4..5, "", None).is_err());
    assert!(twice.with_typed_text(0..1, "", None).is_err());
    assert!(twice.with_typed_text(7..7, "\n", None).is_err());
    let mut doc = RichDocument::from_styled_text(original.clone()).unwrap();
    doc.select_offsets(1, 1).unwrap();
    doc.replace_selection("北").unwrap();
    doc.select_offsets(5, 5).unwrap();
    doc.replace_selection_with_styled_text(&data).unwrap();
    assert_eq!(doc.styled_text().unwrap(), twice);
    doc.select_offsets(5, 4).unwrap();
    assert!(doc.replace_selection("").is_err());
    assert_eq!(doc.styled_text().unwrap(), twice);
    assert!(doc.undo());
    assert_eq!(doc.styled_text().unwrap(), once);
    assert!(doc.redo());
    assert_eq!(doc.styled_text().unwrap(), twice);
    assert_eq!(StyledText::from_html(&twice.to_html()).unwrap(), twice);
    let removed = twice
        .with_typed_text(0..twice.text().len(), "", None)
        .unwrap();
    assert!(removed.paragraphs().is_empty());
    for dims in [
        (0, 1),
        (1, -1),
        (2, 65),
        (4097, 1),
        (256, 64),
        (i64::MAX, i64::MAX),
    ] {
        assert!(StyledText::table(dims.0, dims.1).is_err());
    }
}

#[test]
fn rich_table_markup_rejects_misplaced_ragged_or_executable_input_before_resolution() {
    let source = "<p style='margin:0'>Before</p><table><tr><td><img src='leaf' alt='Leaf' width='9'></td><td>East</td></tr></table><p style='margin:0'>After</p>";
    let value = StyledText::from_html_with_inline_images(source, |_| Ok(pixel())).unwrap();
    assert_eq!(
        value.plain_text_with_alternatives(),
        "Before\nLeaf\nEast\n\nAfter"
    );
    assert_eq!(value.table_at(7).unwrap().len(), 2);
    let html = value.to_html();
    assert_eq!(
        StyledText::from_html(&html).unwrap().text(),
        value.plain_text_with_alternatives()
    );
    for bad in [
        "<td>Bad</td>",
        "<table/>",
        "<table>Bad</table>",
        "<table><tr/></table>",
        "<table><tr><td colspan='65'>X</td></tr></table>",
        "<table><tr><td rowspan='2'>X<br>Y</td></tr></table>",
        "<table><tr><td>X</td><td>Y</td></tr><tr><td>Z</td></tr></table>",
        "<table><tr><table><tr><td>X</td></tr></table></tr></table>",
        "<table><tr><td onclick='load()'>X</td></tr></table>",
        "<table style='background:url(bad)'><tr><td>X</td></tr></table>",
    ] {
        let mut calls = 0;
        let markup = format!("{source}{bad}");
        assert!(
            StyledText::from_html_with_inline_images(&markup, |_| {
                calls += 1;
                Ok(pixel())
            })
            .is_err(),
            "{bad}"
        );
        assert_eq!(calls, 0);
        assert_eq!(StyledText::html_or_plain(bad).text(), bad);
    }
}

#[test]
fn rich_table_actions_move_preserved_annotations_and_keep_other_paragraphs_exact() {
    use TableOperation::*;
    let source=StyledText::from_html_with_inline_images(
        r##"<p align="right" style="margin:0">Before</p><table><tr><th>Item</th><th>Qty</th></tr><tr><td><a href="#leaf"><img src="leaf" alt="Leaf" width="22"></a></td><td><i>北</i></td></tr></table><p align="center" style="margin:0">After</p>"##,
        |_|Ok(pixel())).unwrap();
    let start = source.text().find("Item").unwrap();
    let second = source.text().find(INLINE_OBJECT).unwrap();
    let rows = source.edit_table(start, InsertRow).unwrap();
    assert_eq!(rows.document.table_at(start).unwrap().len(), 6);
    assert_eq!(
        rows.document.plain_text_with_alternatives(),
        "Before\nItem\nQty\n\n\nLeaf\n北\n\nAfter"
    );
    assert!(rows.selection.is_empty());
    let cell = rows
        .document
        .paragraph_style_at(rows.selection.start)
        .cell
        .unwrap();
    assert_eq!((cell.row, cell.column, cell.header), (1, 0, false));
    let restored = rows
        .document
        .edit_table(rows.selection.start, RemoveRow)
        .unwrap();
    assert_eq!(restored.document, source);
    let cols = source.edit_table(second, InsertColumn).unwrap();
    let cells = cols.document.table_at(start).unwrap();
    assert!(cells[1].style.cell.unwrap().header);
    assert_eq!(cells[4].start, cols.selection.start);
    assert!(cols.selection.is_empty());
    assert_eq!(
        cols.document.inline_images()[0].image,
        source.inline_images()[0].image
    );
    assert_eq!(
        cols.document.selection_link(cells[3].start..cells[3].end),
        Some("#leaf")
    );
    assert_eq!(
        cols.document
            .edit_table(cells[4].start, RemoveColumn)
            .unwrap()
            .document,
        source
    );
    let toggle = source.edit_table(start, ToggleHeader).unwrap();
    assert!(std::ptr::eq(toggle.document.text(), source.text()));
    assert!(std::ptr::eq(toggle.document.runs(), source.runs()));
    assert!(std::ptr::eq(toggle.document.links(), source.links()));
    assert!(std::ptr::eq(
        toggle.document.inline_images(),
        source.inline_images()
    ));
    assert!(toggle.inserted.is_empty() && toggle.replaced.is_empty());
    assert!(
        !toggle
            .document
            .paragraph_style_at(start)
            .cell
            .unwrap()
            .header
    );
    assert_eq!(
        toggle
            .document
            .edit_table(start, ToggleHeader)
            .unwrap()
            .document,
        source
    );
    let deleted = source.edit_table(second, Remove).unwrap().document;
    assert_eq!(deleted.text(), "Before\nAfter");
    assert!(deleted.links().is_empty() && deleted.inline_images().is_empty());
    assert_eq!(deleted.paragraph_style_at(0), source.paragraph_style_at(0));
    assert_eq!(
        deleted.paragraph_style_at(7),
        source.paragraph_style_at(source.text().len())
    );
    assert!(source.edit_table(0, RemoveRow).is_err());
    for op in [RemoveRow, RemoveColumn, Remove] {
        let change = StyledText::table(1, 1).unwrap().edit_table(1, op).unwrap();
        assert_eq!(change.document, StyledText::default());
        assert_eq!(change.selection, 0..0);
    }
    assert!(
        StyledText::table(1, 64)
            .unwrap()
            .edit_table(1, InsertColumn)
            .is_err()
    );
    assert!(
        StyledText::table(64, 64)
            .unwrap()
            .edit_table(1, InsertRow)
            .is_err()
    );
}

#[test]
fn inline_edit_offsets_and_styles_agree_with_full_paragraph_reconstruction() {
    use unicode_segmentation::UnicodeSegmentation;
    let rtl = StyledText::from_plain_text("A\rX\nB\r\nC\u{2029}عرب");
    let mut plain = rtl
        .with_paragraph_format(
            0..rtl.text().len(),
            ParagraphFormat::Direction(Some(crate::LayoutDirection::RightToLeft)),
        )
        .unwrap();
    for doc in [
        StyledText::from_html(
            "<p>AB</p><p style='font-size:23px'><a href='#a'>cd</a></p><p>EF</p>",
        )
        .unwrap(),
        StyledText::from_markdown("1. 北风\n2. Straße\n3. 👩‍💻").unwrap(),
        StyledText::from_html("<p>One</p><hr><p>Two</p>").unwrap(),
        StyledText::from_html("<table><tr><td>甲</td><td>Z</td></tr></table>").unwrap(),
        plain.clone(),
    ] {
        let offsets: Vec<_> = doc
            .text()
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain(std::iter::once(doc.text().len()))
            .collect();
        for (n, &start) in offsets.iter().enumerate() {
            for &end in offsets[n..].iter().take(4) {
                for input in [
                    "",
                    "x",
                    "e\u{301}",
                    "\u{301}",
                    "👨‍👩‍👦",
                    "界",
                    "\r",
                    "\n",
                    "\u{2028}",
                    "\u{2029}",
                ] {
                    if &doc.text()[start..end] == input {
                        continue;
                    }
                    let same = !doc.text()[start..end].contains(['\r', '\n']);
                    let (style, link) = typing_attributes(&doc, start, same.then_some(end));
                    let mut builder = ParagraphBuilder::default();
                    builder.append(&doc, 0..start);
                    builder.insert(input, style.filter(|s| *s != TextStyle::default()), link);
                    builder.append(&doc, end..doc.text().len());
                    let reference = builder
                        .finish()
                        .and_then(|value| doc.preserve_paragraphs(start..end, input, None, value));
                    let edited = doc.with_typed_text(start..end, input, None);
                    match (edited, reference) {
                        (Ok(actual), Ok(expected)) => {
                            assert_eq!(actual, expected, "{start}..{end} {input:?}")
                        }
                        (Err(_), Err(_)) => {}
                        (a, b) => {
                            panic!("mismatched edit for {start}..{end} {input:?}: {a:?} {b:?}")
                        }
                    }
                }
            }
        }
    }
    let before = plain.clone();
    plain = plain.with_plain_paste(0..0, "text", None).unwrap();
    assert_eq!(plain.inline_edit_since(&before), Some(0));
    let later = plain.with_preedit(2..2, "北").unwrap();
    assert_eq!(later.inline_edit_since(&plain), Some(2));
    assert_eq!(later.inline_edit_since(&before), None);
    let split = later.with_preedit(0..0, "\n").unwrap();
    assert_eq!(split.inline_edit_since(&later), None);
    assert_eq!(
        before
            .with_typed_text(2..3, "", None)
            .unwrap()
            .inline_edit_since(&before),
        None
    );
}

#[test]
fn adjacent_run_normalization_cannot_certify_unedited_paragraphs() {
    let run = |start, end| StyledRun {
        start,
        end,
        style: TextStyle {
            bold: true,
            ..Default::default()
        },
    };
    let doc = StyledText::from_runs("first\nfin", vec![run(6, 7), run(7, 9)]).unwrap();
    let merged = doc.with_typed_text(0..0, "a", None).unwrap();
    assert_eq!(merged.runs().len(), 1);
    assert_eq!(merged.inline_edit_since(&doc), None);
}
