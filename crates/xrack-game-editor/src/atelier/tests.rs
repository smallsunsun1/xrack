use super::*;
use art::*;
use xrack_game::art2d::*;
use xrack_resources::layered::{Direction, Slice, Tag};

pub(super) fn png(size: [u32; 2], color: [u8; 4]) -> Vec<u8> {
    let mut data = vec![];
    let pixels = color.repeat((size[0] * size[1]) as usize);
    xrack_assets::write_rgba_png(&mut data, size, &pixels).unwrap();
    data
}
fn painted() -> Project {
    let mut project = Project::import(
        &png([8, 6], [48, 192, 223, 255]),
        Recipe {
            automatic_collision: true,
            ..Default::default()
        },
    )
    .unwrap();
    let joint = |name: &str, x: f32| Joint {
        name: name.into(),
        parent: None,
        rest: Transform::trs([x, 0.], 0., [1.; 2]),
        tip: [0., 6.],
    };
    project
        .bind(
            0,
            "image",
            Some([4, 3]),
            vec![joint("root", 0.), joint("wing", 8.)],
            0.1,
        )
        .unwrap();
    project.edit(0, "image").unwrap().sockets.insert(
        "lantern".into(),
        Attachment {
            at: [4., 2.],
            rotation: 0.,
        },
    );
    assert!(
        project
            .paint(
                0,
                "image",
                &BrushStroke::Weight {
                    joint: 1,
                    center: [0.; 2],
                    radius: 5.,
                    amount: 0.55,
                    locked: Default::default()
                }
            )
            .unwrap()
            > 0
    );
    assert!(
        project
            .paint(
                0,
                "image",
                &BrushStroke::Shape {
                    name: "gust".into(),
                    center: [0.; 2],
                    radius: 3.,
                    offset: [1., -1.]
                }
            )
            .unwrap()
            > 0
    );
    project
}
#[test]
fn reimport_rebinds_uv_and_preserves_touched_vertices() {
    let mut project = painted();
    let reference = project.recipe.layers["image"]
        .skin
        .as_ref()
        .unwrap()
        .clone();
    assert!(project.reimport(&[0; 12]).is_err());
    assert_eq!(project.source.size, [8, 6]);
    let data = png([16, 18], [201, 94, 15, 255]);
    let changes = project.reimport(&data).unwrap();
    assert_eq!(changes.retained, 1);
    assert_eq!(changes.resized, ["image"]);
    let dir = tempfile::tempdir().unwrap();
    let edits = dir.path().join("feather.xrsprite");
    std::fs::write(dir.path().join("feather.png"), &data).unwrap();
    project.save_document(&edits, "feather.png").unwrap();
    assert!(project.save_document(&edits, "../feather.png").is_err());
    let bundle = Project::open_document(&edits).unwrap().0.build().unwrap();
    let target = dir.path().join("feather.xratlas");
    let book = bundle.write(&target).unwrap();
    let loaded = Bundle::open(&target).unwrap();
    assert_eq!(book, loaded.book);
    let key = &book.exposures[0].parts[0].sprite;
    let def = &book.sprites[key];
    assert_eq!(def.sockets["lantern"].at, [8., 6.]);
    assert_eq!(def.collision.len(), 1);
    let skin = book.skin(key).unwrap();
    assert_eq!(skin.weights, reference.weights);
    assert_eq!(skin.shapes[0].delta[0], [2., -3.]);
    assert_eq!(skin.mesh.points[0], [-8., -9.]);
    let pose = skin.pose(&skin.rest()).unwrap();
    let result = skin.deform(&pose, &Default::default()).unwrap();
    assert_eq!(result.positions.len(), skin.mesh.points.len());
    for (actual, expected) in result
        .positions
        .iter()
        .flatten()
        .zip(skin.mesh.points.iter().flatten())
    {
        assert!((actual - expected).abs() < 1e-5);
    }
    let image = &loaded.atlas.pages[def.page as usize].pixels;
    assert_eq!(image.get([def.rect[0], def.rect[1]]), [201, 94, 15, 255]);
    assert!(!std::fs::read_to_string(&target).unwrap().contains("rgba"));
    std::fs::write(dir.path().join(&book.pages[0].file), b"bad").unwrap();
    assert!(Bundle::open(&target).is_err());
}

