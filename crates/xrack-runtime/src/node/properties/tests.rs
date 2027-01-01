use super::*;
use crate::{ItemKind, Length, Node, Value};

#[test]
fn typed_and_named_lookups_share_a_single_copy_on_write_value() {
    let mut node = Node::new(ItemKind::Rectangle, None);
    node.write_input(PropertyId::WIDTH, Length(42.));
    node.write_input("user-width", 3_i64);
    let snapshot = node.clone();
    let previous = node.replace_input("width", Length(84.));
    assert_eq!(previous, Some(PropertyValue::Length(Length(42.))));
    assert_eq!(node.properties.len(), 2);
    assert_eq!(node.length(PropertyId::WIDTH), Some(84.));
    assert_eq!(snapshot.length("width"), Some(42.));
    assert_eq!(node.int(&String::from("user-width")), Some(3));
    assert!(PropertyId::parse("user-width").is_none());
    assert_eq!(
        node.remove_input(PropertyId::WIDTH),
        Some(PropertyValue::Length(Length(84.)))
    );
    assert!(node.properties.get("width").is_none());
    assert_eq!(
        snapshot.properties.get(PropertyId::WIDTH),
        Some(PropertyRef::Length(Length(42.)))
    );
}

#[test]
fn all_mutation_paths_update_presence_and_custom_keys() {
    let mut node = Node::builder(ItemKind::Rectangle, None)
        .input("anchor-left", "parent.left")
        .input("transform", crate::Transform2D::default())
        .input("anchor-right", "parent.right")
        .build();
    node.write_default_input("anchor-right", || -> String {
        panic!("replaced existing value")
    });
    node.write_default_input(PropertyId::TRANSFORM_SCALE, || 1.0);
    node.write_input("anchor-right", "other.right");
    node.write_inputs([("custom-b", 6_i64.into()), ("custom-a", 7_i64.into())]);
    assert_eq!(node.properties.len(), 6);
    assert_eq!(
        node.properties.get(String::from("custom-b").as_str()),
        Some(PropertyRef::Int(6))
    );
    let saved = node.clone();
    node.remove_input("anchor-left");
    node.remove_input(PropertyId::TRANSFORM);
    assert!(node.properties.has_anchors() && node.properties.has_transform());
    node.retain_properties(|name, _| name.starts_with("custom"));
    assert!(!node.properties.has_anchors() && !node.properties.has_transform());
    assert!(saved.properties.has_anchors() && saved.properties.has_transform());
    assert_eq!(node.properties.iter().count(), 2);
    let mut copied = Node::new(saved.kind, None);
    copied.write_inputs(saved.properties.entries().map(|(k, v)| (k, v.to_input())));
    assert_eq!(copied.properties, saved.properties);
    node.remove_input("custom-a");
    node.remove_input("custom-b");
    assert!(node.properties.is_empty());
}

#[test]
fn sparse_presence_is_negative_only_even_after_detaching_and_removing_keys() {
    // Deliberately pick two colliding IDs without relying on the process-local
    // order or on the spelling of the properties in today's catalog.
    let mut data = NodeProperties::for_kind(ItemKind::GridLayout);
    let mut bits = std::collections::BTreeMap::new();
    let (first, second) = PropertyId::public()
        .filter(|&id| matches!(data.locate(id.into()), Location::Sparse(_)))
        .find_map(|id| bits.insert(id.presence_bit(), id).map(|other| (other, id)))
        .unwrap();

    data.exchange(first.into(), Some(PropertyValue::Int(1)))
        .unwrap();
    assert!(!data.contains_key(second));
    assert!(data.get(second.name()).is_none());
    data.exchange(second.into(), Some(PropertyValue::Int(2)))
        .unwrap();
    for name in ["a-user-field", "b-user-field", "c-user-field"] {
        data.exchange(name.into(), Some(PropertyValue::Bool(false)))
            .unwrap();
    }
    let frozen = data.clone();
    for id in [first, second] {
        assert_eq!(data.get(id), frozen.get(id));
        assert!(data.contains_key(id.name()));
        data.exchange(id.into(), None).unwrap();
        assert!(!data.contains_key(id));
        assert!(data.get(id.name()).is_none());
        assert!(frozen.contains_key(id));
    }
    assert!(data.has_named("b-user-field"));
    assert_eq!(data.get("a-user-field"), Some(PropertyRef::Bool(false)));
    data.exchange(second.into(), Some(PropertyValue::Int(2)))
        .unwrap();
    data.exchange(first.into(), Some(PropertyValue::Int(1)))
        .unwrap();
    assert_eq!(data, frozen);
}

#[test]
fn pair_comparisons_preserve_key_order_and_stop_at_the_first_miss() {
    let a = Node::builder(ItemKind::Rectangle, None)
        .input("x", Length(1.))
        .input("other-b", 3_i64)
        .input("other-a", 4_i64)
        .into_inputs();
    let b = Node::builder(ItemKind::Rectangle, None)
        .input(PropertyId::X, Length(2.))
        .input(PropertyId::Y, Length(3.))
        .input("other-b", 5_i64)
        .input("other-c", 6_i64)
        .into_inputs();
    let mut keys = Vec::new();
    assert!(a.compare_pairs(&b, |k, x, y| {
        keys.push((k.name(), x.is_some(), y.is_some()));
        true
    }));
    assert_eq!(
        keys,
        [
            ("x", true, true),
            ("y", false, true),
            ("other-a", true, false),
            ("other-b", true, true),
            ("other-c", false, true)
        ]
    );
    for (left, right) in [(&a, &b), (&b, &a)] {
        let mut calls = 0;
        assert!(!left.compare_pairs(right, |key, _, _| {
            calls += 1;
            key.id().is_some()
        }));
        assert_eq!(calls, 3);
        let mut calls = 0;
        assert!(!left.compare_pairs(right, |_, _, _| {
            calls += 1;
            false
        }));
        assert_eq!(calls, 1);
    }
}

