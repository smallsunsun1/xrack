#[test]
fn styled_text_deferral_rechecks_font_matches_after_eviction() {
    use super::{Node, TextMeasurer, TextStyle, TextSystem};
    use xrack_runtime::StyledText;

    let system = TextSystem::bundled_only();
    let mut node = Node::new("StyledText", None);
    node.write_input("font-family", "History Family".to_owned());
    node.write_input(
        "text",
        StyledText::from_markdown("normal **bold**").unwrap(),
    );
    let attributes = system.font_attributes(Some(&node));
    let regular = TextStyle::default();
    let bold = TextStyle {
        bold: true,
        ..TextStyle::default()
    };

    assert!(!system.can_defer_styled_text(&node));
    let _ = system.resolve_face(attributes, regular.clone());
    assert!(!system.can_defer_styled_text(&node));
    let _ = system.resolve_face(attributes, bold.clone());
    assert!(system.can_defer_styled_text(&node));

    for weight in 100..228 {
        let _ = system.resolve_face(("Other Family", weight, false), regular.clone());
    }
    assert!(!system.can_defer_styled_text(&node));
    let _ = system.resolve_face(attributes, regular.clone());
    let _ = system.resolve_face(attributes, bold.clone());
    assert!(system.can_defer_styled_text(&node));
}

#[test]
fn ideograph_widths_are_reused_until_the_font_size_changes() {
    use super::{LabelAdvanceFont, LabelAdvances, TextContext};

    let context = TextContext::default();
    let mut advances = LabelAdvances::default();
    let text = "汉字".repeat(8192);
    let font = LabelAdvanceFont {
        face: None,
        size: 12.0f32.to_bits(),
        registered_fonts: [0; 2],
    };
    advances.select(font);
    advances.prepare_ideograph_widths(&text, &context);
    assert_eq!(advances.measure("汉", None, &context, |_| 6.0), 6.0);
    assert_eq!(
        advances.measure("汉", None, &context, |_| panic!(
            "measured a cached advance"
        )),
        6.0,
    );

    advances.select(LabelAdvanceFont {
        size: 24.0f32.to_bits(),
        ..font
    });
    advances.prepare_ideograph_widths(&text, &context);
    assert_eq!(advances.measure("汉", None, &context, |_| 12.0), 12.0);
}

#[test]
fn returning_to_an_earlier_width_interval_reuses_the_clipped_plan() {
    use super::{Color, LabelCache, LabelPlan, LabelSettings, LabelStyle, Node, Paint, Size};
    use std::rc::Rc;
    use xrack_runtime::TextWrap;

    let mut node = Node::new("Label", None);
    node.write_input("wrap", TextWrap::WordWrap);
    let style = LabelStyle::for_node(&node, None);
    let source = "Keep each measured word in place.\n".repeat(128);
    let mut cache = LabelCache::default();
    let plan = |cache: &mut LabelCache, width: f32, height: f32| {
        cache.get(
            &source,
            LabelSettings {
                available: [width.to_bits(), height.to_bits()],
                style,
                font_size: 12.0f32.to_bits(),
                face: None,
                registered_fonts: [0; 2],
            },
            |_, measurements| {
                let layout = LabelPlan::measured_text(
                    &source,
                    Size::new(width, height),
                    12.0,
                    style,
                    measurements,
                    |text| text.len() as f32 * 5.0,
                );
                (layout, Paint::color(Color::white()))
            },
        )
    };

    let _ = plan(&mut cache, 60.0, 33.0);
    let narrow = plan(&mut cache, 83.0, 33.0);
    assert_eq!(narrow.lines().len(), 2);
    let interval = cache.reusable.front().unwrap().widths.clone();
    let wide = plan(&mut cache, interval.end + 30.0, 33.0);
    assert!(!Rc::ptr_eq(&wide, &narrow));
    let new_width = if interval.start == 83.0 {
        interval.start.next_up()
    } else {
        interval.start
    };
    assert!(interval.contains(&new_width));
    assert!(Rc::ptr_eq(&plan(&mut cache, new_width, 33.0), &narrow));
    assert!(!Rc::ptr_eq(&plan(&mut cache, new_width, 50.0), &narrow));
}