#[test]
fn linked_layers_pack_once_and_play_timed_reverse_ping_pong() {
    let mut project = Project::import(&png([2, 3], [12, 45, 220, 180]), Recipe::default()).unwrap();
    let src = &mut project.source;
    src.frames.resize(3, src.frames[0].clone());
    for (i, f) in src.frames.iter_mut().enumerate() {
        f.millis = 10 * (1 + i as u32);
        f.cels[0].at[0] = i as i32;
    }
    src.tags.push(Tag {
        from: 0,
        to: 2,
        direction: Direction::PingPongReverse,
        repeat: 1,
        name: "glide".into(),
    });
    src.slices.push(Slice {
        name: "pin".into(),
        at: [1, 0],
        pivot: Some([1, 2]),
        frame: 1,
        size: [1, 3],
        center: None,
    });
    let mut book = project.build().unwrap().book;
    assert_eq!(book.sprites.len(), 1);
    for (time, frame) in [
        (0, 2),
        (29, 2),
        (30, 1),
        (49, 1),
        (50, 0),
        (60, 1),
        (81, 1),
        (999, 1),
    ] {
        let (index, exposure) = book.sample("glide", time).unwrap();
        assert_eq!(index, frame);
        assert_eq!(exposure.guides.contains_key("pin"), frame >= 1);
    }
    assert_eq!(book.sample("default", 60).unwrap().0, 0);
    book.pages[0].file = "../external.png".into();
    assert!(book.validate().is_err());
    book.pages[0].file = "ok.png".into();
    book.sprites.get_mut("image@0").unwrap().rect[0] = u32::MAX;
    assert!(book.validate().is_err());
}

#[test]
fn effect_wires_extract_undo_and_layout_round_trip_without_changing_program() -> super::Result<()> {
    use super::graph::{GraphEditor, Page};
    use xrack_game::vfx::*;
    let mut document = GraphEditor::new(EffectGraph {
        emitters: vec![Layer {
            burst: 1,
            ..Default::default()
        }],
        ..Default::default()
    })?;
    let tab = Page::Layer("source".into(), Stage::Spawn);
    let seed = document.insert(&tab, Operation::Pass, vec![Input::scalar(0.5)], [0., 45.])?;
    let half = document.insert(
        &tab,
        Operation::Multiply,
        vec![Input::Socket(seed), Input::scalar(0.5)],
        [160., 45.],
    )?;
    let sum = document.insert(
        &tab,
        Operation::Add,
        vec![Input::Socket(half), Input::scalar(0.1)],
        [320., 45.],
    )?;
    let color = document.insert(
        &tab,
        Operation::Store(Attribute::Color),
        vec![Input::Socket(sum)],
        [480., 45.],
    )?;
    let dirty = document.revision();
    assert!(document.connect(&tab, seed, 0, Input::Socket(sum)).is_err());
    assert!(
        document
            .connect(&tab, seed, 0, Input::Socket(color))
            .is_err()
    );
    assert_eq!(dirty, document.revision());
    let sample = |doc: &GraphEditor| -> super::Result<V4> {
        let mut sim = doc.asset().compile(Limits::default())?.instance();
        sim.step();
        Ok(sim.particles()[0].color())
    };
    assert_eq!(sample(&document)?, [0.35; 4]);
    document.extract(&tab, &[half, sum].into(), sum, "shade")?;
    assert_eq!(sample(&document)?, [0.35; 4]);
    assert_eq!(document.asset().subgraphs["shade"].arguments, ["arg1"]);
    assert!(document.undo()? && document.asset().subgraphs.is_empty());
    assert!(document.redo()?);
    let key = document.asset().source_key()?;
    document.tidy(&tab)?;
    let arranged = document.positions(&tab)?;
    assert!(arranged[&seed][0] < arranged[&sum][0]);
    document.set_position(&tab, seed, [10., 23.])?;
    assert_eq!(document.asset().source_key()?, key);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("glow.xrvfx");
    document.save(&path)?;
    assert!(!document.dirty());
    document.remove(&tab, seed)?;
    assert!(document.dirty());
    assert_eq!(sample(&document)?, [0.1; 4]);
    assert!(document.undo()? && !document.dirty());
    let restored = GraphEditor::open(&path)?;
    assert_eq!(restored.positions(&tab)?[&seed], [10., 23.]);
    assert_eq!(sample(&restored)?, [0.35; 4]);
    Ok(())
}