#[test]
fn matching_blocks_do_not_hide_default_presence_or_a_sparse_edit() {
    let square = || {
        Node::builder(ItemKind::Rectangle, None)
            .input(PropertyId::WIDTH, Length(30.))
            .input(PropertyId::BACKGROUND, crate::Color(0x234567ff))
            .build()
    };
    let a = square();
    let mut b = square();
    assert!(!a.shares_storage_with(&b));
    assert!(a.properties.compare_pairs(&b.properties, |_, _, _| false));

    // An authored default and an absent input have different presence bits.
    b.write_input(PropertyId::CLIP, false);
    assert!(!a.properties.compare_pairs(&b.properties, |_, _, _| false));
    b.remove_input(PropertyId::CLIP);
    b.write_input("custom-flag", true);
    let saved = b.clone();
    b.write_input("custom-flag", false);
    assert!(!saved.properties.compare_pairs(&b.properties, |key, _, _| {
        assert_eq!(key.name(), "custom-flag");
        false
    }));
}

#[test]
fn local_layout_recognizes_both_intrinsic_and_host_transform_keys() {
    let mut node = Node::new(ItemKind::Rectangle, None);
    node.write_input("application-label", true);
    assert!(!node.properties.has_transform_inputs());
    node.write_input("transform-local-pivot", false);
    assert!(node.properties.has_transform_inputs());
    assert!(!node.properties.has_transform());
    node.write_input(PropertyId::TRANSFORM_SCALE, 1.25);
    node.remove_input("transform-local-pivot");
    assert!(node.properties.has_transform_inputs());
    node.remove_input(PropertyId::TRANSFORM_SCALE);
    assert!(!node.properties.has_transform_inputs());
}

#[test]
fn fast_presence_checks_cover_only_anchor_targets_and_transforms() {
    for id in PropertyId::public() {
        let name = id.name();
        let mut node = Node::new(ItemKind::Rectangle, None);
        let value = match id {
            PropertyId::WIDTH
            | PropertyId::HEIGHT
            | PropertyId::X
            | PropertyId::Y
            | PropertyId::BORDER_RADIUS
            | PropertyId::BORDER_WIDTH => PropertyValue::Length(Length(1.)),
            PropertyId::Z | PropertyId::OPACITY => PropertyValue::Float(1.),
            PropertyId::BACKGROUND | PropertyId::BORDER_COLOR => {
                PropertyValue::Color(crate::Color(1))
            }
            _ => PropertyValue::Bool(false),
        };
        assert!(node.write_input(id, value), "{name}");
        let properties = &node.properties;
        assert_eq!(
            properties.has_anchors(),
            matches!(
                name,
                "anchor-fill"
                    | "anchor-center-in"
                    | "anchor-left"
                    | "anchor-right"
                    | "anchor-top"
                    | "anchor-bottom"
                    | "anchor-baseline"
                    | "anchor-horizontal-center"
                    | "anchor-vertical-center"
            ),
            "{name}"
        );
        assert_eq!(
            properties.has_transform(),
            name == "transform" || name.starts_with("transform-"),
            "{name}"
        );
        assert_eq!(properties.get(id), properties.get(name));
    }
}
#[test]
fn public_writes_validate_the_declared_owner_type_and_access_before_detach() {
    use crate::{Color, TextWrap, Value};
    let mut label = Node::new(ItemKind::Label, None);
    let old = label.clone();
    for (name, bad) in [
        ("width", Value::Int(1)),
        ("text", Value::Color(Color(1))),
        ("wrap", Value::Bool(false)),
        ("horizontal-alignment", Value::TextWrap(TextWrap::WordWrap)),
        ("truncated", Value::Bool(true)),
        ("layout-ready", Value::Bool(true)),
        ("editable", Value::Bool(false)),
        ("undeclared", Value::Float(1.0)),
    ] {
        let error = label.try_set_property(name, bad).unwrap_err().to_string();
        assert!(error.contains(name) && error.contains("Label"), "{error}");
        assert!(old.shares_storage_with(&label));
    }
    assert!(!label.write_input(PropertyId::WIDTH, true));
    label.edit(|edit| {
        assert!(edit.combo_box().is_err());
        assert!(!edit.write_input(PropertyId::TEXT, 53i64));
    });
    assert!(old.shares_storage_with(&label));
    assert!(
        crate::InputField::resolve(ItemKind::ComboBox, PropertyId::EDITABLE)
            .write(&mut label, Value::Bool(true))
            .is_err()
    );
    assert!(old.shares_storage_with(&label));
    assert!(
        label
            .try_set_property("wrap", Value::TextWrap(TextWrap::WordWrap))
            .unwrap()
    );
    assert_eq!(
        label.text_properties().unwrap().wrap,
        Some(TextWrap::WordWrap)
    );
    let mut combo = Node::new(ItemKind::ComboBox, None);
    let original = combo.clone();
    assert!(
        combo
            .try_set_property("current-text", Value::String("bad".into()))
            .is_err()
    );
    assert!(original.shares_storage_with(&combo));
    let mut extension = Node::new(ItemKind::CustomItem, None);
    assert!(
        extension
            .try_set_property("user-score", Value::Int(7))
            .unwrap()
    );
    assert_eq!(extension.int("user-score"), Some(7));
}

