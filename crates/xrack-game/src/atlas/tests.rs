use super::*;
use crate::{map::WorldMap, terrain::TileBrush};

#[test]
fn pick_rejects_partial_frames_gutters_and_outside() -> io::Result<()> {
    let grid = Grid {
        columns: 3,
        rows: 2,
        margin: 2,
        spacing: 1,
    };
    assert_eq!(grid.frame_size([30, 17])?, [8, 6]);
    for (point, want) in [
        ([1, 2], None),
        ([2, 2], Some(0)),
        ([9, 7], Some(0)),
        ([10, 7], None),
        ([9, 8], None),
        ([11, 9], Some(4)),
        ([27, 14], Some(5)),
        ([28, 14], None),
        ([29, 16], None),
        ([u32::MAX, 3], None),
    ] {
        assert_eq!(grid.pick([30, 17], point), want);
    }
    assert!(grid.frame_size([29, 17]).is_err());
    assert!(grid.frame_size([3, 0]).is_err());
    assert!(Grid { columns: 0, ..grid }.frame_size([0; 2]).is_err());
    let large = Grid {
        columns: 256,
        rows: 256,
        ..Grid::default()
    };
    assert_eq!(large.pick([256; 2], [255; 2]), Some(u16::MAX));
    assert!(
        Strip {
            first: 65535,
            frames: 2,
            ticks: 1
        }
        .validate(large)
        .is_err()
    );
    Ok(())
}
#[test]
fn autotile_edges_do_not_wrap_and_animation_preserves_semantics() -> io::Result<()> {
    let mut t = Terrain::sample([3, 3], 40, |_| 0, |_| Surface::Water)?;
    let mut set = TileSet::new(
        "art/shore.xrtex".into(),
        Grid {
            columns: 8,
            rows: 3,
            ..Default::default()
        },
    )?;
    for (i, s) in PALETTE.into_iter().enumerate() {
        assert_eq!(s.palette_index(), i);
    }
    let water = &mut set.tiles[Surface::Water.palette_index()];
    for mask in 0..16 {
        water.connections.insert(
            mask,
            Strip {
                first: mask.into(),
                ..Default::default()
            },
        );
    }
    water.connections.insert(
        15,
        Strip {
            first: 15,
            frames: 3,
            ticks: 2,
        },
    );
    let mut p = set.resolve(&t)?;
    assert_eq!(p.frames(), [6, 14, 12, 7, 15, 13, 3, 11, 9]);
    assert!(!p.sample(1));
    assert!(p.sample(4));
    assert_eq!(p.frames()[4], 17);
    assert!(p.sample(6));
    assert_eq!(p.frames()[4], 15);
    assert!(t.surfaces().iter().all(|s| !s.passable()));
    t.paint_tiles(&[[1, 1]], Surface::Bridge, TileBrush::Stroke)?;
    assert_eq!(set.resolve(&t)?.frames(), [6, 10, 12, 5, 5, 5, 3, 10, 9]);
    assert!(t.surfaces()[4].passable());
    Ok(())
}
#[test]
fn scene_retains_logical_atlas_references_and_merges_grid_and_art() -> io::Result<()> {
    let mut map = WorldMap::new([2, 2], [16, 16])?;
    let mut set = TileSet::new(
        "shore.xrtex".into(),
        Grid {
            columns: 8,
            ..Default::default()
        },
    )?;
    set.tiles[2].connections.insert(11, Strip::default());
    map.scene.tileset = Some(set);
    assert!(map.validate().is_err());
    map.scene.terrain = Some(Terrain::sample([2, 2], 16, |_| 0, |_| Surface::Grass)?);
    let reg = xrack_ecs::Registry::default();
    assert!(map.validate_assets(&reg, |_| false).is_err());
    map.validate_assets(&reg, |k| k == "shore.xrtex")?;
    assert_eq!(WorldMap::from_scene(&map.to_scene()?)?, map);
    assert_eq!(WorldMap::from_tiled(&map.to_tiled()?)?, map);
    let mut local = map.clone();
    local.scene.tileset.as_mut().unwrap().play_2d = false;
    let mut remote = map.clone();
    remote.scene.terrain.as_mut().unwrap().paint_tiles(
        &[[0, 0]],
        Surface::Water,
        TileBrush::Stroke,
    )?;
    let merged = map.merge_edits(&local, &remote, &reg)?;
    assert_eq!(merged.scene.tileset, local.scene.tileset);
    assert_eq!(merged.scene.terrain, remote.scene.terrain);
    assert!(TileSet::new("../path".into(), Grid::default()).is_err());
    map.scene.tileset.as_mut().unwrap().tiles[1]
        .connections
        .insert(16, Strip::default());
    assert!(map.validate().is_err());
    Ok(())
}
#[test]
fn sprite_endpoint_and_ping_pong_are_stable_across_reduced_ticks() -> io::Result<()> {
    let mut s = Flipbook {
        grid: Grid {
            columns: 8,
            ..Default::default()
        },
        ..Default::default()
    };
    let clip = Strip {
        first: 3,
        frames: 3,
        ticks: 2,
    };
    s.play(clip, Playback::PingPong)?;
    let samples = (0..10)
        .map(|_| {
            let n = s.frame();
            assert!(!s.advance(1));
            n
        })
        .collect::<Vec<_>>();
    assert_eq!(samples, [3, 3, 4, 4, 5, 5, 4, 4, 3, 3]);
    s.advance(u64::MAX);
    assert_eq!(s.frame(), 3);
    s.play(clip, Playback::Once)?;
    assert!(!s.advance(5));
    assert_eq!(s.frame(), 5);
    assert!(s.advance(u64::MAX));
    assert!(!s.advance(100));
    assert_eq!(s.frame(), 5);
    assert!(!s.playing);
    s.playing = true;
    assert!(
        !s.advance(1),
        "Resuming a completed clip must not emit twice"
    );
    let prev = s.clone();
    assert!(s.play(Strip { ticks: 0, ..clip }, Playback::Loop).is_err());
    assert_eq!(s, prev);
    s.play(clip, Playback::Loop)?;
    s.advance(100);
    assert_eq!(s.frame(), 5);
    Ok(())
}

