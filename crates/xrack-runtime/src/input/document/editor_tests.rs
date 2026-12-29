use super::*;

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
    assert_eq!(before.text(), "北风\n\nfirst and under");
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
    assert_eq!(list.text(), "4. first\n5. second");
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