#[test]
fn typed_and_dynamic_geometry_preserve_presence_units_and_removal() {
    use crate::{Brush, Color, Percent};
    let mut b = Node::builder(ItemKind::Rectangle, None);
    assert!(!b.common_inputs().set_width(Dimension::Auto));
    assert!(b.common_inputs().set_width(Length(0.).into()));
    assert!(!b.common_inputs().set_width(Length(0.).into()));
    let mut paint = b.rectangle().unwrap();
    assert!(paint.set_background(Brush::Solid(Color(0x123456ff))));
    assert!(paint.set_border_width(Length(1.).into()));
    let mut node = b.build();
    let px = node.clone();
    assert_eq!(px.geometry().width, Dimension::Absolute(Length(0.)));
    assert_eq!(px.properties.len(), 3);
    assert_eq!(px.color("background"), Some(Color(0x123456ff)));
    assert!(node.edit(|e| e.common_inputs().set_width(Percent(0.).into())));
    assert_eq!(node.length("width"), None);
    assert_eq!(node.relative_length("width", 120.0), Some(0.));
    assert_eq!(node.geometry().width, Dimension::Relative(Percent(0.)));
    assert!(node.changes_to(&px).measure);
    assert!(std::ptr::eq(
        node.rectangle_properties().unwrap().style(),
        px.rectangle_properties().unwrap().style()
    ));
    let relative = node.clone();
    assert_eq!(
        node.remove_input("width"),
        Some(PropertyValue::Percent(Percent(0.)))
    );
    assert_eq!(node.geometry().width, Dimension::Auto);
    assert_eq!(node.relative_length("width", 120.), None);
    assert!(!node.properties.contains_key(PropertyId::WIDTH));
    assert_eq!(px.length(PropertyId::WIDTH), Some(0.));
    assert_eq!(relative.relative_length("width", 500.), Some(0.));
    node.write_default_input("width", || Length(4.));
    node.write_default_input(PropertyId::WIDTH, || -> bool {
        panic!("computed existing default")
    });
    assert_eq!(node.length("width"), Some(4.));
    node.write_inputs([
        ("x", Length(-0.).into()),
        ("x", Length(0.).into()),
        ("z", crate::PropertyValue::Float(-1.0)),
    ]);
    assert!(matches!(node.geometry().x,Dimension::Absolute(Length(n)) if n.to_bits()==0));
    assert_eq!(node.z(), -1.);
    node.retain_properties(|name, _| name == "background");
    assert_eq!(node.properties.len(), 1);
    assert!(node.properties.common.is_none());
    assert_eq!(node.z(), 0.);
    assert_eq!(
        node.rectangle_properties().unwrap().style().border_width,
        Dimension::Auto
    );
    node.remove_input("background");
    assert!(node.properties.is_empty());
}

#[test]
fn deferred_writes_and_compiled_literals_share_only_unchanged_groups() {
    let literals = Node::builder(ItemKind::Label, None)
        .input("text", "untouched".repeat(250))
        .input("color", crate::Color(0xabcdefff))
        .input("max-lines", 4_i64)
        .input("x", Length(5.))
        .into_inputs();
    let mut label = Node::new(ItemKind::Label, None);
    label.apply_literals(&literals).unwrap();
    assert!(std::ptr::eq(
        literals.text().unwrap(),
        label.text_properties().unwrap()
    ));
    let mut panel = Node::builder(ItemKind::Rectangle, None)
        .child(label)
        .build();
    panel.edit(|root| root.child(0, |child| child.common_inputs().set_x(Length(7.).into())));
    let moved = &panel.children[0];
    assert_eq!(moved.geometry().x, Dimension::Absolute(Length(7.)));
    assert!(std::ptr::eq(
        literals.text().unwrap(),
        moved.text_properties().unwrap()
    ));
    let old = panel.clone();
    panel.edit(|root| {
        root.child(0, |child| {
            let mut w = child.label().unwrap();
            assert!(w.set_color(crate::Color(0x999999ff)));
            assert!(!w.set_color(crate::Color(0x999999ff)));
            assert!(w.set_max_lines(2));
        })
    });
    let changed = &panel.children[0];
    assert!(std::ptr::eq(old.children[0].geometry(), changed.geometry()));
    assert!(std::ptr::eq(
        old.children[0].text("text").unwrap(),
        changed.text("text").unwrap()
    ));
    assert_eq!(changed.int("max-lines"), Some(2));
    assert_eq!(old.children[0].int("max-lines"), Some(4));
    assert_eq!(
        old.children[0].color("color"),
        Some(crate::Color(0xabcdefff))
    );
    let same = panel.clone();
    panel.edit(|root| root.child(0, |child| child.label().unwrap().set_max_lines(2)));
    assert!(panel.shares_storage_with(&same));
}

