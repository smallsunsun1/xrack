use super::*;
use xrack_ecs::{AssetRef, Component, EntityRef, Reflect, Registry};

#[derive(Default, Component, Reflect, Clone)]
struct Link {
    target: EntityRef,
    amount: i32,
}
#[derive(Default, Component, Reflect, Clone)]
struct Mesh {
    model: AssetRef,
    tint: u8,
}

#[test]
fn selective_promotion_remaps_links_preserves_overrides_and_detects_stale_rows()
-> Result<(), Box<dyn std::error::Error>> {
    let mut registry = Registry::default();
    registry.register::<Link>("Link")?;
    let mut map = WorldMap::new([10, 10], [16, 16])?;
    let a = map.place("actor", [10, 10])?;
    let b = map.place("target", [15, 20])?;
    let c = map.place("target", [18, 25])?;
    map.set_components(
        a,
        [(
            "Link".into(),
            [
                ("target".into(), b.to_string()),
                ("amount".into(), "10".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    let key = map.capture_registered("set".into(), &[a, b, c], &registry)?;
    let other = map.instantiate(key, [50, 60])?;
    let third = map.instantiate(key, [100, 100])?;
    let change = |m: &mut WorldMap, id: u32, path: &str, value: String| -> io::Result<()> {
        let mut data = m.scene.components(id).unwrap().clone();
        data.get_mut("Link").unwrap().insert(path.into(), value);
        m.set_components(id, data)
    };
    change(&mut map, a, "target", c.to_string())?;
    change(&mut map, a, "amount", "15".into())?;
    change(&mut map, third[0], "amount", "25".into())?;
    map.get_mut(b).unwrap().at = [17, 23];
    map.get_mut(other[1]).unwrap().at[1] += 4;
    let [ox, oz] = map.get_mut(other[1]).unwrap().at;
    let rows = map.prefab_overrides(a)?;
    assert_eq!(rows.len(), 4);
    let pick = |key: OverrideKey| rows.iter().find(|r| r.key == key).unwrap();
    let field = |key: &str| OverrideKey::Field {
        component: "Link".into(),
        field: key.into(),
    };
    map.resolve_override(pick(field("target")), true, &registry)?;
    assert_eq!(
        map.scene.components(other[0]).unwrap()["Link"]["target"],
        other[2].to_string()
    );
    assert_eq!(
        map.scene.components(other[0]).unwrap()["Link"]["amount"],
        "10"
    );
    assert!(
        map.resolve_override(pick(field("target")), true, &registry)
            .is_err()
    );
    map.resolve_override(pick(field("amount")), true, &registry)?;
    assert_eq!(
        map.scene.components(third[0]).unwrap()["Link"]["amount"],
        "25"
    );
    map.resolve_override(pick(OverrideKey::OffsetX), true, &registry)?;
    map.resolve_override(pick(OverrideKey::OffsetZ), false, &registry)?;
    assert_eq!(map.get_mut(other[1]).unwrap().at, [ox + 2, oz]);
    assert_eq!(map.get_mut(b).unwrap().at, [17, 20]);
    assert!(map.prefab_overrides(a)?.is_empty());
    let mut copy = WorldMap::from_tiled(&map.to_tiled()?)?;
    let new = copy.instantiate(key, [70, 30])?;
    assert_eq!(
        copy.scene.components(new[0]).unwrap()["Link"]["target"],
        new[2].to_string()
    );
    Ok(())
}

#[test]
fn arrangement_preserves_child_offsets_and_validates_the_entire_move() -> io::Result<()> {
    use PlacementEdit::*;
    let mut map = WorldMap::new([10, 10], [16, 16])?;
    let a = map.place("root", [35, 30])?;
    let b = map.place("child", [40, 34])?;
    let c = map.place("root", [80, 80])?;
    let d = map.place("root", [110, 120])?;
    map.reparent(b, Some(a))?;
    map.capture_prefab("pair".into(), &[a, b])?;
    map.arrange(&[a, b, c, d], d, DistributeX)?;
    assert_eq!(map.get_mut(c).unwrap().at, [73, 80]);
    map.arrange(&[a, b, c], c, AlignX)?;
    assert_eq!(map.get_mut(b).unwrap().at, [78, 34]);
    assert!(map.prefab_overrides(b)?.is_empty());
    let saved = map.clone();
    assert!(map.arrange(&[a, b, c, d], a, Translate([60, 0])).is_err());
    assert!(map.arrange(&[a, b], b, ParentToActive).is_err());
    assert_eq!(map, saved);
    map.arrange(&[a, b, c, d], c, ParentToActive)?;
    assert_eq!(map.scene.parent_id(b), Some(a));
    assert_eq!(map.scene.parent_id(a), Some(c));
    assert_eq!(map.scene.parent_id(d), Some(c));
    assert_eq!(map.objects, saved.objects);
    Ok(())
}

#[test]
fn model_replacement_updates_default_and_implicit_bindings_without_reclassifying()
-> Result<(), Box<dyn std::error::Error>> {
    let mut reg = Registry::default();
    reg.register::<Mesh>("Mesh")?;
    let mut map = WorldMap::new([20, 20], [16, 16])?;
    let a = map.place("crate.obj", [10, 10])?;
    let b = map.place("tower", [20, 20])?;
    map.set_components(
        b,
        [(
            "Mesh".into(),
            [
                ("model".into(), "crate.obj".into()),
                ("tint".into(), "11".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    let i = map.capture_registered("sample".into(), &[a, b], &reg)?;
    map.scene
        .foliage_meshes
        .insert(crate::foliage::Species::Fir, "crate.obj".into());
    let saved = map.clone();
    assert!(
        map.replace_model(&reg, ("Mesh", "model"), "crate.obj", "../bad")
            .is_err()
    );
    assert_eq!(map, saved);
    let result = map.replace_model(&reg, ("Mesh", "model"), "crate.obj", "next.obj")?;
    assert_eq!(
        (
            result.objects.len(),
            result.parts.len(),
            result.layers.len()
        ),
        (2, 2, 1)
    );
    assert_eq!(map.objects[0].kind, "crate.obj");
    assert!(map.prefab_overrides(a)?.is_empty());
    let next = map.instantiate(i, [50, 50])?;
    assert_eq!(
        map.scene.components(next[0]).unwrap()["Mesh"]["model"],
        "next.obj"
    );
    assert_eq!(map.scene.components(next[1]).unwrap()["Mesh"]["tint"], "11");
    Ok(())
}

#[test]
fn nested_templates_reinstantiate_independent_members_at_three_depths()
-> Result<(), Box<dyn std::error::Error>> {
    let registry = Registry::default();
    let mut map = WorldMap::new([12, 12], [20, 20])?;
    let a = map.place("street", [40, 40])?;
    let b = map.place("house", [60, 70])?;
    let c = map.place("window", [70, 85])?;
    let d = map.place("frame", [75, 90])?;
    for (child, parent) in [(b, a), (c, b), (d, c)] {
        map.reparent(child, Some(parent))?
    }
    let window = map.capture_hierarchy("window".into(), c, &registry)?;
    let house = map.capture_hierarchy("house".into(), b, &registry)?;
    let street = map.capture_hierarchy("street".into(), a, &registry)?;
    assert_eq!(map.scene.prefabs[house].nested_count(), 1);
    assert_eq!(map.scene.prefabs[street].nested_count(), 1);
    let mut map = WorldMap::from_tiled(&map.to_tiled()?)?;
    let copy = map.instantiate(street, [100, 100])?;
    assert_eq!(copy.len(), 1);
    assert_eq!(map.scene.instances.len(), 6);
    let ids = map
        .hierarchy()
        .into_iter()
        .skip(4)
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 4);
    assert_eq!(map.scene.parent(ids[1]).unwrap().prefab(), house);
    assert_eq!(map.scene.parent(ids[2]).unwrap().prefab(), window);
    assert_eq!(map.get_mut(ids[3]).unwrap().at, [135, 150]);
    map.get_mut(d).unwrap().at[0] += 3;
    map.apply_registered(c, &registry)?;
    assert_eq!(map.get_mut(ids[3]).unwrap().at, [138, 150]);
    let before = map.clone();
    assert!(map.instantiate(street, [220, 230]).is_err());
    assert_eq!(map, before);
    map.scene.prefabs[house].nested[0].prefab = street;
    assert!(map.validate().is_err());
    Ok(())
}

#[test]
fn derived_templates_inherit_fields_and_symbolic_links_across_generations()
-> Result<(), Box<dyn std::error::Error>> {
    let mut r = Registry::default();
    r.register::<Link>("Link")?;
    let mut m = WorldMap::new([100, 100], [10, 10])?;
    let a = m.place("a", [40, 40])?;
    let b = m.place("b", [50, 60])?;
    let set = |map: &mut WorldMap, id: u32, target: u32, n: i32| {
        map.set_components(
            id,
            [(
                "Link".into(),
                [
                    ("target".into(), target.to_string()),
                    ("amount".into(), n.to_string()),
                ]
                .into(),
            )]
            .into(),
        )
    };
    set(&mut m, a, b, 1)?;
    let base = m.capture_registered("Base".into(), &[a, b], &r)?;
    let v = m.instantiate(base, [100, 90])?;
    set(&mut m, v[0], v[1], 7)?;
    let variant = m.create_prefab_variant(v[0], "Blue", &r)?;
    let d = m.instantiate(variant, [150, 120])?;
    let deep = m.create_prefab_variant(d[1], "Dark", &r)?;
    let other = m.instantiate(variant, [200, 150])?;
    set(&mut m, other[0], other[1], 42)?;
    set(&mut m, a, a, 12)?;
    m.apply_registered(a, &r)?;
    for ids in [&v, &d, &other] {
        let record = &m.scene.components(ids[0]).unwrap()["Link"];
        assert_eq!(record["target"], ids[0].to_string());
        assert_eq!(
            record["amount"],
            if ids[0] == other[0] { "42" } else { "7" }
        );
    }
    m.reset_variant(variant)?;
    assert_eq!(m.scene.components(d[0]).unwrap()["Link"]["amount"], "12");
    assert_eq!(
        m.scene.components(other[0]).unwrap()["Link"]["amount"],
        "42"
    );
    let mut roundtrip = WorldMap::from_tiled(&m.to_tiled()?)?;
    let new = roundtrip.instantiate(deep, [330, 330])?;
    assert_eq!(
        roundtrip.scene.components(new[0]).unwrap()["Link"]["target"],
        new[0].to_string()
    );
    roundtrip.scene.prefabs[base].base = Some(deep);
    assert!(roundtrip.validate().is_err());
    Ok(())
}
