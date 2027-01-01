#[test]
fn reflow_plans_share_a_source_and_charge_it_once() {
    use super::{
        LabelCache, LabelPlan, LabelSettings, LabelStyle, Node, Paint, Point, Rc, Size, TextWrap,
    };
    use xrack_layout::PlannedLabelLine;

    let text = "源".repeat(400);
    let mut node = Node::new("Label", None);
    node.write_input("wrap", TextWrap::WordWrap);
    let mut settings = LabelSettings {
        available: [320.0f32.to_bits(), 480.0f32.to_bits()],
        style: LabelStyle::for_node(&node, None),
        font_size: 14.0f32.to_bits(),
        face: None,
        registered_fonts: [0; 2],
    };
    let plan = |ellipsis| LabelPlan {
        size: Size::new(50.0, 20.0),
        metrics: Default::default(),
        lines: vec![PlannedLabelLine {
            range: 0..6,
            ellipsis,
            origin: Point { x: 10.0, y: 5.0 },
        }],
    };
    let mut cache = LabelCache::default();
    let first = cache.get(&text, settings, |_, _| (plan(false), Paint::default()));
    settings.available[0] = 360.0f32.to_bits();
    let second = cache.get(&text, settings, |_, _| (plan(true), Paint::default()));
    let source = first.source.as_ref().unwrap();
    assert!(Rc::ptr_eq(source, second.source.as_ref().unwrap()));
    assert_eq!(source.cached_plans.get(), 2);
    let plan_bytes: usize = cache.entries.values().map(|entry| entry.bytes).sum();
    assert_eq!(cache.bytes, plan_bytes + source.bytes());
    assert_eq!(first.only_line(), Some((Point { x: 10.0, y: 5.0 }, "源源")));
    assert_eq!(
        second.only_line(),
        Some((Point { x: 10.0, y: 5.0 }, "源源…"))
    );

    let oldest = cache.order.pop_front().unwrap();
    assert!(cache.remove_entry(oldest));
    assert_eq!(source.cached_plans.get(), 1);
    assert_eq!(
        cache.bytes,
        cache.entries.values().next().unwrap().bytes + source.bytes()
    );
    let newest = cache.order.pop_front().unwrap();
    assert!(cache.remove_entry(newest));
    assert_eq!(source.cached_plans.get(), 0);
    assert_eq!(cache.bytes, 0);
    let reopened = cache.get(&text, settings, |_, _| (plan(true), Paint::default()));
    assert!(Rc::ptr_eq(source, reopened.source.as_ref().unwrap()));
    assert_eq!(source.cached_plans.get(), 1);
    cache.clear();
    assert_eq!(source.cached_plans.get(), 0);
    assert_eq!(second.only_line().unwrap().1, "源源…");
}

#[test]
fn a_cache_hit_restores_the_width_interval_for_its_own_text() {
    use super::{LabelCache, LabelPlan, LabelSettings, LabelStyle, Node, Paint, Point, Rc, Size};
    use xrack_layout::PlannedLabelLine;

    let node = Node::new("Label", None);
    let mut settings = LabelSettings {
        available: [50.0f32.to_bits(), 40.0f32.to_bits()],
        style: LabelStyle::for_node(&node, None),
        font_size: 14.0f32.to_bits(),
        face: None,
        registered_fonts: [0; 2],
    };
    let build = || {
        (
            LabelPlan {
                size: Size::new(20.0, 18.0),
                metrics: Default::default(),
                lines: vec![PlannedLabelLine {
                    range: 0..1,
                    ellipsis: false,
                    origin: Point::default(),
                }],
            },
            Paint::default(),
        )
    };
    let mut cache = LabelCache::default();
    let first = cache.get("a", settings, |_, _| build());
    // Record the interval a retained measurement would have proved.
    cache.entries.values_mut().next().unwrap().reusable_widths = Some(49.0..55.0);
    let hit = cache.get("a", settings, |_, _| {
        panic!("known width must use its plan")
    });
    assert!(Rc::ptr_eq(&first, &hit));
    settings.available[0] = 53.0f32.to_bits();
    let reused = cache.get("a", settings, |_, _| {
        panic!("width is in the restored interval")
    });
    assert!(Rc::ptr_eq(&first, &reused));
    let other = cache.get("b", settings, |_, _| build());
    assert_eq!(other.only_line().unwrap().1, "b");
}