#[test]
fn prepared_record_choices_freeze_selected_text_and_revalidate_row_identity() {
    use crate::{
        ComboItems, ControlAction, VecModel, choice_identity, combo_index, combo_model_is_current,
        combo_text, prepare_combo_input,
    };
    let rows = VecModel::from(vec![("Red".to_owned(), 10i64), ("Blue".to_owned(), 20i64)]);
    let items = ComboItems::new(rows.clone(), |row| &row.0, |row| row.1.into());
    let mut node = Node::new(ItemKind::ComboBox, None);
    node.edit(|e| {
        let mut w = e.combo_box().unwrap();
        assert!(w.set_editable(true));
        assert!(w.set_current_index(1));
        assert!(w.set_current_value(Value::Int(10)));
        assert!(w.set_auto_complete(true));
    });
    items.populate_scene(&mut node);
    assert_eq!(node.combo_box_properties().unwrap().declared_index, Some(1));
    assert_eq!(combo_index(&node), Some(0));
    assert_eq!(combo_text(&node), "Red");
    let initial = node.clone();
    let identity = choice_identity(&node, 0);
    rows.set_row(0, ("Ruby".to_owned(), 10i64));
    assert!(!combo_model_is_current(&initial, &rows));
    assert!(choice_identity(&initial, 0).is_none());
    assert!(
        prepare_combo_input(
            &initial,
            ControlAction::Select(0),
            || true,
            || true,
            || true
        )
        .is_none()
    );
    assert!(
        prepare_combo_input(
            &initial,
            ControlAction::Select(0),
            || true,
            || true,
            || combo_model_is_current(&initial, &rows)
        )
        .is_none()
    );
    items.populate_scene(&mut node);
    let changes = initial.changes_to(&node);
    assert!(changes.measure && changes.paint && changes.accessibility && changes.input);
    assert_eq!(combo_text(&initial), "Red");
    assert_eq!(combo_text(&node), "Ruby");
    assert_ne!(identity, choice_identity(&node, 0));
    let ruby = node.clone();
    rows.move_row(0, 1);
    items.populate_scene(&mut node);
    assert!(!combo_model_is_current(&ruby, &rows));
    assert_eq!(combo_index(&node), Some(1));
    assert_eq!(combo_text(&node), "Ruby");
    assert!(ruby.changes_to(&node).input);
    node.remove_input("current-value");
    node.edit(|e| e.combo_box().unwrap().set_current_index(0));
    assert_eq!(combo_text(&node), "Blue");
    node.set_string_combo_model(VecModel::from(vec!["New".to_owned()]));
    assert_eq!(combo_text(&node), "New");
    assert!(node.model_stamp().is_some());
    assert!(crate::combo_row_key(&node, 0).is_none());
    items.populate_scene(&mut node);
    assert!(node.model_stamp().is_none());
    assert_eq!(combo_text(&node), "Blue");
    node.remove_input(PropertyId::MODEL);
    assert_eq!(combo_index(&node), None);
    assert!(!node.properties.contains_key("model"));
    assert_eq!(combo_text(&initial), "Red");
    node.set_string_combo_model(VecModel::default());
    assert_eq!(crate::combo_count(&node), 0);
    assert_eq!(combo_text(&node), "");
}

#[test]
fn changing_kind_discards_control_fields_and_preserves_compatible_popup_geometry() {
    let mut combo = Node::new(ItemKind::ComboBox, None);
    combo.set_string_combo_model(crate::VecModel::from(vec!["One".into()]));
    combo.edit(|e| {
        e.common_inputs().set_width(Length(83.).into());
        e.combo_box().unwrap().set_editable(true);
    });
    let old = combo.clone();
    combo.set_kind(ItemKind::PopupWindow);
    assert!(combo.combo_box_properties().is_none());
    assert!(combo.model_stamp().is_none());
    assert!(!combo.properties.contains_key("model"));
    assert!(!combo.properties.contains_key("editable"));
    assert_eq!(combo.length("width"), Some(83.));
    assert_eq!(crate::combo_text(&old), "One");
    let surface = crate::ComboPopupHandle::default().surface(Some(
        Node::builder(ItemKind::ComboPopup, None)
            .input(PropertyId::WIDTH, Length(99.))
            .input(PropertyId::BACKGROUND, crate::Color(0xabababff))
            .build(),
    ));
    assert_eq!(surface.kind, ItemKind::PopupWindow);
    assert_eq!(surface.length("width"), Some(99.));
    assert_eq!(surface.color("background"), Some(crate::Color(0xabababff)));
    assert!(surface.is_visible());
}
#[test]
fn intrinsic_scalar_inputs_roundtrip_in_schema_order_for_every_item() {
    use crate::{Color, Percent};
    use std::collections::BTreeMap;
    use xrack_syntax::item_schema::{Access, SceneInput};
    let mut counts = [0usize; 8];
    for kind in ItemKind::language_items() {
        let mut current = Node::new(kind, None);
        // The fast test for named dispatch constants must not hide a
        // descriptor field, including fields without a dispatch constant.
        let block = &current.properties.item;
        for slot in 0..32 {
            if let Some(id) = block.key(slot) {
                assert_eq!(block.slot(id), Some(slot), "{kind}.{}", id.name());
            }
        }
        let mut reference = BTreeMap::new();
        let mut direct = Node::builder(kind, None);
        for p in kind.declaration().properties() {
            let id = PropertyId::parse(p.name).unwrap();
            if !p.bindable() || !p.is_visual_binding() {
                let old = current.clone();
                assert!(
                    matches!(
                        current.try_set_property(id, true.into()),
                        Err(PropertyError::ReadOnly { .. })
                    ),
                    "{kind}.{}",
                    p.name
                );
                assert!(old.shares_storage_with(&current));
                if p.access == Access::Output {
                    assert!(!current.properties.contains_key(id));
                }
                continue;
            }
            let (slot, value) = match p.scene_input() {
                SceneInput::Text => (0, Value::String("snapshot".into())),
                SceneInput::Bool => (1, Value::Bool(false)),
                SceneInput::Integer => (2, Value::Int(7)),
                SceneInput::Number => (3, Value::Float(0.625)),
                SceneInput::Dimension => (4, Value::Length(Length(12.5))),
                SceneInput::Color => (5, Value::Color(Color(0x776633ff))),
                SceneInput::Brush => (6, Value::Color(Color(0x334455ff))),
                SceneInput::Choice => (7, Value::StringList(vec!["choice".into()])),
                _ => continue,
            };
            counts[slot] += 1;
            let old = current.clone();
            let bad = if slot == 1 {
                Value::Int(0)
            } else {
                Value::Bool(true)
            };
            assert!(
                current.try_set_property(p.name, bad).is_err(),
                "{kind}.{}",
                p.name
            );
            assert!(old.shares_storage_with(&current), "{kind}.{}", p.name);
            assert!(
                current.try_set_property(p.name, value.clone()).unwrap(),
                "{kind}.{}",
                p.name
            );
            assert_eq!(
                current.properties.get(id),
                Some(value.property_ref()),
                "{kind}.{}",
                p.name
            );
            assert!(current.properties.contains_key(p.name), "{kind}.{}", p.name);
            assert!(reference.insert(id, value.clone()).is_none());
            direct = direct.try_property(id, value).unwrap();
        }
        let before = direct.build();
        assert_eq!(current.properties, before.properties, "{kind}");
        assert_eq!(current.properties.len(), reference.len(), "{kind}");
        assert!(
            current
                .properties
                .entries()
                .map(|(k, v)| (k.id().unwrap(), v))
                .eq(reference.iter().map(|(&k, v)| (k, v.property_ref()))),
            "iteration differs for {kind}"
        );
        let frozen = current.clone();
        for (id, value) in reference.iter().rev() {
            if matches!(value, Value::Length(_)) {
                let next = Value::Percent(Percent(0.25));
                assert!(current.try_set_property(*id, next.clone()).unwrap());
                assert_eq!(current.properties.get(*id), Some(next.property_ref()));
            }
            assert!(current.remove_input(*id).is_some(), "{kind}.{}", id.name());
            assert!(
                !current.properties.contains_key(*id),
                "{kind}.{}",
                id.name()
            );
            assert!(frozen.properties.contains_key(*id), "{kind}.{}", id.name());
        }
        assert!(current.properties.is_empty(), "{kind}");
        assert_eq!(frozen.properties, before.properties);
    }
    assert!(counts.into_iter().all(|count| count > 0));
    eprintln!("validated scene inputs by representation: {counts:?}");
}