#[test]
fn debugger_scrubs_external_triggers_across_sparse_frames_and_stops_at_an_impact()
-> super::Result<()> {
    use super::timeline::{Command, PauseOn, Timeline};
    use xrack_game::vfx::*;
    let program = showcase(Space::World).compile(Limits::desktop())?;
    let mut line = Timeline::new(program.clone());
    line.cache(5, 2 << 20);
    line.paused = false;
    line.until = Some(PauseOn::Signal {
        source: Some("comet".into()),
        signal: Signal::Collision,
    });
    let frames = line.play(180)?;
    assert!(frames > 0 && frames < 180 && line.paused);
    assert_eq!(line.stopped, Some(u64::from(frames)));
    let report = line.report();
    assert!(report.stats.collisions > 0);
    assert!(report.events.iter().any(|e| e.signals() & IMPACT != 0));
    assert!(report.custom.contains_key("heat"));
    let event = Event::external(&program, &Signal::Channel("fire".into()), [0., 2., 0.])?;
    line.schedule(12, Command::Trigger(event))?;
    line.schedule(13, Command::Set("wind".into(), [3., 1., 0., 0.]))?;
    line.seek(16)?;
    let reference = line.state().particles().to_vec();
    assert_eq!(line.report().inputs["wind"], [3., 1., 0., 0.]);
    let dir = tempfile::tempdir().unwrap();
    let index = dir.path().join("comet.xrsim");
    let archive = line.export(&index, 30, 10)?;
    assert_eq!(line.cursor(), 16);
    assert_eq!(line.state().particles(), reference);
    let mut other = Timeline::new(program);
    other.load(&index, 16)?;
    assert_eq!(other.state().particles(), reference);
    other.seek(0)?;
    other.seek(16)?;
    assert_eq!(other.state().particles(), reference);
    assert!(line.memory() <= 2 << 20);
    std::fs::write(dir.path().join(&archive.ticks[&10]), b"incomplete").unwrap();
    assert!(other.load(&index, 16).is_err());
    assert_eq!(other.cursor(), 16);
    Ok(())
}

#[cfg(not(feature = "bazel_headless"))]
#[test]
fn cooked_book_mounts_in_the_player_with_shape_and_socket_attachments() -> super::Result<()> {
    use xrack::effects::art::{Actor, Appearance, Artwork};
    let bundle = painted().build()?;
    let dir = tempfile::tempdir().unwrap();
    let index = dir.path().join("wing.xratlas");
    let book = bundle.write(&index)?;
    let mut stage = Artwork::new([128., 96.]);
    let mounted = stage.library(&read(&index, 1 << 20)?, |key| {
        read(&dir.path().join(key), 1 << 20)
    })?;
    let mut actor = Actor::new(10, Transform::trs([30., 16.], 0., [2., 2.]));
    let shape = Appearance {
        shapes: [("gust".into(), 0.3)].into(),
        ..Default::default()
    };
    actor.layers.insert("image".into(), shape);
    assert_eq!(mounted.play(&mut stage, &actor, "default", 0)?, [10]);
    assert_eq!(stage.pick([36., 20.])?, Some(10));
    let frame = book.exposures[0].parts[0].sprite.clone();
    let wardrobe = Library {
        slots: [(
            "glove".to_string(),
            Slot {
                bone: "wing".into(),
                socket: Some("lantern".into()),
                default: "day".into(),
                variants: [("day".to_owned(), frame.clone())].into(),
                order: 4,
            },
        )]
        .into(),
    };
    let mut costume = Costume::default();
    wardrobe.dress(&mut costume, [("glove".into(), "day".into())])?;
    assert_eq!(mounted.dress(&mut stage, 10, 11, &wardrobe, &costume)?, 1);
    let socket = book.sprites[&frame]
        .socket("lantern", stage.draws[1].transform)
        .unwrap();
    let bone = stage.skins[&10].pose.world[1].then(stage.draws[0].transform);
    assert_eq!(bone.offset, socket.offset);
    assert!(mounted.play(&mut stage, &actor, "default", 0).is_err());
    assert_eq!(stage.draws.len(), 2);
    stage.clear_draws();
    assert_eq!(stage.textures.len(), 1);
    Ok(())
}

#[cfg(not(feature = "bazel_headless"))]
#[test]
fn effect_project_resolves_only_its_own_png_and_triangle_assets() -> super::Result<()> {
    use xrack_game::vfx::*;
    let mut g = EffectGraph {
        emitters: vec![Layer::default()],
        ..Default::default()
    };
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("art");
    std::fs::create_dir(&dir).unwrap();
    let data = png([12, 4], [90, 165, 255, 190]);
    std::fs::write(dir.join("dots.png"), &data).unwrap();
    std::fs::write(root.path().join("outer.png"), &data).unwrap();
    std::fs::write(
        dir.join("leaf.obj"),
        b"v 0 0 0\nv 0 1 0\nv 1 0 0\nf 1 2 3\n",
    )
    .unwrap();
    let sprite = |image: &str| Output::Sprite {
        sheet: Some(Sheet {
            image: image.into(),
            columns: 3,
            rows: 1,
            fps: 24.,
        }),
        additive: true,
    };
    g.emitters[0].outputs = vec![
        sprite("dots.png"),
        Output::Mesh {
            asset: "leaf.obj".into(),
        },
    ];
    let assets = library::resolve(&g, &dir)?;
    assert_eq!(assets.sheets["dots.png"].size, [12, 4]);
    assert_eq!(assets.meshes["leaf.obj"].len(), 3);
    g.emitters[0].outputs = vec![sprite("../outer.png")];
    assert!(library::resolve(&g, &dir).is_err());
    Ok(())
}

