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

#[test]
fn import_merges_into_an_existing_project_reuses_identical_files_and_rejects_conflicts()
-> Result<()> {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    fs::write(a.path().join("burst.xrskill"), r#"{"graph":"cast.xrvfx"}"#).unwrap();
    fs::write(a.path().join("cast.xrvfx"), "{}").unwrap();
    fs::write(a.path().join("cast.xrvfx.layout"), "layout").unwrap();
    fs::write(b.path().join("keep.txt"), "unchanged").unwrap();
    let from = Index::scan(a.path(), None)?;
    let to = Index::scan(b.path(), None)?;
    let marked = ["burst.xrskill".to_string()].into();
    let mut txn = to.preview_import(&from, &marked, "fx/hero")?;
    assert_eq!(txn.summary().changes(), 3);
    assert!(!b.path().join("fx").exists());
    assert!(txn.commit(|_| Err("cancel".into())).is_err());
    assert!(!b.path().join("fx").exists());
    txn.commit(|_| Ok(()))?;
    let active = Index::scan(b.path(), None)?;
    assert!(active.entries["fx/hero/burst.xrskill"].problem.is_none());
    let same = active.preview_import(&from, &marked, "fx/hero")?;
    assert_eq!(same.summary().changes(), 0);
    assert_eq!(same.summary().files.len(), 3);
    txn.undo(|_| Ok(()))?;
    assert!(!b.path().join("fx").exists());
    txn.commit(|_| Ok(()))?;
    fs::write(b.path().join("fx/hero/cast.xrvfx"), "different").unwrap();
    assert!(txn.undo(|_| Ok(())).is_err());
    assert!(active.preview_import(&from, &marked, "fx/hero").is_err());
    assert!(
        active
            .preview_import(&from, &marked, "../external")
            .is_err()
    );
    assert!(b.path().join("fx/hero/burst.xrskill").is_file());
    assert_eq!(fs::read(b.path().join("keep.txt")).unwrap(), b"unchanged");
    Ok(())
}

#[test]
fn repair_handles_nested_libraries_tiled_xml_and_preserves_unrelated_names() -> Result<()> {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    fs::create_dir(root.join("new")).unwrap();
    fs::create_dir(root.join("old")).unwrap();
    let write = |k: &str, v: &str| fs::write(root.join(k), v).unwrap();
    write("new/wave.xrvfxlib", "{}");
    write("new/glow.png", "pixels");
    write(
        "beam.xrvfx",
        r#"{"imports":{"template":"old/template.xrvfxlib"}}"#,
    );
    let original = r#"{"imports":{"wave":"wave.xrvfxlib"},"note":"wave.xrvfxlib"}"#;
    write("old/template.xrvfxlib", original);
    write(
        "old/map.tmj",
        r#"{"layers":[{"image":"glow.png","name":"glow.png"}]}"#,
    );
    write(
        "old/shell.tsx",
        r#"<tileset name="glow.png" tilewidth="2" tileheight="2" tilecount="1" columns="1"><!-- glow.png --><image source="glow.png" width="2" height="2"/></tileset>"#,
    );
    let snapshot = Index::scan(root, None)?;
    let fixes = snapshot.suggest(&["wave.xrvfxlib".to_owned(), "old/glow.png".into()].into())?;
    assert_eq!(fixes.len(), 2);
    let mut stage = snapshot.preview_repair(&fixes)?;
    assert_eq!(stage.summary().changes(), 3);
    assert_eq!(
        fs::read_to_string(root.join("old/template.xrvfxlib")).unwrap(),
        original
    );
    stage.commit(|_| Ok(()))?;
    let text = fs::read_to_string(root.join("old/shell.tsx")).unwrap();
    assert!(text.contains("<!-- glow.png -->") && text.contains("source=\"../new/glow.png\""));
    let file = |k: &str| {
        serde_json::from_slice::<serde_json::Value>(&fs::read(root.join(k)).unwrap()).unwrap()
    };
    assert_eq!(file("old/map.tmj")["layers"][0]["name"], "glow.png");
    assert_eq!(file("old/map.tmj")["layers"][0]["image"], "../new/glow.png");
    assert_eq!(
        file("old/template.xrvfxlib")["imports"]["wave"],
        "new/wave.xrvfxlib"
    );
    assert_eq!(file("old/template.xrvfxlib")["note"], "wave.xrvfxlib");
    assert!(
        Index::scan(root, None)?.entries["beam.xrvfx"]
            .problem
            .is_none()
    );
    stage.undo(|_| Ok(()))?;
    assert_eq!(
        fs::read_to_string(root.join("old/template.xrvfxlib")).unwrap(),
        original
    );
    write("new/glow.png", "stale");
    assert!(stage.commit(|_| Ok(())).is_err());
    assert_eq!(
        fs::read_to_string(root.join("old/template.xrvfxlib")).unwrap(),
        original
    );
    Ok(())
}

#[test]
fn recook_shared_sources_publishes_once_with_external_pages_and_can_undo() -> Result<()> {
    use crate::atelier::art::{Bundle, Project};
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let texture = root.join("dot.png");
    let bake = |color: u8| {
        let mut bytes = vec![];
        xrack_assets::write_rgba_png(&mut bytes, [4, 4], &[color, 20, 30, 255].repeat(16)).unwrap();
        fs::write(&texture, bytes).unwrap();
    };
    bake(100);
    let art = Project::open(&texture, Default::default())?;
    for file in ["day.xrsprite", "night.xrsprite"] {
        art.save_document(&root.join(file), "dot.png")?;
    }
    let selection = ["dot.png".to_owned()].into();
    let idx = Index::scan(root, None)?;
    let mut batch = idx.preview_reimport(&selection)?;
    assert_eq!(batch.summary().changes(), 3);
    assert!(!root.join("day.xratlas").exists());
    batch.commit(|_| Ok(()))?;
    let old = Bundle::open(&root.join("day.xratlas"))?.book;
    bake(255);
    let idx = Index::scan(root, None)?;
    let mut update = idx.preview_reimport(&selection)?;
    update.commit(|_| Ok(()))?;
    let changed = Bundle::open(&root.join("night.xratlas"))?.book;
    assert_ne!(old.pages[0].file, changed.pages[0].file);
    update.undo(|_| Ok(()))?;
    assert_eq!(
        old.pages[0].file,
        Bundle::open(&root.join("night.xratlas"))?.book.pages[0].file
    );
    assert!(!root.join(&changed.pages[0].file).exists());
    Ok(())
}

#[test]
fn restoring_a_hashed_page_can_undo_its_original_users_but_never_breaks_a_new_owner() -> Result<()>
{
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let bytes = b"existing artwork";
    let filename = format!("{}.png", xrack_game::content::digest(bytes));
    let material = serde_json::json!({"normal":filename}).to_string();
    fs::write(root.join("coat.xrm2d"), &material).unwrap();
    fs::write(root.join("unpacked.png"), bytes).unwrap();
    fs::write(root.join("incorrect.png"), b"different").unwrap();
    let index = Index::scan(root, None)?;
    assert!(
        index
            .preview_repair(&[(filename.clone(), "incorrect.png".into())].into())
            .is_err()
    );
    let mut restore = index.preview_repair(&[(filename.clone(), "unpacked.png".into())].into())?;
    restore.commit(|_| Ok(()))?;
    assert_eq!(fs::read(root.join(&filename)).unwrap(), bytes);
    restore.undo(|_| Ok(()))?;
    assert!(!root.join(&filename).exists());
    restore.commit(|_| Ok(()))?;
    fs::write(root.join("cloak.xrm2d"), &material).unwrap();
    assert!(restore.undo(|_| Ok(())).is_err());
    assert!(root.join(&filename).is_file());
    Ok(())
}

#[test]
fn late_failure_rolls_back_changed_manifests_in_addition_to_new_files() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("map.tmj"), "{}").unwrap();
    let index = Index::scan(root, None)?;
    let mut change = Transaction::new(&index)?;
    change.revise("map.tmj", b"{}", br#"{"image":"missing.png"}"#)?;
    change.write("textures/cloud.png", b"pixels", false)?;
    change.summary.affected.insert("map.tmj".into());
    assert!(change.commit(|_| Ok(())).is_err());
    assert_eq!(fs::read(root.join("map.tmj")).unwrap(), b"{}");
    assert!(!root.join("textures").exists());
    Ok(())
}
