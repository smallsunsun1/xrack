//! CPU-only lookup benchmark. Build in opt mode and compare repeated runs
//! on the same machine. Functional checks run in the normal test targets.
use std::{hint::black_box, time::Instant};
use xrack_runtime::{ItemKind, NodeProperties, PropertyId, Value};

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
    let mut values = NodeProperties::default();
    for id in ids {
        values.insert(id, Value::Bool(true));
    }
    measure("node_id", |i| values.get(ids[i % ids.len()]));
    measure("node_name", |i| values.get(ids[i % ids.len()].name()));
    measure("presence_empty", |_| {
        (
            black_box(&values).has_anchors(),
            black_box(&values).has_transform(),
        )
    });
    values.insert(PropertyId::ANCHOR_TOP, Value::Bool(true));
    values.insert(PropertyId::TRANSFORM_ROTATION, Value::Float(1.0));
    measure("presence_set", |_| {
        (
            black_box(&values).has_anchors(),
            black_box(&values).has_transform(),
        )
    });
    let mut custom = Vec::new();
    for size in [4, 64, 256] {
        for i in custom.len()..size {
            let name: &'static str = Box::leak(format!("custom-{i:03}").into_boxed_str());
            values.insert(name, Value::Int(i as i64));
            custom.push(name);
        }
        measure(&format!("custom_{size}"), |i| values.get(custom[i % size]));
        measure(&format!("custom_miss_{size}"), |_| {
            values.get(black_box("not-in-this-view"))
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
