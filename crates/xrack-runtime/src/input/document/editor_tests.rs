use super::*;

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