#[cfg(not(feature = "bazel_headless"))]
#[test]
fn changing_layer_order_and_holding_cels_keeps_runtime_attachments_stable() -> super::Result<()> {
    use xrack::effects::art::{Actor, Artwork};
    let mut project = painted();
    let mut extra = project.source.layers[0].clone();
    extra.name = "Orb".into();
    extra.key = "gem".into();
    project.source.layers.push(extra);
    let mut other = project.source.frames[0].cels[0].clone();
    other.layer = 1;
    project.source.frames[0].cels.push(other);
    let held = project.source.frames[0].clone();
    project.source.frames.push(held);
    project.source.frames[1].cels.remove(1);
    let bundle = project.build()?;
    let ids = bundle.book.sprites.keys().cloned().collect::<Vec<_>>();
    project.source.frames[0].cels.reverse();
    let reordered = project.build()?;
    assert_eq!(
        ids,
        reordered.book.sprites.keys().cloned().collect::<Vec<_>>()
    );
    let mut art = Artwork::new([128.; 2]);
    let mounted = art.mount(reordered.book, reordered.atlas)?;
    let id = mounted.part_id(39, "image").unwrap();
    let actor = Actor::new(39, Transform::default());
    mounted.play(&mut art, &actor, "default", 0)?;
    assert!(art.skins.contains_key(&id));
    art.clear_draws();
    assert_eq!(mounted.play(&mut art, &actor, "default", 100)?, [id]);
    assert!(art.skins.contains_key(&id));
    Ok(())
}

#[test]
fn selected_manifests_cook_external_dependencies_and_validate_installation() -> super::Result<()> {
    use super::timeline::Timeline;
    use std::collections::BTreeMap;
    use xrack_assets::{AssetDatabase, cook::CookIndex};
    use xrack_game::vfx::*;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("source");
    let dir = root.join("assets").join("effects");
    std::fs::create_dir_all(&dir).unwrap();
    let atlas = painted().build()?.write(&dir.join("fins.xratlas"))?;
    let page = atlas.pages[0].file.clone();
    let effect = showcase(Space::World);
    let program = effect.compile(Limits::default())?;
    let mut timeline = Timeline::new(program.clone());
    let archive = timeline.export(&dir.join("comet.xrsim"), 12, 4)?;
    let mut db = AssetDatabase::default();
    for key in ["fins.xratlas", "comet.xrsim"] {
        db.register(
            key,
            format!("assets/effects/{key}").into(),
            Default::default(),
        )
        .unwrap();
    }
    let mut frozen = BTreeMap::new();
    dependencies::include(&root, &mut db, &mut frozen).map_err(|e| e.to_string())?;
    assert_eq!(db.source("fins.xratlas").unwrap().inputs.len(), 2);
    assert_eq!(
        db.source("comet.xrsim").unwrap().inputs.len(),
        archive.ticks.len() + 2
    );
    let first = db.clone();
    dependencies::include(&root, &mut db, &mut frozen).unwrap();
    assert_eq!(first, db);
    let bundle = temp.path().join("bundle");
    let bytes = CookIndex::publish_snapshot(&db, &root, "game", &frozen, None, &bundle)
        .map_err(|e| e.to_string())?;
    assert_eq!(bytes, archive.ticks.len() + 4);
    let installed = temp.path().join("installed");
    CookIndex::install(&bundle, None, &installed).unwrap();
    let art = installed.join("assets/effects/fins.xratlas");
    assert_eq!(Bundle::open(&art)?.book, atlas);
    let mut loaded = Timeline::new(program);
    loaded.load(&installed.join("assets/effects/comet.xrsim"), 10)?;
    assert_eq!(loaded.cursor(), 10);
    let folder = dir.join(page);
    std::fs::write(&folder, b"modified").unwrap();
    let mut new_docs = BTreeMap::new();
    assert!(dependencies::include(&root, &mut db, &mut new_docs).is_err());
    assert!(new_docs.is_empty() && db == first);
    std::fs::remove_file(folder).unwrap();
    assert!(dependencies::include(&root, &mut db, &mut new_docs).is_err());
    Ok(())
}