#[test]
fn animated_tiles_emit_sorted_deltas_and_allow_rewind() -> io::Result<()> {
    let mut set = TileSet::new(
        "water.xrtex".into(),
        Grid {
            columns: 6,
            ..Default::default()
        },
    )?;
    set.tiles[0].fallback = Strip {
        first: 0,
        frames: 2,
        ticks: 5,
    };
    set.tiles[4].fallback = Strip {
        first: 4,
        frames: 2,
        ticks: 3,
    };
    let t = Terrain::sample(
        [5, 2],
        25,
        |_| 0,
        |[x, _]| {
            if x > 0. {
                Surface::Water
            } else {
                Surface::Grass
            }
        },
    )?;
    let mut plan = set.resolve(&t)?;
    assert_eq!(plan.clips.len(), 2);
    let mut edits = Vec::new();
    for (tick, expected) in [(0, 0), (1, 0), (3, 4), (4, 0), (5, 6), (0, 10)] {
        edits.clear();
        assert_eq!(
            plan.sample_changed(tick, |i, v| edits.push((i, v))),
            expected
        );
        assert!(edits.windows(2).all(|p| p[0].0 < p[1].0));
        for (i, s) in t.surfaces().iter().enumerate() {
            assert_eq!(
                plan.frames()[i],
                i64::from(set.tiles[s.palette_index()].fallback.frame(tick))
            );
        }
    }
    Ok(())
}

#[test]
fn preset_keeps_artwork_and_resets_session_state() -> io::Result<()> {
    let mut sprite = Flipbook {
        image: AssetRef::new("runner.png.xrtex").unwrap(),
        grid: Grid {
            columns: 4,
            ..Default::default()
        },
        elapsed: 55,
        playing: false,
        ..Default::default()
    };
    let bytes = AtlasPreset::Sprite(sprite.clone()).encode()?;
    sprite.elapsed = 0;
    sprite.playing = true;
    assert_eq!(AtlasPreset::decode(&bytes)?, AtlasPreset::Sprite(sprite));
    let rules = AtlasPreset::Tiles(Box::new(TileSet::new(
        "floor.png.xrtex".into(),
        Grid::default(),
    )?));
    assert_eq!(AtlasPreset::decode(&rules.encode()?)?, rules);
    for (key, value) in [
        ("image", "../outside.png"),
        ("grid.columns", "0"),
        ("elapsed", "4"),
        ("playing", "false"),
    ] {
        let mut json: serde_json::Value = serde_json::from_slice(&bytes)?;
        json["art"]["content"][key] = value.into();
        assert!(AtlasPreset::decode(&serde_json::to_vec(&json)?).is_err());
    }
    assert!(AtlasPreset::decode(&vec![b' '; AtlasPreset::LIMIT + 1]).is_err());
    Ok(())
}