#[test]
fn indexed_glyph_words_assign_ids_to_complete_tokens() {
    use super::LabelWordIndex;

    let source = "汉a.b c.d尾";
    let start = source.find(".b").unwrap();
    let end = source.find(".d").unwrap() + 1;
    let index = LabelWordIndex::new(source);
    let span = index.span(source, &source[start..end]).unwrap();
    let mut words = Vec::new();
    index
        .visit(source, span, |word, id| {
            words.push((word.to_owned(), id.is_some()));
            Some(())
        })
        .unwrap();
    assert_eq!(
        words
            .iter()
            .map(|(word, full)| (word.as_str(), *full))
            .collect::<Vec<_>>(),
        [
            (".", false),
            ("b", false),
            (" ", true),
            ("c", false),
            (".", false)
        ]
    );
}

#[test]
fn indexed_widths_preserve_contextual_word_cuts() {
    use super::{LabelWordAdvances, UnicodeSegmentation};

    let advance = |word: &str| {
        let hash = word
            .bytes()
            .fold(0_u32, |hash, byte| hash.rotate_left(5) ^ u32::from(byte));
        (hash % 37) as f32 / 7.0
    };
    let source = "文档：build.v1.2 ３，４％ Ａ．Ｂ ｐｋｇ＿２ can't a:b——发布。\n下一段 release-v2";
    let mut index = LabelWordAdvances::new(source);
    let boundaries: Vec<_> = source
        .char_indices()
        .map(|(byte, _)| byte)
        .chain(std::iter::once(source.len()))
        .collect();
    let mut indexed = 0;
    for (position, &start) in boundaries.iter().enumerate() {
        let ends = &boundaries[position + 1..];
        // Alternate growing and shrinking prefixes as the line search does.
        for i in 0..ends.len() {
            let end = ends[if i.is_multiple_of(2) {
                i / 2
            } else {
                ends.len() - 1 - i / 2
            }];
            let probe = &source[start..end];
            if let Some(actual) = index.measure(source, probe, advance) {
                let expected = probe
                    .split_word_bounds()
                    .fold(0.0, |width, word| width + advance(word));
                assert_eq!(actual.to_bits(), expected.to_bits(), "{probe:?}");
                indexed += 1;
            }
        }
    }
    assert!(indexed > 500);
}

#[test]
fn indexed_words_keep_large_document_offsets_and_ids() {
    use super::{LabelWordAdvances, UnicodeSegmentation};

    let mut source = "#-".repeat(32_770);
    let start = source.len();
    source.push_str("汉a.b c.d尾\n下一段");
    let mut advances = LabelWordAdvances::new(&source);
    let probe = &source[start..start + "汉a.b c.".len()];
    let span = advances.index.span(&source, probe).unwrap();
    assert!(span.first > usize::from(u16::MAX));
    let advance = |word: &str| word.len() as f32 / 7.0;
    let expected = probe
        .split_word_bounds()
        .fold(0.0, |width, word| width + advance(word));
    assert_eq!(
        advances.measure(&source, probe, advance).map(f32::to_bits),
        Some(expected.to_bits())
    );
    assert!(advances.index.span(&source, &source[start..]).is_none());
}

#[test]
fn indexed_widths_leave_joiners_and_bidi_to_shaping() {
    use super::LabelWordAdvances;

    let advance = |_: &str| 0.0;
    for source in ["release 👩‍💻 文档", "a אבג release", "é Ａ．Ｂ"] {
        let mut index = LabelWordAdvances::new(source);
        assert_eq!(index.measure(source, source, advance), None);
    }
    let source = "中文：release-v2";
    let mut index = LabelWordAdvances::new(source);
    assert!(index.measure(source, source, advance).is_some());
    assert_eq!(index.measure(source, &source.to_owned(), advance), None);
}
