use super::*;

#[test]
fn refresh_reuses_large_binary_leaves_and_repairs_the_impact_tree() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let write = |file: &str, content: &str| fs::write(root.join(file), content).unwrap();
    fs::create_dir(root.join("modules")).unwrap();
    write(
        "walk.xrstage",
        r#"{"casts":[{"id":"pulse","skill":"hit.xrskill"}]}"#,
    );
    write("hit.xrskill", r#"{"graph":"spark.xrvfx"}"#);
    write(
        "spark.xrvfx",
        r#"{"imports":{"arrow":"modules/bow.xrvfxlib"}}"#,
    );
    write(
        "modules/bow.xrvfxlib",
        r#"{"imports":{"beam":"trail.xrvfxlib"}}"#,
    );
    fs::File::create(root.join("movie.mp4"))
        .unwrap()
        .set_len(96 << 20)
        .unwrap();
    for i in 0..640 {
        write(&format!("{i:04}.png"), "unread pixels");
    }
    let old = Index::scan(root, None)?;
    assert_eq!(old.entries.len(), 646);
    assert!(old.entries["trail.xrvfxlib"].missing);
    assert!(old.entries["walk.xrstage"].problem.is_some());
    assert_eq!(
        old.trace("trail.xrvfxlib", true)["walk.xrstage"],
        (4, "hit.xrskill".into())
    );
    assert!(old.file("trail.xrvfxlib").is_err());
    assert!(old.file("../outside").is_err());
    assert_eq!(old.entries["movie.mp4"].bytes, 96 << 20);
    write("trail.xrvfxlib", "{}");
    let next = Index::scan(root, Some(&old))?;
    assert_eq!(next.reused, 645);
    assert_eq!(next.refreshed, 1);
    assert!(next.entries.values().all(|v| v.problem.is_none()));
    assert!(next.file("trail.xrvfxlib")?.is_file());
    write(
        "trail.xrvfxlib",
        r#"{"imports":{"self":"modules/bow.xrvfxlib"}}"#,
    );
    let cycle = Index::scan(root, Some(&next))?;
    assert_eq!(cycle.refreshed, 1);
    assert!(
        cycle.entries["walk.xrstage"]
            .problem
            .as_ref()
            .unwrap()
            .contains("cycle")
    );
    assert_eq!(cycle.trace("walk.xrstage", false).len(), 4);
    fs::remove_file(root.join("hit.xrskill")).unwrap();
    let removed = Index::scan(root, Some(&cycle))?;
    assert!(removed.entries["hit.xrskill"].missing);
    assert_eq!(removed.entries["spark.xrvfx"].users.len(), 0);
    assert!(removed.trace("hit.xrskill", false).is_empty());
    Ok(())
}
#[test]
fn sprite_material_map_and_light_pages_keep_relative_edges_without_escaping() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("maps")).unwrap();
    for (file, data) in [
        (
            "ship.xrsprite",
            r#"{"source":"ship.psd","recipe":{"layers":{"a":{"material_file":"wood.xrm2d"}}}}"#,
        ),
        ("wood.xrm2d", r#"{"normal":"n.png","emission":"glow.png"}"#),
        ("maps/land.tmj", r#"{"tilesets":[{"source":"tiles.tsj"}]}"#),
        ("maps/tiles.tsj", r#"{"image":"../n.png"}"#),
        (
            "zone.xrworld",
            r#"{"chunks":[[[1,-1],"a.xrchunk"]],"atlas":"z.xratlas","light_map":"a.xrlight","irradiance":[{"file":"b.xrlight"}]}"#,
        ),
        ("z.xratlas", r#"{"pages":[{"file":"n.png","size":[4,4]}]}"#),
        ("bad.xrm2d", r#"{"opacity":"../escape.png"}"#),
        ("truncated.xratlas", "{"),
        ("n.png", "pixels"),
        ("ship.psd", "art"),
        ("glow.png", "mask"),
    ] {
        fs::write(root.join(file), data).unwrap();
    }
    let index = Index::scan(root, None)?;
    assert_eq!(index.trace("n.png", true).len(), 6);
    assert!(index.entries["ship.xrsprite"].problem.is_none());
    assert!(index.entries["maps/land.tmj"].problem.is_none());
    assert!(index.entries["truncated.xratlas"].problem.is_some());
    assert!(index.entries["bad.xrm2d"].problem.is_some());
    assert_eq!(index.entries["zone.xrworld"].dependencies.len(), 4);
    assert!(index.entries["b.xrlight"].missing);
    assert!(!index.entries.contains_key("../escape.png"));
    Ok(())
}

#[test]
fn project_copy_preserves_shared_inputs_rejects_stale_files_and_leaves_no_partial_bundle()
-> Result<()> {
    let folder = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let root = folder.path();
    fs::create_dir(root.join("glow")).unwrap();
    for (name, data) in [
        ("a.xrskill", r#"{"graph":"glow/main.xrvfx"}"#),
        ("b.xrskill", r#"{"graph":"glow/main.xrvfx"}"#),
        (
            "glow/main.xrvfx",
            r#"{"imports":{"sparks":"sparks.xrvfxlib"}}"#,
        ),
        ("glow/main.xrvfx.layout", "positions"),
        ("glow/sparks.xrvfxlib", "{}"),
        ("other.png", "not selected"),
        ("broken.xrsprite", r#"{"source":"lost.psd","recipe":{}}"#),
    ] {
        fs::write(root.join(name), data).unwrap();
    }
    let index = Index::scan(root, None)?;
    let selection = ["a.xrskill".to_string(), "b.xrskill".to_string()].into();
    assert_eq!(index.selection(&selection)?.files.len(), 5);
    let path = target.path();
    assert!(
        index
            .copy_selection(&["broken.xrsprite".into()].into(), path, |_| Ok(()))
            .is_err()
    );
    assert!(
        index
            .copy_selection(&["../outside".into()].into(), path, |_| Ok(()))
            .is_err()
    );
    assert!(
        index
            .copy_selection(&selection, path, |n| if n == 3 {
                Err("Abort".into())
            } else {
                Ok(())
            })
            .is_err()
    );
    assert_eq!(fs::read_dir(path).unwrap().count(), 0);
    let result = index.copy_selection(&selection, path, |_| Ok(()))?;
    let receipt = result.join(".xrack-selection.json");
    assert_eq!(index.read_selection(&receipt)?, selection);
    assert_eq!(Index::scan(&result, None)?.entries.len(), 5);
    assert!(!result.join("other.png").exists());
    assert!(result.join("glow/main.xrvfx.layout").exists());
    let again = index.copy_selection(&selection, path, |_| Ok(()))?;
    assert_ne!(result, again);
    let source = root.join("a.xrskill");
    let prior = fs::read(&source).unwrap();
    let copied = index.copy_selection(&selection, path, |i| {
        if i == 4 {
            fs::write(&source, "now stale").unwrap();
        }
        Ok(())
    });
    assert!(copied.is_err());
    assert_eq!(fs::read_dir(path).unwrap().count(), 2);
    assert_eq!(fs::read(result.join("a.xrskill")).unwrap(), prior);
    assert!(index.copy_selection(&selection, path, |_| Ok(())).is_err());
    Ok(())
}

#[test]
fn json_maps_have_tile_dependencies_and_plain_json_stays_a_leaf() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    for (name, data) in [
        (
            "shore.json",
            r#"{"type":"map","tilesets":[{"source":"coast.json"}]}"#,
        ),
        (
            "coast.json",
            r#"{"type":"tileset","tiledversion":"1.10.2","image":"shore.png"}"#,
        ),
        (
            "plain.json",
            r#"{"image":"unknown.png","layers":[{"source":"other"}]}"#,
        ),
        ("shore.png", "external"),
    ] {
        fs::write(dir.path().join(name), data).unwrap();
    }
    let next = Index::scan(dir.path(), None)?;
    assert_eq!(next.entries.len(), 4);
    assert!(next.entries["shore.json"].manifest());
    assert!(!next.entries["plain.json"].manifest());
    assert_eq!(next.trace("shore.png", true).len(), 2);
    assert_eq!(Index::scan(dir.path(), Some(&next))?.reused, 4);
    Ok(())
}