#[test]
fn painted_planes_share_stage_data_and_do_not_change_navigation() -> io::Result<()> {
    use xrack_runtime::{
        native::stage,
        world::{StageLayers, TileStageIssue, TileStageLayerPlane},
    };
    let mut map = WorldMap::new([6, 3], [16; 2])?;
    let t = Terrain::sample([6, 3], 16, |_| 0, |_| Surface::Grass)?;
    let mut layer = TileLayer::new(
        "canopy".into(),
        "trees.xrtex".into(),
        Grid {
            columns: 4,
            ..Default::default()
        },
        t.size(),
    )?;
    layer.set_above(true);
    let base = layer.clone();
    assert!(std::ptr::eq(base.stage(), layer.stage()));
    assert_eq!(
        layer.paint(&[[0, 0], [5, 0], [0, 0]], TileBrush::Stroke, 1, 6)?,
        6
    );
    assert_eq!(
        layer.paint(&[[4, 0], [3, 0]], TileBrush::Rectangle, 1, 3)?,
        2
    );
    assert_eq!(layer.paint(&[[0, 0]], TileBrush::Flood, 3, 7)?, 3);
    assert_eq!(layer.at([4, 0]), Some((1, 3)));
    assert_eq!(layer.at([2, 0]), Some((3, 7)));
    assert_eq!(layer.at([6, 0]), None);
    assert_eq!(base.at([1, 0]), Some((-1, 0)));
    assert!(!std::ptr::eq(base.stage(), layer.stage()));
    let same = layer.clone();
    assert!(
        layer
            .paint(&[[0, 2], [6, 0]], TileBrush::Stroke, 2, 0)
            .is_err()
    );
    assert!(layer.paint(&[[0, 1]], TileBrush::Flood, 4, 0).is_err());
    assert_eq!(layer.paint(&[[1, 0]], TileBrush::Stroke, 3, 7)?, 0);
    assert!(std::ptr::eq(same.stage(), layer.stage()));
    let layers = StageLayers {
        layers: vec![layer.stage().clone()],
    };
    assert_eq!(stage::check(18, layers.clone()), TileStageIssue::Valid);
    assert_eq!(layer.stage().plane, TileStageLayerPlane::Above);
    assert!(stage::encode(6, layers).starts_with("[layer canopy above]\n3@7 3@7 3@7 1@3 1@3 1@6"));
    map.scene.tile_layers.push(layer.clone());
    assert!(map.validate().is_err());
    let reg = xrack_ecs::Registry::default();
    map.scene.terrain = Some(t);
    assert!(map.validate_assets(&reg, |_| false).is_err());
    assert_eq!(
        map.asset_usage(&reg, ("Visual", "model"))?["trees.xrtex"],
        1
    );
    assert_eq!(WorldMap::from_scene(&map.to_scene()?)?, map);
    assert_eq!(WorldMap::from_tiled(&map.to_tiled()?)?, map);
    assert_eq!(
        map.scene.terrain.as_ref().unwrap().surfaces(),
        [Surface::Grass; 18]
    );
    map.scene.tile_layers.push(layer.clone());
    assert!(map.validate().is_err());
    map.scene.tile_layers.pop();
    layer.locked = true;
    assert!(layer.paint(&[[1, 0]], TileBrush::Flood, -1, 2).is_err());
    layer.locked = false;
    assert_eq!(
        layer.paint(&[[0, 0], [5, 2]], TileBrush::Rectangle, -1, 1)?,
        6
    );
    assert!(layer.stage().transforms.is_empty());
    assert!(layer.validate([3, 6]).is_err());
    Ok(())
}

#[test]
fn plane_merge_combines_disjoint_edits_and_resolves_a_cell_atomically() -> io::Result<()> {
    use crate::map::EditChoice;
    let grid = Grid {
        columns: 4,
        ..Default::default()
    };
    let mut base = WorldMap::new([8, 4], [16; 2])?;
    base.scene.terrain = Some(Terrain::sample([8, 4], 16, |_| 0, |_| Surface::Grass)?);
    for id in ["marker", "leaves"] {
        base.scene.tile_layers.push(TileLayer::new(
            id.into(),
            "leaf.xrtex".into(),
            grid,
            [8, 4],
        )?);
    }
    let mut left = base.clone();
    let mut right = base.clone();
    left.scene.tile_layers[1].paint(&[[0, 0]], TileBrush::Stroke, 2, 5)?;
    left.scene.tile_layers.swap(0, 1);
    right.scene.tile_layers[1].paint(&[[1, 0]], TileBrush::Stroke, 1, 7)?;
    right.scene.tile_layers[1].opacity = 53;
    let reg = xrack_ecs::Registry::default();
    let joined = base.merge_edits(&left, &right, &reg)?;
    let art = &joined.scene.tile_layers[0];
    assert_eq!(art.id(), "leaves");
    assert_eq!(art.at([0, 0]), Some((2, 5)));
    assert_eq!(art.at([1, 0]), Some((1, 7)));
    assert_eq!(art.opacity, 53);
    right.scene.tile_layers[1].paint(&[[0, 0]], TileBrush::Stroke, 3, 2)?;
    assert!(base.merge_edits(&left, &right, &reg).is_err());
    let mut conflicts = 0;
    let resolved = base.merge_resolving(&left, &right, &reg, |conflict| {
        assert_eq!(conflict.path, "Tile layer leaves · cell 0,0");
        conflicts += 1;
        Ok(EditChoice::Remote)
    })?;
    assert_eq!(conflicts, 1);
    assert_eq!(resolved.scene.tile_layers[0].at([0, 0]), Some((3, 2)));
    Ok(())
}