#[test]
fn cooking_layered_sprites_preserves_the_artists_blend_modes() -> super::Result<()> {
    use xrack_resources::layered::Mode;
    let mut project = Project::import(&png([4, 4], [10, 20, 30, 255]), Recipe::default())?;
    for (source, expected) in [
        (Mode::Screen, Blend::Screen),
        (Mode::Overlay, Blend::Overlay),
        (Mode::Difference, Blend::Difference),
        (Mode::Add, Blend::LinearDodge),
        (Mode::Multiply, Blend::Multiply),
    ] {
        project.source.layers[0].blend = source;
        let bundle = project.build()?;
        assert!(bundle.warnings.is_empty());
        assert_eq!(
            Book::decode(&bundle.book.encode()?)?.exposures[0].parts[0].blend,
            expected
        );
    }
    Ok(())
}

#[test]
fn external_sprite_materials_relocate_and_validate_all_companion_pages() -> super::Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let base = d.join("hero.png");
    std::fs::write(&base, png([12, 8], [24, 60, 200, 255])).unwrap();
    for (name, col) in [
        ("normal.png", [160, 32, 230, 255]),
        ("lamp.png", [6, 90, 255, 255]),
        ("rough.png", [222, 64, 99, 33]),
        ("alpha.png", [40, 80, 80, 210]),
    ] {
        std::fs::write(d.join(name), png([12, 8], col)).unwrap();
    }
    let mut p = Project::open(&base, Recipe::default())?;
    let mut surface = material::Surface {
        normal: Some("normal.png".into()),
        packed: Some("rough.png".into()),
        opacity: Some("alpha.png".into()),
        emission: Some("lamp.png".into()),
        ..Default::default()
    };
    surface.settings.relief = [2., 1.];
    surface.settings.cast = 4;
    surface.write(&base, &d.join("hero.xrm2d"))?;
    p.edit(0, "image")?.material_file = Some("hero.xrm2d".into());
    let path = d.join("portable/actor.xrsprite");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::copy(&base, d.join("portable/hero.png")).unwrap();
    p.save_document(&path, "hero.png")?;
    let (moved, _) = Project::open_document(&path)?;
    assert_eq!(moved.material_files()?.len(), 5);
    let out = d.join("cooked/hero.xratlas");
    let book = moved.build()?.write(&out)?;
    assert_eq!(book.pages.len(), 5);
    let b = Bundle::open(&out)?;
    let mat = b.book.material("image@0", 6, Material::default())?;
    assert_eq!((mat.cast, mat.glow, mat.surface), (4, Some(10), Some(9)));
    assert_eq!(mat.relief, [2., 1.]);
    std::fs::write(d.join("normal.png"), png([7, 5], [0; 4])).unwrap();
    assert!(p.build().is_err());
    Ok(())
}

#[test]
fn linked_effects_reopen_with_overrides_and_survive_a_whole_selection_edit() -> super::Result<()> {
    use crate::atelier::graph::{GraphEditor, Page};
    use xrack_game::vfx as v;
    let dir = tempfile::tempdir().unwrap();
    let graph = dir.path().join("lake.xrvfx");
    let path = dir.path().join("water.xrvfxlib");
    let mut g = v::EffectGraph::default();
    let mut base = v::Layer::default();
    let source = base.update.push(v::Operation::Pass, [v::Input::Time]);
    base.update
        .push(v::Operation::Abs, [v::Input::Socket(source)]);
    g.emitters.push(base);
    g.types.insert("force".into(), v::FieldType::Scalar);
    g.parameters.insert("force".into(), [1.; 4]);
    let mut editor = GraphEditor::new(g)?;
    let page = Page::Layer("source".into(), v::Stage::Update);
    editor.export_module(&page, &path)?;
    editor.relink(
        &graph,
        [("library".to_string(), "water.xrvfxlib".to_string())].into(),
    )?;
    editor.instantiate("library/source", "foam")?;
    editor.preset("library/defaults")?;
    let ids = [1, 2].into();
    editor.annotate(&page, &ids, None, Some("motion"))?;
    let fresh = editor.duplicate(&page, &ids)?;
    assert_eq!(fresh.len(), 2);
    editor.translate(&page, &ids, [32., 24.])?;
    editor.save(&graph)?;
    let mut loaded = GraphEditor::open(&graph)?;
    let nodes = &page.get(loaded.asset())?.nodes;
    assert_eq!(nodes.len(), 4);
    assert_eq!(nodes[3].inputs[0], v::Input::Socket(nodes[2].id));
    assert_eq!(loaded.annotation(&page, 4).group, "motion");
    loaded.erase(&page, &fresh)?;
    assert_eq!(page.get(loaded.asset())?.nodes.len(), 2);
    loaded.undo()?;
    assert_eq!(page.get(loaded.asset())?.nodes.len(), 4);
    std::fs::write(path, b"{}").unwrap();
    assert!(
        loaded
            .relink(
                &graph,
                [("bad".into(), "../unknown.xrvfxlib".into())].into()
            )
            .is_err()
    );
    assert_eq!(loaded.asset().emitters.len(), 2);
    Ok(())
}