#[test]
fn wrong_type_and_no_op_edits_leave_cached_child_plans_untouched() {
    use crate::{Color, Percent};
    let mut panel = Node::builder(ItemKind::Rectangle, None)
        .child(
            Node::builder(ItemKind::Label, None)
                .input(PropertyId::WIDTH, Length(32.))
                .build(),
        )
        .build();
    let parent = panel.clone();
    panel.edit(|e| {
        e.child(0, |child| {
            assert!(!child.write_input(PropertyId::WIDTH, Color(0x112233ff)));
            assert!(!child.common_inputs().set_width(Length(32.).into()));
        })
    });
    assert!(parent.shares_storage_with(&panel));
    drop(parent);
    panel.edit(|e| {
        e.child(0, |child| {
            // The second insertion moves the first extension into a vector.
            assert!(child.write_input("key-b", false));
            assert!(child.write_input("key-a", 2i64));
            assert!(child.write_input("key-c", 3i64));
            assert!(child.write_input("key-b", true));
            assert!(child.common_inputs().set_width(Percent(0.5).into()));
        })
    });
    let child = &panel.children[0];
    assert!(child.boolean("key-b", false));
    assert_eq!(child.int("key-a"), Some(2));
    assert_eq!(child.int("key-c"), Some(3));
    assert_eq!(child.relative_length(PropertyId::WIDTH, 200.), Some(100.));
    assert_eq!(
        child.properties.keys().collect::<Vec<_>>(),
        ["width", "key-a", "key-b", "key-c"]
    );
}
#[test]
fn typed_buttons_share_one_schema_but_keep_their_descriptor_and_hit_policy() {
    use crate::{Brush, Color, items::ButtonStyle};
    for (kind, style) in [
        (ItemKind::Button, ButtonStyle::Push),
        (ItemKind::RoundButton, ButtonStyle::Round),
        (ItemKind::ToolButton, ButtonStyle::Tool),
        (ItemKind::DialogButton, ButtonStyle::Dialog),
        (ItemKind::DelayButton, ButtonStyle::Delay),
    ] {
        let mut builder = Node::builder(kind, None);
        let mut fields = builder.button().unwrap();
        assert!(fields.set_text("Press".to_owned()));
        assert!(fields.set_background(Brush::Solid(Color(0x123456ff))));
        let node = builder.build();
        let inputs = ButtonProperties::try_props(&style, &node).unwrap();
        assert_eq!(inputs.text.as_deref().map(String::as_str), Some("Press"));
        assert_eq!(node.text(PropertyId::TEXT), Some("Press"));
        assert_eq!(node.color(PropertyId::BACKGROUND), Some(Color(0x123456ff)));
        if kind != ItemKind::Button {
            assert!(ButtonProperties::try_props(&ButtonStyle::Push, &node).is_err());
        }
    }
}

