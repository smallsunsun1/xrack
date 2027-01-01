//! CPU-only lookup benchmark. Build in opt mode and compare repeated runs
//! on the same machine. Functional checks run in the normal test targets.
use std::{hint::black_box, time::Instant};
use xrack_runtime::{Color, ItemKind, Length, Node, PropertyId};

fn measure<T>(label: &str, mut lookup: impl FnMut(usize) -> T) {
    const COUNT: usize = 120_000;
    for i in 0..2048 {
        black_box(lookup(i));
    }
    let mut elapsed = [0u128; 5];
    for ns in &mut elapsed {
        let start = Instant::now();
        for i in 0..COUNT {
            black_box(lookup(black_box(i)));
        }
        *ns = start.elapsed().as_nanos();
    }
    elapsed.sort_unstable();
    println!("{label} {:.2} ns/op", elapsed[2] as f64 / COUNT as f64);
}

#[test]
fn item_property_lookup() {
    let ids = [
        PropertyId::WIDTH,
        PropertyId::HEIGHT,
        PropertyId::X,
        PropertyId::Y,
        PropertyId::OPACITY,
        PropertyId::BACKGROUND,
        PropertyId::VISIBLE,
        PropertyId::TEXT,
    ];
    let mut node = Node::builder(ItemKind::Button, None)
        .input(PropertyId::WIDTH, Length(100.))
        .input(PropertyId::HEIGHT, Length(28.))
        .input(PropertyId::X, Length(10.))
        .input(PropertyId::Y, Length(20.))
        .input(PropertyId::OPACITY, 0.75)
        .input(PropertyId::BACKGROUND, Color(0x112233ff))
        .input(PropertyId::VISIBLE, true)
        .input(PropertyId::TEXT, "Press")
        .build();
    assert_eq!(node.properties.len(), ids.len());
    assert!(ids.iter().all(|id| node.properties.contains_key(*id)));
    measure("node_id", |i| node.properties.get(ids[i % ids.len()]));
    measure("node_name", |i| {
        node.properties.get(ids[i % ids.len()].name())
    });
    measure("presence_empty", |_| {
        (
            black_box(&node.properties).has_anchors(),
            black_box(&node.properties).has_transform(),
        )
    });
    node.write_input(PropertyId::ANCHOR_TOP, "parent.top");
    node.write_input(PropertyId::TRANSFORM_ROTATION, 1.0);
    measure("presence_set", |_| {
        (
            black_box(&node.properties).has_anchors(),
            black_box(&node.properties).has_transform(),
        )
    });
    let mut custom = Vec::new();
    for size in [4, 64, 256] {
        for i in custom.len()..size {
            let name: &'static str = Box::leak(format!("custom-{i:03}").into_boxed_str());
            node.write_input(name, i as i64);
            custom.push(name);
        }
        measure(&format!("custom_{size}"), |i| {
            node.properties.get(custom[i % size])
        });
        measure(&format!("custom_miss_{size}"), |_| {
            node.properties.get(black_box("not-in-this-view"))
        });
    }
    for kind in [
        ItemKind::Timer,
        ItemKind::Button,
        ItemKind::TableView,
        ItemKind::SceneView3D,
    ] {
        let decl = kind.declaration();
        let mut names: Vec<_> = decl.properties().map(|p| p.name).collect();
        let ids: Vec<_> = names
            .iter()
            .map(|name| PropertyId::parse(name).unwrap())
            .collect();
        if !ids.is_empty() {
            measure(&format!("{}_id", kind.name()), |i| {
                decl.property_by_id(ids[i % ids.len()])
            });
        }
        names.push("not-in-this-view");
        measure(kind.name(), |i| decl.property(names[i % names.len()]));
    }
}