#[test]
fn stage_only_pack_collects_skills_types_and_pages_and_checks_the_live_graph() -> super::Result<()>
{
    use std::collections::BTreeMap;
    use xrack_assets::{AssetDatabase, cook::CookIndex};
    use xrack_game::{stage2d as data, vfx};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let hero = painted().build()?.write(&dir.join("hero.xratlas"))?;
    let shot = data::Scene {
        actors: vec![data::Actor {
            id: "Hero".into(),
            atlas: "hero.xratlas".into(),
            ..Default::default()
        }],
        casts: vec![data::Cast {
            id: "Dash".into(),
            actor: Some("Hero".into()),
            skill: "dash.xrskill".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let skill = data::Skill {
        graph: "smoke.xrvfx".into(),
        class: Some("moves.xrfxtype".into()),
        ..Default::default()
    };
    std::fs::write(dir.join("scene.xrstage"), shot.encode()?).unwrap();
    std::fs::write(dir.join("moves.xrfxtype"), b"{}").unwrap();
    std::fs::write(dir.join("dash.xrskill"), skill.encode()?).unwrap();
    let graph = vfx::EffectGraph {
        emitters: vec![Default::default()],
        ..Default::default()
    };
    std::fs::write(dir.join("smoke.xrvfx"), graph.encode()?).unwrap();
    let mut db = AssetDatabase::default();
    db.register("scene.xrstage", "scene.xrstage".into(), Default::default())
        .unwrap();
    let mut frozen = BTreeMap::new();
    dependencies::include(dir, &mut db, &mut frozen).map_err(|e| e.to_string())?;
    let inputs = &db.source("scene.xrstage").unwrap().inputs;
    for name in [
        "moves.xrfxtype",
        "smoke.xrvfx",
        "dash.xrskill",
        "hero.xratlas",
        &hero.pages[0].file,
    ] {
        assert!(inputs.iter().any(|p| p.ends_with(name)), "{name}");
    }
    let packed = dir.join("bundle");
    CookIndex::publish_snapshot(&db, dir, "sample", &frozen, None, &packed)
        .map_err(|e| e.to_string())?;
    let before = db.clone();
    std::fs::write(dir.join("smoke.xrvfx"), b"invalid").unwrap();
    assert!(dependencies::include(dir, &mut db, &mut BTreeMap::new()).is_err());
    assert_eq!(before, db);
    Ok(())
}

#[test]
fn compound_selection_keeps_fan_out_layout_notes_and_results_across_calls() -> super::Result<()> {
    use super::graph::{GraphEditor, Page};
    use xrack_game::vfx::*;
    let mut asset = EffectGraph {
        emitters: vec![Layer {
            burst: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    let g = &mut asset.emitters[0].spawn;
    let inputs = (1..=4)
        .map(|i| g.push(Operation::Pass, [Input::scalar(i as f32 / 32.)]))
        .collect::<Vec<_>>();
    let left = g.push(
        Operation::Add,
        [Input::Socket(inputs[0]), Input::Socket(inputs[1])],
    );
    let shared = g.push(Operation::Pass, [Input::Socket(inputs[0])]);
    let right = g.push(
        Operation::Add,
        [Input::Socket(inputs[2]), Input::Socket(inputs[3])],
    );
    let out = g.push(Operation::Add, [Input::Socket(left), Input::Socket(right)]);
    let end = g.push(
        Operation::Multiply,
        [Input::Socket(out), Input::scalar(0.5)],
    );
    g.push(Operation::Store(Attribute::Color), [Input::Socket(end)]);
    let mut doc = GraphEditor::new(asset)?;
    let tab = Page::Layer("source".into(), Stage::Spawn);
    let group = Page::Group("shine".into());
    let selected = [inputs[0], left, right, out, end].into();
    doc.set_position(&tab, left, [82., 50.])?;
    doc.set_position(&tab, end, [420., 50.])?;
    doc.annotate(&tab, &[left].into(), Some("ink"), Some("mix"))?;
    let sample = |d: &GraphEditor| -> super::Result<_> {
        let mut fx = d.asset().compile(Limits::default())?.instance();
        fx.step();
        Ok(fx.particles()[0].color())
    };
    let color = sample(&doc)?;
    assert_eq!(doc.extraction(&tab, &selected, end)?.1, [inputs[0]].into());
    doc.extract(&tab, &selected, end, "shine")?;
    assert_eq!(group.get(doc.asset())?.arguments.len(), 4);
    assert!(
        tab.get(doc.asset())?
            .nodes
            .iter()
            .any(|v| v.id == shared && v.inputs == [Input::Socket(inputs[0])])
    );
    assert_eq!(doc.annotation(&group, left).note, "ink");
    assert_eq!(doc.positions(&group)?[&left], [82., 50.]);
    assert_eq!(sample(&doc)?, color);
    let copy = doc.duplicate(&tab, &[end].into())?;
    doc.rename_pin("shine", 0, "r")?;
    let rev = doc.revision();
    assert!(doc.rename_pin("shine", 1, "r").is_err());
    assert_eq!(doc.revision(), rev);
    doc.expose("shine", end, 1, "gain")?;
    let calls = doc.callers("shine")?;
    assert_eq!(calls.len(), 2);
    for (page, id) in calls {
        assert_eq!(
            page.get(doc.asset())?
                .nodes
                .iter()
                .find(|n| n.id == id)
                .unwrap()
                .inputs
                .len(),
            5
        );
    }
    assert_eq!(sample(&doc)?, color);
    doc.connect(&tab, end, 4, Input::scalar(1.))?;
    assert_eq!(sample(&doc)?, color.map(|v| 2. * v));
    let expanded = doc.inline_call(&tab, end)?;
    assert!(expanded.contains(&end));
    assert_eq!(
        doc.callers("shine")?,
        vec![(tab.clone(), *copy.first().unwrap())]
    );
    let ink = expanded
        .iter()
        .find(|id| doc.annotation(&tab, **id).note == "ink")
        .unwrap();
    assert_eq!(doc.positions(&tab)?[ink], [82., 50.]);
    assert_eq!(sample(&doc)?, color.map(|v| 2. * v));
    assert!(doc.undo()?);
    assert_eq!(doc.callers("shine")?.len(), 2);
    assert!(doc.redo()?);
    assert_eq!(sample(&doc)?, color.map(|v| 2. * v));
    Ok(())
}
#[test]
fn grouping_cannot_shift_a_read_across_a_store() -> super::Result<()> {
    use super::graph::{GraphEditor, Page};
    use xrack_game::vfx::*;
    let mut asset = EffectGraph {
        emitters: vec![Layer::default()],
        ..Default::default()
    };
    let g = &mut asset.emitters[0].spawn;
    let old = g.push(Operation::Pass, [Input::Attribute(Attribute::Color)]);
    g.push(Operation::Store(Attribute::Color), [Input::scalar(0.1)]);
    let new = g.push(
        Operation::Add,
        [Input::Socket(old), Input::Attribute(Attribute::Color)],
    );
    let mut doc = GraphEditor::new(asset)?;
    let rev = doc.revision();
    let tab = Page::Layer("source".into(), Stage::Spawn);
    assert!(
        doc.extract(&tab, &[old, new].into(), new, "unsafe")
            .is_err()
    );
    assert!(doc.asset().subgraphs.is_empty());
    assert_eq!(doc.revision(), rev);
    Ok(())
}

#[test]
fn batch_preview_carries_waypoints_and_rejects_partial_or_overflowing_edits() -> super::Result<()> {
    use super::batch::{Edit, Field};
    use xrack_game::stage2d::*;
    let a = |id: &str| Actor {
        id: id.into(),
        atlas: "fish.xratlas".into(),
        path: vec![Waypoint {
            tick: 12,
            at: [10., 20.],
        }],
        ..Default::default()
    };
    let c = |id: &str, start| Cast {
        id: id.into(),
        skill: "spray.xrvfx".into(),
        start,
        ..Default::default()
    };
    let scene = Scene {
        actors: vec![a("small"), a("big"), a("boat")],
        casts: vec![c("one", 0), c("two", 20)],
        duration: 48,
        ..Default::default()
    };
    let ids = ["small".to_string(), "big".into()].into();
    let draft = Edit {
        field: Field::Move,
        value: "-2, 3",
        ids: &ids,
    }
    .stage(&scene)?;
    assert_eq!(draft.changes.len(), 2);
    assert_eq!(draft.value.actors[1].path[0].at, [8., 23.]);
    assert_eq!(draft.value.actors[2], scene.actors[2]);
    assert_eq!(scene.actors[1].at, [0., 0.]);
    assert!(
        Edit {
            field: Field::Scale,
            value: "0",
            ids: &ids
        }
        .stage(&scene)
        .is_err()
    );
    assert!(
        Edit {
            field: Field::Move,
            value: "0,1",
            ids: &["lost".to_owned()].into()
        }
        .stage(&scene)
        .is_err()
    );
    let cast = ["one".to_string(), "two".into()].into();
    assert!(
        Edit {
            field: Field::Delay,
            value: "-1",
            ids: &cast
        }
        .stage(&scene)
        .is_err()
    );
    assert!(
        Edit {
            field: Field::Delay,
            value: "28",
            ids: &cast
        }
        .stage(&scene)
        .is_err()
    );
    let next = Edit {
        field: Field::Stagger,
        value: "4",
        ids: &cast,
    }
    .stage(&scene)?;
    assert_eq!(next.value.casts[1].start, 24);
    assert_eq!(next.value.casts[0].start, 0);
    Ok(())
}
#[test]
fn batch_opacity_survives_reimport_and_restore_preserves_other_art() -> super::Result<()> {
    use super::batch::{Edit, Field};
    let mut project = painted();
    let ids = ["image".to_string()].into();
    let change = |p: &Project, field, value| {
        Edit {
            field,
            value,
            ids: &ids,
        }
        .layers(p, "image")
    };
    let draft = change(&project, Field::Opacity, "50")?;
    assert_eq!(project.recipe.layers["image"].opacity, None);
    project.recipe = draft.value;
    let alpha = project.build()?.book.exposures[0].parts[0].opacity;
    assert!((alpha - 128. / 255.).abs() < 0.0001);
    project.reimport(&png([8, 6], [0, 0, 0, 255]))?;
    assert_eq!(project.recipe.layers["image"].opacity, Some(128));
    project.recipe = change(&project, Field::Pivot, "0.5 1")?.value;
    assert_eq!(project.recipe.layers["image"].pivot, Some([4., 6.]));
    project.recipe = change(&project, Field::Restore, "")?.value;
    let layer = &project.recipe.layers["image"];
    assert!(
        layer.opacity.is_none() && layer.skin.is_some() && layer.sockets.contains_key("lantern")
    );
    assert_eq!(project.build()?.book.exposures[0].parts[0].opacity, 1.);
    Ok(())
}

#[test]
fn named_outputs_preserve_consumers_and_inline_without_copying_a_shared_expression()
-> super::Result<()> {
    use super::graph::{GraphEditor, Page};
    use xrack_game::vfx::*;
    let mut asset = EffectGraph {
        emitters: vec![Layer {
            rate: 0,
            burst: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    let stage = &mut asset.emitters[0].spawn;
    let left = stage.push(Operation::Pass, [Input::scalar(0.25)]);
    let right = stage.push(Operation::Add, [Input::Socket(left), Input::scalar(0.5)]);
    stage.push(Operation::Store(Attribute::Color), [Input::Socket(right)]);
    stage.push(Operation::Store(Attribute::Style), [Input::Socket(left)]);
    let mut doc = GraphEditor::new(asset)?;
    let page = Page::Layer("source".into(), Stage::Spawn);
    let run = |d: &GraphEditor| -> super::Result<_> {
        let mut sim = d.asset().compile(Limits::desktop())?.instance();
        sim.step();
        Ok(sim.particles()[0])
    };
    let original = run(&doc)?;
    doc.extract_outputs(
        &page,
        &[left, right].into(),
        right,
        "pair",
        &[("gain".into(), left)].into(),
    )?;
    assert_eq!(run(&doc)?, original);
    assert_eq!(page.get(doc.asset())?.nodes.len(), 3);
    doc.rename_output("pair", "gain", "alpha")?;
    assert_eq!(run(&doc)?, original);
    assert!(doc.result_pin("pair", "alpha", None).is_err());
    // Re-extract a call with a live named result and rename the inner port.
    doc.extract(&page, &[right].into(), right, "nested")?;
    assert_eq!(run(&doc)?, original);
    assert_eq!(doc.asset().subgraphs["nested"].nodes.len(), 2);
    assert!(
        doc.asset().subgraphs["nested"]
            .outputs
            .contains_key("alpha")
    );
    doc.rename_output("pair", "alpha", "opacity")?;
    assert_eq!(run(&doc)?, original);
    doc.inline_call(&page, right)?;
    assert_eq!(run(&doc)?, original);
    for _ in 0..3 {
        doc.undo()?;
    }
    assert_eq!(run(&doc)?, original);

    doc.inline_call(&page, right)?;
    assert_eq!(run(&doc)?, original);
    assert_eq!(page.get(doc.asset())?.nodes.len(), 4);
    doc.undo()?;
    assert_eq!(run(&doc)?, original);
    Ok(())
}