#[test]
fn checked_creation_and_pending_edits_share_errors_and_do_not_drop_an_earlier_write() {
    assert!(
        Node::builder(ItemKind::ComboBox, None)
            .try_property("current-text", Value::String("output".into()))
            .is_err()
    );
    let mut node = Node::builder(ItemKind::Rectangle, None)
        .child(
            Node::builder(ItemKind::ComboBox, None)
                .try_property(
                    "model",
                    Value::StringModel(crate::VecModel::from(vec!["Apple".into(), "Lime".into()])),
                )
                .unwrap()
                .build(),
        )
        .build();
    node.edit(|root| {
        root.child(0, |edit| {
            assert!(edit.try_set_property("current-index", 1i64.into()).unwrap());
            assert!(matches!(
                edit.try_set_property("editable", 3i64.into()),
                Err(PropertyError::Type { .. })
            ));
            assert!(matches!(
                edit.try_set_property("current-text", 1i64.into()),
                Err(PropertyError::ReadOnly { .. })
            ));
        })
    });
    let choice = &node.children[0];
    assert_eq!(crate::combo_text(choice), "Lime");
    assert!(!choice.properties.contains_key(PropertyId::CURRENT_TEXT));
    assert!(choice.model_stamp().is_some());
}
#[test]
fn shared_shapes_preserve_receiver_permissions_and_conditional_defaults() {
    let mut slider = Node::builder(ItemKind::Slider, None);
    assert!(slider.slider().unwrap().set_live(false));
    let mut slider = slider.build();
    assert!(!slider.slider_properties().unwrap().live);
    assert_eq!(
        slider.remove_input(PropertyId::LIVE),
        Some(PropertyValue::Bool(false))
    );
    assert!(slider.slider_properties().unwrap().live);
    assert!(!slider.properties.contains_key(PropertyId::LIVE));

    let scroll = Node::new(ItemKind::ScrollBar, None);
    let pages = Node::new(ItemKind::PageIndicator, None);
    assert!(scroll.interactive_properties().unwrap().interactive);
    assert!(!pages.page_indicator_properties().unwrap().interactive);
    let mut radio = Node::new(ItemKind::RadioButton, None);
    let saved = radio.clone();
    assert!(!radio.edit(|edit| edit.toggle().unwrap().set_checked(true)));
    assert!(!radio.properties.contains_key(PropertyId::CHECKED));
    assert!(saved.shares_storage_with(&radio));
    let mut check = Node::new(ItemKind::CheckBox, None);
    assert!(check.edit(|e| e.toggle().unwrap().set_checked(true)));
    assert_eq!(check.toggle_properties().unwrap().checked, Some(true));
}