#[test]
fn clip_names_preserve_a_base_strip_and_coalesce_loops_on_reduced_steps() -> io::Result<()> {
    use crate::partition::{PersistentId, SimStep, SimulationTier};
    let mut actor = Flipbook {
        image: AssetRef::new("runner.xrtex").unwrap(),
        grid: Grid {
            columns: 8,
            ..Default::default()
        },
        ..Default::default()
    };
    let walk = SpriteClip {
        keys: vec![],
        name: "Walk".into(),
        strip: Strip {
            first: 2,
            frames: 3,
            ticks: 2,
        },
        mode: Playback::PingPong,
    };
    let stop = SpriteClip {
        keys: vec![],
        name: "Brake".into(),
        strip: Strip {
            first: 6,
            frames: 2,
            ticks: 1,
        },
        mode: Playback::Once,
    };
    actor.define(None, walk.clone())?;
    actor.define(None, stop.clone())?;
    assert!(actor.play_clip("Walk", false)?);
    assert!(!actor.advance(3));
    assert_eq!(actor.frame(), 3);
    assert!(!actor.play_clip("Walk", false)?);
    assert_eq!(actor.elapsed, 3);
    let prior = actor.clone();
    assert!(actor.define(Some("Walk"), stop.clone()).is_err());
    assert!(
        actor
            .define(
                Some("Walk"),
                SpriteClip {
                    strip: Strip {
                        first: 7,
                        frames: 2,
                        ticks: 2
                    },
                    ..walk.clone()
                }
            )
            .is_err()
    );
    assert!(actor.play_clip("walk", true).is_err());
    assert_eq!(actor, prior);
    actor.define(
        Some("Walk"),
        SpriteClip {
            name: "Travel".into(),
            ..walk
        },
    )?;
    assert_eq!(actor.active, "Travel");
    assert_eq!(actor.elapsed, 3);
    assert!(actor.play_clip("Travel", true)?);
    let encoded = AtlasPreset::Sprite(actor.clone()).encode()?;
    assert_eq!(
        AtlasPreset::decode(&encoded)?,
        AtlasPreset::Sprite(actor.clone())
    );
    let mut world = xrack_ecs::World::new();
    let e = world.spawn((
        actor,
        PersistentId(28),
        SimStep {
            tick: 9,
            elapsed: 19,
            tier: SimulationTier::Reduced,
        },
    ));
    advance_sprites(&mut world, 8);
    assert!(world.current_events::<SpriteLooped>().is_empty());
    advance_sprites(&mut world, 9);
    assert_eq!(
        world.current_events::<SpriteLooped>(),
        &[SpriteLooped {
            actor: e,
            clip: "Travel".into(),
            cycles: 2
        }]
    );
    assert_eq!(
        world.current_events::<SpriteFrameChanged>(),
        &[SpriteFrameChanged { actor: e, frame: 3 }]
    );
    world
        .get_mut::<Flipbook>(e)
        .unwrap()
        .play_clip("Brake", false)?;
    world.get_mut::<SimStep>(e).unwrap().tick = 10;
    world.advance_events();
    advance_sprites(&mut world, 10);
    assert_eq!(
        world.current_events::<SpriteFinished>(),
        &[SpriteFinished {
            actor: e,
            clip: "Brake".into(),
            frame: 7
        }]
    );
    let s = world.get_mut::<Flipbook>(e).unwrap();
    assert!(!s.playing);
    assert!(!s.play_clip("Brake", false)?);
    assert_eq!(s.frame(), 7);
    s.remove_clip("Brake")?;
    assert_eq!(s.active, "");
    assert_eq!(s.frame(), 0);
    Ok(())
}

#[test]
fn automatic_sprite_actions_follow_the_existing_animation_player_once_per_transition()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        GameApp,
        activity::ActivityPlugin,
        animation::{Animator, AnimatorPlugin},
        transform::LocalTransform,
    };
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    app.add_plugin(ActivityPlugin)?;
    app.add_plugin(AnimatorPlugin)?;
    let grid = Grid {
        columns: 6,
        ..Default::default()
    };
    let mut art = Flipbook {
        grid,
        follow_pose: true,
        ..Default::default()
    };
    for (name, first) in [("Idle", 0), ("Run", 3)] {
        art.define(
            None,
            SpriteClip {
                keys: vec![],
                name: name.into(),
                strip: Strip {
                    first,
                    frames: 3,
                    ticks: 1,
                },
                mode: Playback::Loop,
            },
        )?;
    }
    let pose = |x| LocalTransform::at(x, 0., 0.);
    let actor = app.world.spawn((
        art,
        Animator {
            travel: "Run".into(),
            ..Default::default()
        },
        pose(0.),
    ));
    for (x, name, index) in [
        (0., "Idle", 0),
        (0., "Idle", 1),
        (1., "Run", 3),
        (2., "Run", 4),
        (3., "Run", 5),
        (3., "Idle", 0),
    ] {
        *app.world.get_mut::<LocalTransform>(actor).unwrap() = pose(x);
        app.step()?;
        let clip = app.world.get::<Flipbook>(actor).unwrap();
        assert_eq!((clip.active.as_str(), clip.frame()), (name, index));
    }
    app.world.get_mut::<Flipbook>(actor).unwrap().follow_pose = false;
    *app.world.get_mut::<LocalTransform>(actor).unwrap() = pose(5.);
    app.step()?;
    assert_eq!(app.world.get::<Flipbook>(actor).unwrap().active, "Idle");
    Ok(())
}