#[test]
fn prepared_canvas_and_model_data_stay_in_the_scene() {
    let dash = PropertyValue::CanvasDashPattern(Box::new([2.0, 3.0]));
    assert!(dash.as_ref().to_value().is_none());
    let mut node = Node::new(ItemKind::Path, None);
    assert!(node.write_input("stroke-dashes", dash.clone()));
    let previous = node.clone();
    assert_eq!(node.remove_input("stroke-dashes"), Some(dash));
    assert!(previous.properties.get("stroke-dashes").is_some());
    assert!(node.properties.is_empty());
    assert!(
        PropertyValue::SceneParticleEmitters(std::sync::Arc::from([]))
            .into_value()
            .is_none()
    );
    assert!(size_of::<PropertyValue>() <= 24);
    assert!(size_of::<PropertyRef<'_>>() <= 16);
}

#[test]
fn bindings_keep_the_declared_type_and_check_the_materialized_owner() {
    use crate::InputField;
    let source = ItemKind::StandardTableView;
    let id = PropertyId::parse("multi-select").unwrap();
    let field = InputField::for_binding(Some(source), id);
    let mut table = Node::new(ItemKind::TableView, None);
    assert!(field.write(&mut table, Value::Bool(true)).unwrap());
    let prior = table.clone();
    assert!(matches!(
        field.write(&mut table, Value::Int(0)),
        Err(PropertyError::Type { .. })
    ));
    assert!(matches!(
        InputField::resolve(source, id).write(&mut table, Value::Bool(false)),
        Err(PropertyError::Owner { .. })
    ));
    assert!(prior.shares_storage_with(&table));
    for declared in ItemKind::language_items() {
        let (physical, _) = xrack_syntax::builtins::scene_element(declared);
        let field = InputField::for_binding(Some(declared), PropertyId::WIDTH);
        let value = Value::Length(Length(10.0));
        assert!(
            !matches!(
                field.check(physical, &value),
                Err(PropertyError::Owner { .. })
            ),
            "{declared} -> {physical}"
        );
        if physical != declared {
            assert!(
                matches!(
                    field.check(declared, &value),
                    Err(PropertyError::Owner { .. })
                ),
                "{declared}"
            );
        }
    }
}
#[test]
fn every_receiver_and_generated_field_agree_in_both_directions() {
    use std::collections::BTreeSet;
    use xrack_syntax::item_schema::BindingPlan;
    let mut seen = BTreeSet::new();
    fields::entries(&mut |key, supports, writable| {
        let id = key.id().unwrap();
        for kind in ItemKind::language_items().filter(|k| supports(*k)) {
            assert!(
                seen.insert((kind, id)),
                "duplicate generated {kind}.{}",
                id.name()
            );
            let decl = kind.declaration().property_by_id(id).unwrap();
            assert_eq!(
                writable,
                decl.bindable()
                    && decl.is_visual_binding()
                    && matches!(decl.plan, BindingPlan::Direct | BindingPlan::Combo),
                "{kind}.{}",
                decl.name
            );
        }
    });
    for kind in ItemKind::language_items() {
        assert_eq!(blocks::owner(kind), Some(&kind));
        for decl in kind.declaration().properties() {
            let id = PropertyId::parse(decl.name).unwrap();
            assert!(
                seen.remove(&(kind, id)),
                "missing generated {kind}.{}",
                decl.name
            );
        }
    }
    assert!(seen.is_empty());
}

#[test]
fn generated_fields_distinguish_same_name_receivers_and_share_the_dynamic_slot() {
    use fields::{calendar, double_spin_box, spin_box, standard_table_view, time_picker};
    let mut builder = Node::builder(ItemKind::SpinBox, None);
    assert!(builder.set_field(spin_box::VALUE, 7).unwrap());
    let mut spin = builder.build();
    let first = spin.clone();
    assert_eq!(spin.field(spin_box::VALUE), Some(7i64));
    assert_eq!(spin.field(double_spin_box::VALUE), None);
    assert!(matches!(
        spin.set_field(double_spin_box::VALUE, 5.5),
        Err(PropertyError::Owner { .. })
    ));
    assert!(!spin.try_set_property("value", Value::Int(7)).unwrap());
    assert!(first.shares_storage_with(&spin));
    assert!(spin.edit(|e| e.set_field(spin_box::VALUE, 13)).unwrap());
    assert_eq!(spin.properties.get("value"), Some(PropertyRef::Int(13)));
    assert_eq!(spin.properties.len(), 1);
    assert!(spin.clear_field(spin_box::VALUE).unwrap());
    assert_eq!(spin.field(spin_box::VALUE), None);
    assert_eq!(first.field(spin_box::VALUE), Some(7));

    let date = crate::Date {
        year: 2024,
        month: 2,
        day: 29,
    };
    let mut cal = Node::new(ItemKind::Calendar, None);
    assert!(cal.set_field(calendar::DATE, date).unwrap());
    let saved = cal.clone();
    assert_eq!(cal.field(calendar::DATE), Some(&date));
    assert!(!cal.try_set_property("date", Value::Date(date)).unwrap());
    assert!(saved.shares_storage_with(&cal));
    let mut clock = Node::new(ItemKind::TimePicker, None);
    assert!(
        clock
            .set_field(time_picker::TIME, crate::Time::default())
            .unwrap()
    );
    assert_eq!(
        clock.field(time_picker::TIME),
        Some(&crate::Time::default())
    );

    let mut table = Node::new(ItemKind::StandardTableView, None);
    let wrong = crate::RecordList::new("DifferentRow", vec![]);
    let before = table.clone();
    assert!(matches!(
        table.set_field(standard_table_view::COLUMNS_MODEL, wrong.clone()),
        Err(PropertyError::Type { .. })
    ));
    assert!(matches!(
        table.try_set_property("columns-model", Value::RecordList(wrong)),
        Err(PropertyError::Type { .. })
    ));
    assert!(before.shares_storage_with(&table));
    assert!(size_of::<Entry>() <= 24);
}

#[test]
fn unknown_read_only_and_resource_inputs_do_not_silently_disappear() {
    use crate::InputField;
    let mut label = Node::new(ItemKind::Label, None);
    let saved = label.clone();
    let undeclared = InputField::resolve(ItemKind::Label, PropertyId::EDITABLE);
    assert!(matches!(
        undeclared.write(&mut label, true.into()),
        Err(PropertyError::Unknown { .. })
    ));
    assert!(matches!(
        InputField::for_binding(None, PropertyId::WIDTH).write(&mut label, 1i64.into()),
        Err(PropertyError::Type { .. })
    ));
    assert!(saved.shares_storage_with(&label));
    let mut view = Node::new(ItemKind::SceneView3D, None);
    let first = view.clone();
    let input = InputField::resolve(view.kind, PropertyId::ENVIRONMENT);
    assert!(matches!(
        input.write(&mut view, Value::String("room".into())),
        Err(PropertyError::Projection { .. })
    ));
    assert!(matches!(
        view.try_set_property("environment", Value::String("room".into())),
        Err(PropertyError::Projection { .. })
    ));
    assert!(first.shares_storage_with(&view));
    let mut user = Node::new(ItemKind::Other("UserCard"), None);
    let snapshot = user.clone();
    assert!(matches!(
        user.try_set_property("width", Value::Bool(true)),
        Err(PropertyError::Type { .. })
    ));
    assert!(snapshot.shares_storage_with(&user));
    assert!(
        user.try_set_property("user-private", Value::Bool(true))
            .unwrap()
    );
    assert!(user.clear_field(fields::spin_box::VALUE).is_err());
    assert_eq!(
        user.properties.get("user-private"),
        Some(PropertyRef::Bool(true))
    );
}
#[test]
fn temporary_names_survive_deferred_edits_and_snapshots_without_interning() {
    let mut root = Node::builder(ItemKind::Window, None)
        .child(
            Node::builder(ItemKind::CustomItem, None)
                .try_property(&format!("user-{}", 1), Value::Int(1))
                .unwrap()
                .build(),
        )
        .build();
    let snapshot = root.clone();
    root.edit(|root| {
        root.child(0, |edit| {
            let name = format!("user-{}", 2);
            edit.try_set_property(name.as_str(), Value::String("two".into()))
                .unwrap();
            // The pending operation outlives the name and its caller's buffer.
            drop(name);
        })
    })
    .unwrap();
    let fields = &root.children[0].properties;
    assert_eq!(fields.get("user-1"), Some(PropertyRef::Int(1)));
    assert_eq!(
        fields.get("user-2").and_then(PropertyRef::to_value),
        Some("two".to_owned().into())
    );
    assert_eq!(fields.keys().collect::<Vec<_>>(), ["user-1", "user-2"]);
    assert!(PropertyId::parse("user-2").is_none());
    assert_eq!(snapshot.children[0].properties.len(), 1);
    let current = root.clone();
    root.edit(|e| {
        e.child(0, |child| {
            assert!(
                !child
                    .try_set_property(&format!("user-{}", 2), "two".to_owned().into())
                    .unwrap()
            );
        })
    });
    assert!(root.shares_storage_with(&current));
    root.children_mut()[0].retain_properties(|key, _| key == "user-2");
    assert_eq!(
        root.children[0].properties.keys().collect::<Vec<_>>(),
        ["user-2"]
    );
    assert_eq!(current.children[0].properties.len(), 2);

    let mut rect = Node::new(ItemKind::Rectangle, None);
    let error = rect
        .try_set_property(format!("unknown-{}", 7).as_str(), Value::Int(7))
        .unwrap_err();
    assert!(error.to_string().contains("Rectangle.unknown-7"));
    assert!(
        rect.try_set_property(&String::from("width"), Length(3.).into())
            .unwrap()
    );
    assert_eq!(
        rect.field(fields::rectangle::WIDTH),
        Some(Length(3.).into())
    );
}

#[test]
fn dynamic_and_compiled_writes_prepare_brush_and_model_inputs_identically() {
    use crate::{Brush, Color, VecModel};
    let mut scene = Node::new(ItemKind::Rectangle, None);
    let mut fast = scene.clone();
    let brush = Brush::Solid(Color(0x425777ff));
    assert!(
        scene
            .try_set_property("background", Value::Brush(brush.clone()))
            .unwrap()
    );
    assert!(fast.bind_field(fields::rectangle::BACKGROUND, brush));
    assert_eq!(scene.properties, fast.properties);
    let snapshot = scene.clone();
    assert!(
        !scene
            .try_set_property("background", Value::Color(Color(0x425777ff)))
            .unwrap()
    );
    assert!(snapshot.shares_storage_with(&scene));

    let mut field = Node::new(ItemKind::SearchField, None);
    let mut compiled = field.clone();
    let labels = VecModel::from(vec![String::from("A")]);
    field
        .try_set_property("suggestions", Value::StringModel(labels.clone()))
        .unwrap();
    compiled.bind_field(fields::search_field::SUGGESTIONS, labels.clone());
    labels.set_row(0, "B".into());
    assert_eq!(field.properties, compiled.properties);
    assert!(
        matches!(field.properties.get("suggestions"),Some(PropertyRef::StringList(v)) if v==&["A".to_owned()])
    );
}

#[test]
fn a_generated_binding_accepts_only_its_materialized_receiver() {
    let mut view = Node::new(ItemKind::TableView, None);
    let mut label = Node::new(ItemKind::Label, None);
    let before = label.clone();
    let field = fields::standard_table_view::MULTI_SELECT;
    assert!(view.bind_field(field, true));
    assert!(view.boolean("multi-select", false));
    assert!(!label.bind_field(field, true));
    assert!(before.shares_storage_with(&label));
    let err = InputField::for_binding(
        Some(ItemKind::StandardTableView),
        PropertyId::parse("columns-model").unwrap(),
    )
    .write(&mut view, Value::Bool(true))
    .unwrap_err()
    .to_string();
    assert!(err.contains("StandardTableView.columns-model"), "{err}");
}
#[test]
fn failed_dynamic_batches_do_not_publish_a_prefix_or_remove_outputs() {
    let mut builder = Node::builder(ItemKind::ComboBox, None);
    assert!(
        builder
            .try_set_properties([
                ("editable", Value::Bool(true)),
                ("current-index", Value::Int(3))
            ])
            .unwrap()
    );
    let mut node = builder.build();
    let first = node.clone();
    assert!(matches!(
        node.try_set_properties([
            ("editable", Value::Bool(false)),
            ("current-index", Value::Bool(false))
        ]),
        Err(PropertyError::Type { .. })
    ));
    assert!(matches!(
        node.try_clear_property("current-text"),
        Err(PropertyError::ReadOnly { .. })
    ));
    assert!(first.shares_storage_with(&node));
    let mut outer = Node::builder(ItemKind::Window, None).child(node).build();
    let saved = outer.clone();
    outer.edit(|root| {
        root.child(0, |edit| {
            assert!(matches!(
                edit.try_set_properties([("editable", false.into()), ("no-field", 1i64.into())]),
                Err(PropertyError::Unknown { .. })
            ));
        })
    });
    assert!(outer.shares_storage_with(&saved));
    outer.edit(|root| {
        root.child(0, |edit| {
            assert!(
                edit.try_set_properties([
                    ("current-index", 2i64.into()),
                    ("current-index", 8i64.into())
                ])
                .unwrap()
            );
            assert!(edit.try_clear_property("editable").unwrap());
            assert!(!edit.try_clear_property("editable").unwrap());
        })
    });
    assert_eq!(
        outer.children[0].field(fields::combo_box::CURRENT_INDEX),
        Some(8)
    );
    assert_eq!(first.field(fields::combo_box::CURRENT_INDEX), Some(3));
    let mut other = Node::new(ItemKind::Other("Other"), None);
    let snapshot = other.clone();
    assert!(
        other
            .try_set_properties([("local", 1i64.into()), ("width", Value::Int(100))])
            .is_err()
    );
    let field = InputField::resolve(ItemKind::Other("Source"), PropertyId::WIDTH);
    assert!(matches!(
        field.write(&mut other, Length(24.).into()),
        Err(PropertyError::Owner { .. })
    ));
    assert!(other.shares_storage_with(&snapshot));
}
#[test]
fn compatible_transfer_and_prepared_literals_use_the_actual_owner() {
    let input = Node::builder(ItemKind::SpinBox, None)
        .input(PropertyId::VALUE, 7i64)
        .input(PropertyId::WIDTH, Length(130.));
    let original = input.build();
    let copied = Node::builder(ItemKind::DoubleSpinBox, None)
        .inputs_from(&original)
        .build();
    assert_eq!(
        copied.field(fields::double_spin_box::WIDTH),
        Some(Length(130.).into())
    );
    assert!(!copied.properties.contains_key(PropertyId::VALUE));
    let prepared = Node::builder(ItemKind::SpinBox, None)
        .inputs_from(&original)
        .into_inputs();
    let mut candidate = copied.clone();
    assert_eq!(
        candidate.apply_literals(&prepared),
        Err(ItemMismatch {
            expected: ItemKind::SpinBox,
            actual: ItemKind::DoubleSpinBox
        })
    );
    assert!(candidate.shares_storage_with(&copied));
    let mut matched = Node::new(ItemKind::SpinBox, None);
    matched.apply_literals(&prepared).unwrap();
    assert_eq!(matched.properties, original.properties);
}