fn keyed_clip(mode: Playback, speed: i16) -> io::Result<Flipbook> {
    let mut f = Flipbook {
        grid: Grid {
            columns: 8,
            ..Default::default()
        },
        image: AssetRef::new("actor.xrtex").unwrap(),
        ..Default::default()
    };
    let mut clip = SpriteClip {
        name: "Attack".into(),
        strip: Strip {
            first: 2,
            frames: 4,
            ticks: 2,
        },
        mode,
        keys: vec![],
    };
    for (index, ticks, cell, marker) in [
        (3, 3, None, "End"),
        (0, 1, Some(7), "Start"),
        (2, 4, Some(0), "Strike"),
    ] {
        clip.set_key(
            f.grid,
            FrameKey {
                index,
                ticks,
                cell,
                marker: marker.into(),
            },
        )?;
    }
    f.define(None, clip)?;
    f.set_speed(speed)?;
    f.play_clip("Attack", true)?;
    Ok(f)
}

#[test]
fn keyed_strips_sample_exact_atlas_frames_in_both_directions_and_resume_silently() -> io::Result<()>
{
    let mut s = keyed_clip(Playback::Once, 100)?;
    assert_eq!(s.period(), 10);
    let frames = |s: &mut Flipbook| {
        (0..10)
            .map(|_| {
                let i = s.frame();
                s.advance(1);
                i
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(frames(&mut s), [7, 3, 3, 0, 0, 0, 0, 5, 5, 5]);
    assert!(s.completed && !s.playing);
    s.playing = true;
    assert!(!s.advance(2) && !s.playing);
    s.set_speed(-100)?;
    s.play_clip("Attack", true)?;
    assert_eq!(frames(&mut s), [5, 5, 5, 0, 0, 0, 0, 3, 3, 7]);
    assert!(s.completed && !s.playing);
    s.playing = true;
    assert!(!s.advance(2) && !s.playing);
    s.seek_frame(2)?;
    assert_eq!(s.frame(), 0);
    s.playing = true;
    let mut cues = vec![];
    s.advance_with_markers(2, |_, k, n| cues.push((k.index, n)));
    assert!(cues.is_empty());
    assert!(!s.completed);
    let saved = s.clone();
    assert!(s.seek_frame(4).is_err() && s.set_speed(1601).is_err());
    assert_eq!(saved, s);
    Ok(())
}

#[test]
fn reduced_steps_match_per_tick_marker_counts_for_all_modes_speeds_and_checkpoints()
-> io::Result<()> {
    use xrack_ecs::{Inspection, Reflect};
    for mode in [Playback::Loop, Playback::PingPong, Playback::Once] {
        for rate in [-1600, -125, -33, 0, 33, 100, 275, 1600] {
            let mut s = keyed_clip(mode, rate)?;
            let clock = s.period();
            assert_eq!(clock, if mode == Playback::PingPong { 16 } else { 10 });
            for dt in [1, 1, 5, 8, 19, 73, 127] {
                let mut single = Flipbook::from_fields(&Inspection::collect(&s).stored).unwrap();
                assert_eq!(single, s);
                let mut counts = [0; 4];
                let mut first = Vec::new();
                let mut completed = 0;
                let mut cycles = 0;
                for _ in 0..dt {
                    let (end, loops) = single.advance_with_markers(1, |_, key, n| {
                        let i = key.index as usize;
                        if counts[i] == 0 {
                            first.push(i);
                        }
                        counts[i] += n;
                    });
                    completed += u32::from(end);
                    cycles += loops;
                }
                let mut grouped = Vec::new();
                let result =
                    s.advance_with_markers(dt, |_, key, n| grouped.push((key.index as usize, n)));
                assert_eq!(result, (completed == 1, cycles), "{mode:?} {rate} {dt}");
                assert_eq!(
                    grouped,
                    first
                        .into_iter()
                        .map(|i| (i, counts[i]))
                        .collect::<Vec<_>>(),
                    "{mode:?} {rate} {dt}"
                );
                assert_eq!(s, single, "{mode:?} {rate} {dt}");
            }
        }
    }
    Ok(())
}

#[test]
fn marker_order_tracks_real_frame_boundaries_and_large_steps_stay_bounded() -> io::Result<()> {
    let mut s = keyed_clip(Playback::PingPong, 100)?;
    let mut markers = vec![];
    let mut cells = vec![];
    for i in 1..=16 {
        cells.push(s.frame());
        s.advance_with_markers(1, |_, key, n| markers.push((i, key.marker.clone(), n)));
    }
    assert_eq!(cells, [7, 3, 3, 0, 0, 0, 0, 5, 5, 5, 0, 0, 0, 0, 3, 3]);
    assert_eq!(
        markers,
        [
            (1, "Start".into(), 1),
            (3, "Strike".into(), 1),
            (7, "End".into(), 1),
            (10, "Strike".into(), 1),
            (16, "Start".into(), 1)
        ]
    );
    s.set_speed(-1600)?;
    let mut visits = vec![];
    let (finished, cycles) =
        s.advance_with_markers(u64::MAX, |_, key, n| visits.push((key.index, n)));
    assert_eq!((finished, cycles), (false, u64::MAX));
    assert_eq!(visits.len(), 3);
    assert!(visits.iter().all(|(_, n)| *n == u64::MAX));
    Ok(())
}

#[test]
fn preset_strips_transient_frame_state_and_key_edits_are_atomic() -> io::Result<()> {
    let mut s = keyed_clip(Playback::Once, -125)?;
    let original = s.clone();
    s.advance(3);
    assert_eq!(s.subtick, 75);
    assert_eq!(
        AtlasPreset::decode(&AtlasPreset::Sprite(s.clone()).encode()?)?,
        AtlasPreset::Sprite(original)
    );
    let mut clip = s.clips[0].clone();
    for invalid in [
        FrameKey {
            index: 4,
            ticks: 1,
            ..Default::default()
        },
        FrameKey {
            index: 2,
            cell: Some(8),
            ..Default::default()
        },
        FrameKey {
            index: 1,
            marker: "bad\nmarker".into(),
            ..Default::default()
        },
        FrameKey {
            index: 1,
            marker: "a".repeat(65),
            ..Default::default()
        },
    ] {
        assert!(clip.set_key(s.grid, invalid).is_err());
        assert_eq!(clip, s.clips[0]);
    }
    clip.set_key(
        s.grid,
        FrameKey {
            index: 2,
            ..Default::default()
        },
    )?;
    assert_eq!(clip.frame_cell(2), Some(4));
    assert_eq!(clip.frame_ticks(2), Some(2));
    clip.keys.reverse();
    let prior = s.clone();
    assert!(s.define(Some("Attack"), clip).is_err());
    assert_eq!(s, prior);
    Ok(())
}

#[test]
fn sprite_uses_the_authored_state_clip_even_when_poses_match()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        GameApp,
        animation::{Animator, AnimatorPlugin, MotionPlayback, Pose},
        graph::{MotionGraph, NodeKind},
        transform::LocalTransform,
    };
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    app.add_plugin(AnimatorPlugin)?;
    let mut art = Flipbook {
        grid: Grid {
            columns: 6,
            ..Default::default()
        },
        follow_pose: true,
        ..Default::default()
    };
    for (name, first) in [("Idle", 0), ("Rest", 3)] {
        art.define(
            None,
            SpriteClip {
                keys: vec![],
                name: name.into(),
                strip: Strip {
                    first,
                    frames: 3,
                    ticks: 1,
                },
                mode: Playback::Loop,
            },
        )?;
    }
    let mut graph = MotionGraph::default();
    let other = graph.graph.add(
        NodeKind::State {
            pose: Pose::Idle,
            clip: "Rest".into(),
            repeat: true,
        },
        50,
        20,
    )?;
    let actor = app.world.spawn((
        LocalTransform::default(),
        Animator::default(),
        graph,
        MotionPlayback::default(),
        art,
    ));
    app.step()?;
    assert_eq!(app.world.get::<Flipbook>(actor).unwrap().active, "Idle");
    app.world
        .get_mut::<MotionPlayback>(actor)
        .unwrap()
        .travel(other, true);
    app.step()?;
    assert_eq!(app.world.get::<Flipbook>(actor).unwrap().active, "Rest");
    assert_eq!(app.world.get::<Flipbook>(actor).unwrap().frame(), 3);
    let sprite = app.world.get_mut::<Flipbook>(actor).unwrap();
    sprite.seek_frame(2)?;
    sprite.subtick = 75;
    app.world
        .get_mut::<MotionPlayback>(actor)
        .unwrap()
        .travel(1, false);
    app.step()?;
    let sprite = app.world.get::<Flipbook>(actor).unwrap();
    assert_eq!(sprite.active, "Idle");
    assert_eq!(
        (sprite.frame(), sprite.subtick, sprite.pending_start),
        (2, 75, false)
    );
    app.world
        .get_mut::<MotionPlayback>(actor)
        .unwrap()
        .start(other, true);
    app.step()?;
    let sprite = app.world.get::<Flipbook>(actor).unwrap();
    assert_eq!(
        (sprite.frame(), sprite.subtick, sprite.pending_start),
        (3, 0, true)
    );
    Ok(())
}

#[test]
fn queued_one_shots_match_small_steps_and_preserve_order_through_checkpoints() -> io::Result<()> {
    use xrack_ecs::Inspection;
    for speed in [125, -125, 1600, -1600] {
        let mut sprite = keyed_clip(Playback::Once, speed)?;
        let mut tail = sprite.clips[0].clone();
        tail.name = "Recover".into();
        sprite.define(None, tail.clone())?;
        tail.name = "Idle".into();
        tail.mode = Playback::Loop;
        sprite.define(None, tail)?;
        sprite.queue_clip("Recover")?;
        sprite.queue_clip("Idle")?;
        let before = sprite.clone();
        assert!(sprite.queue_clip("Attack").is_err());
        assert!(sprite.queue_clip("unknown").is_err());
        assert!(sprite.remove_clip("Recover").is_err());
        assert_eq!(sprite, before);
        let mut renamed = sprite.named("Recover").unwrap().clone();
        renamed.name = "Land".into();
        sprite.define(Some("Recover"), renamed)?;
        assert_eq!(sprite.queued, ["Land", "Idle"]);
        let mut preset = sprite.clone();
        preset.clear_queue();
        assert_eq!(
            AtlasPreset::decode(&AtlasPreset::Sprite(sprite.clone()).encode()?)?,
            AtlasPreset::Sprite(preset)
        );
        sprite.playing = false;
        assert!(!sprite.advance(20));
        sprite.playing = true;
        let mut fine = Flipbook::from_fields(&Inspection::collect(&sprite).stored)
            .map_err(io::Error::other)?;
        let mut once = vec![];
        let mut steps = vec![];
        sprite.advance_sequence(
            19,
            |_, _, _| {},
            |clip, frame| once.push((clip.to_string(), frame)),
        );
        for _ in 0..19 {
            fine.advance_sequence(
                1,
                |_, _, _| {},
                |clip, frame| steps.push((clip.to_string(), frame)),
            );
        }
        assert_eq!(once, steps);
        assert_eq!(
            once.iter().map(|v| v.0.as_str()).collect::<Vec<_>>(),
            ["Attack", "Land"]
        );
        assert_eq!(sprite, fine);
        assert_eq!(sprite.active, "Idle");
        assert!(sprite.queued.is_empty());
    }
    Ok(())
}

#[test]
fn queued_clip_boundaries_are_bounded_and_keep_original_finish_names() -> io::Result<()> {
    let mut sprite = keyed_clip(Playback::Once, 1600)?;
    for _ in 0..Flipbook::MAX_QUEUED {
        sprite.queue_clip("Attack")?;
    }
    assert!(sprite.queue_clip("Attack").is_err());
    assert!(!sprite.play_clip("Attack", false)?);
    assert_eq!(sprite.queued.len(), Flipbook::MAX_QUEUED);
    sprite.play_clip("Attack", true)?;
    assert!(sprite.queued.is_empty());
    sprite.queue_clip("Attack")?;
    let mut ends = 0;
    sprite.advance_sequence(
        u64::MAX,
        |_, _, _| {},
        |name, frame| {
            assert_eq!(name, "Attack");
            assert_eq!(frame, 5);
            ends += 1;
        },
    );
    assert_eq!(ends, 2);
    assert!(sprite.completed);
    sprite.queue_clip("Attack")?;
    assert!(sprite.playing && !sprite.completed);
    Ok(())
}

#[test]
fn frame_progress_preserves_reverse_ping_pong_and_variant_phase() -> io::Result<()> {
    for speed in [50, -50] {
        let mut f = keyed_clip(Playback::PingPong, speed)?;
        let mut variant = f.named("Attack").unwrap().clone();
        variant.name = "Shield".into();
        variant.set_key(
            f.grid,
            FrameKey {
                index: 2,
                ticks: 8,
                cell: Some(6),
                marker: "Block".into(),
            },
        )?;
        f.define(None, variant)?;
        f.set_frame_and_progress(2, 0.25)?;
        assert_eq!(f.frame_progress(), 0.25);
        f.playing = false;
        assert!(f.switch_preserving_frame("Shield")?);
        assert!(!f.playing);
        assert_eq!(
            (f.logical_frame(), f.frame(), f.frame_progress()),
            (2, 6, 0.25)
        );
        let before = f.clone();
        assert!(f.set_frame_and_progress(2, f64::NAN).is_err());
        assert!(f.switch_preserving_frame("missing").is_err());
        assert_eq!(before, f);
        f.playing = true;
        f.advance_with_markers(1, |_, _, _| panic!("a seek must not replay the marker"));
        assert_eq!(f.frame_progress(), if speed > 0 { 0.3125 } else { 0.1875 });
    }
    let mut f = keyed_clip(Playback::PingPong, 100)?;
    f.advance(10);
    assert_eq!(f.logical_frame(), 2);
    f.set_frame_and_progress(2, 0.75)?;
    f.advance(1);
    assert_eq!(f.frame_progress(), 0.5);
    Ok(())
}

#[test]
fn diagonal_masks_fall_back_then_reconnect_across_a_terrain_set() -> io::Result<()> {
    let mut t = Terrain::sample([3, 3], 16, |_| 0, |_| Surface::Grass)?;
    let mut set = TileSet::new(
        "shore.xrtex".into(),
        Grid {
            columns: 8,
            rows: 3,
            ..Default::default()
        },
    )?;
    let g = Surface::Grass.palette_index();
    set.tiles[g].terrain_set = 7;
    for (mask, first) in [(15, 2), (38, 3), (255, 4)] {
        set.tiles[g].rules_mut(mask).insert(
            mask,
            Strip {
                first,
                frames: 2,
                ticks: 1,
            },
        );
    }
    let plan = set.resolve(&t)?;
    assert_eq!(plan.frames()[0], 3);
    assert_eq!(plan.frames()[4], 4);
    t.paint_tiles(&[[2, 0]], Surface::Water, TileBrush::Stroke)?;
    assert_eq!(set.resolve(&t)?.frames()[4], 2);
    set.tiles[Surface::Water.palette_index()].terrain_set = 7;
    let mut p = set.resolve(&t)?;
    assert_eq!(p.frames()[4], 4);
    assert!(p.sample(1));
    assert_eq!(p.frames()[4], 5);
    assert!(!t.surfaces()[2].passable());
    let mut map = WorldMap::new([3, 3], [16, 16])?;
    map.scene.tileset = Some(set);
    map.scene.terrain = Some(t);
    assert_eq!(
        WorldMap::from_scene(&map.to_scene()?)?.scene.tileset,
        map.scene.tileset
    );
    Ok(())
}

#[test]
fn mixed_shore_patterns_and_weighted_examples_survive_roundtrip() -> io::Result<()> {
    let mut terrain = Terrain::sample([16, 8], 16, |_| 0, |_| Surface::Grass)?;
    let mut set = TileSet::new(
        "art/shore.xrtex".into(),
        Grid {
            columns: 8,
            rows: 2,
            ..Default::default()
        },
    )?;
    let g = Surface::Grass.palette_index();
    let strip = |first| Strip {
        first,
        ..Default::default()
    };
    let mut painted = vec![None; 128];
    for (i, n) in [(17, 5), (18, 5), (19, 7)] {
        painted[i] = Some(strip(n));
    }
    assert_eq!(set.learn_patterns(&terrain, Surface::Grass, &painted)?, 1);
    assert_eq!(set.tiles[g].patterns[0].variants[0].weight, 2);
    let before = set.clone();
    painted[20] = Some(strip(99));
    assert!(
        set.learn_patterns(&terrain, Surface::Grass, &painted)
            .is_err()
    );
    assert_eq!(set, before);
    let a = set.resolve(&terrain)?;
    assert!(a.frames().contains(&5) && a.frames().contains(&7));
    assert_eq!(a.frames(), set.resolve(&terrain)?.frames());
    terrain.paint_tiles(&[[1, 0]], Surface::Water, TileBrush::Stroke)?;
    terrain.paint_tiles(&[[2, 1]], Surface::Road, TileBrush::Stroke)?;
    set.tiles[g].patterns.insert(
        0,
        TerrainPattern {
            neighbors: [(1, Surface::Water), (2, Surface::Road)].into(),
            variants: vec![TileVariant {
                strip: Strip {
                    first: 10,
                    frames: 2,
                    ticks: 1,
                },
                weight: 1,
            }],
            ..Default::default()
        },
    );
    let mut map = WorldMap::new([16, 8], [16, 16])?;
    map.scene.terrain = Some(terrain.clone());
    map.scene.tileset = Some(set.clone());
    let map = WorldMap::from_scene(&map.to_scene()?)?;
    let mut plan = map.scene.tileset.unwrap().resolve(&terrain)?;
    assert_eq!(plan.frames()[17], 10);
    assert_eq!(plan.frames()[100], a.frames()[100]);
    assert!(plan.sample(1));
    assert_eq!(plan.frames()[17], 11);
    set.tiles[g].patterns[0].variants[0].weight = 0;
    assert!(set.resolve(&terrain).is_err());
    Ok(())
}
