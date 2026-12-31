use super::*;
use serde_json::json;
use std::fs;

#[test]
fn tiled_json_and_xml_keep_the_same_negative_regions_and_animated_ids() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let sheet = dir.path().join("tiles.png");
    let mut data = vec![];
    let colors = [[30, 60, 90, 255], [200, 122, 65, 255]];
    let mut pixels = vec![];
    for _ in 0..8 {
        for color in colors {
            pixels.extend(color.repeat(8));
        }
    }
    xrack_assets::write_rgba_png(&mut data, [16, 8], &pixels)?;
    fs::write(&sheet, data).unwrap();
    fs::write(dir.path().join("island.tsx"),r#"<tileset columns="2" tilewidth="8" tileheight="8" tilecount="2">
      <image source="tiles.png"/><tile id="0">
       <properties><property name="hit_points" type="int" value="3"/><property name="action" value="break"/></properties>
       <objectgroup><object x="0" y="0" width="4" height="8"/><object x="4" y="6"><polygon points="0,0 4,0 2,2"/></object></objectgroup>
       <animation><frame tileid="0" duration="180"/><frame tileid="1" duration="70"/></animation></tile>
      </tileset>"#).unwrap();
    let tmx = dir.path().join("island.tmx");
    fs::write(
        &tmx,
        r#"<map orientation="orthogonal" infinite="1" tilewidth="8" tileheight="8">
      <tileset firstgid="1" source="island.tsx"/>
      <group opacity="0.5"><layer id="4" name="Bank"><data encoding="csv">
        <chunk x="-33" y="-1" width="2" height="1">1,2684354562</chunk>
      </data></layer></group></map>"#,
    )
    .unwrap();
    let json = dir.path().join("island.tmj");
    fs::write(
        &json,
        json!({
            "orientation":"orthogonal","tilewidth":8,"tileheight":8,"infinite":true,
            "tilesets":[{"firstgid":1,"source":"island.tsx"}],
            "layers":[{"type":"tilelayer","id":4,"name":"Bank","opacity":0.5,"encoding":"base64",
              "chunks":[{"x":-33,"y":-1,"width":2,"height":1,"data":"AQAAAAIAAKA="}]}]
        })
        .to_string(),
    )
    .unwrap();
    let import = Imported::open(dir.path(), &tmx)?;
    let other = Imported::open(dir.path(), &json)?;
    assert_eq!(import.index, other.index);
    assert_eq!(import.map.get(4, [-32, -1]).unwrap().transform, 5);
    for region in import.map.regions() {
        assert_eq!(
            import.map.encode_chunk(region)?,
            other.map.encode_chunk(region)?
        );
    }
    let rock = &import.map.palette[&1];
    assert_eq!(rock.sample(180), "tile-2");
    assert_eq!(rock.outlines.len(), 2);
    assert_eq!(rock.hit_points, 3);
    assert!(rock.solid && rock.occludes);
    let path = dir.path().join("level.xrworld");
    let mut lighting = Lighting {
        ambient: [0.2, 0.4, 0.6],
        ..Default::default()
    };
    lighting
        .lights
        .push(Lamp::point([-253., -8.], 45., [1., 0.6, 0.2]));
    let page = lighting.bake([[-272., -16.], [-232., 0.]], [12, 6], &[], 4, |_| {
        Receiver::default()
    })?;
    let index = import.write_lit(&path, AtlasSettings::default(), Some(&page))?;
    let page_path = dir.path().join(index.light_map.as_ref().unwrap());
    let content = fs::read(&page_path).unwrap();
    assert_eq!(
        index
            .load_light_map(|_| Ok(content.clone()))?
            .unwrap()
            .indirect,
        page.indirect
    );
    let mut stale = index.clone();
    stale.palette.get_mut(&1).unwrap().occludes = false;
    assert!(stale.load_light_map(|_| Ok(content.clone())).is_err());
    assert!(
        index
            .load_light_map(|_| Ok(content[..content.len() - 1].to_vec()))
            .is_err()
    );
    assert!(LightMap::decode(&content[..content.len() - 1], index.light_key()?).is_err());
    let mut nan = content.clone();
    nan[36..40].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(LightMap::decode(&nan, index.light_key()?).is_err());
    let mut catalog = xrack_assets::AssetDatabase::default();
    catalog
        .register("level", "level.xrworld".into(), Default::default())
        .unwrap();
    let mut docs = BTreeMap::new();
    crate::atelier::dependencies::include(dir.path(), &mut catalog, &mut docs)
        .map_err(|e| e.to_string())?;
    let dependencies = &catalog.source("level").unwrap().inputs;
    assert!(
        dependencies
            .iter()
            .any(|p| p.extension().is_some_and(|e| e == "xrlight"))
    );
    assert!(
        dependencies
            .iter()
            .any(|p| p.extension().is_some_and(|e| e == "png"))
    );
    assert!(
        dependencies
            .iter()
            .any(|p| p.extension().is_some_and(|e| e == "xratlas"))
    );
    assert_eq!(
        dependencies
            .iter()
            .filter(|p| p.extension().is_some_and(|e| e == "xrchunk"))
            .count(),
        index.chunks.len()
    );
    let editable = Imported::reopen(&path)?;
    assert_eq!(editable.map.get(4, [-32, -1]), import.map.get(4, [-32, -1]));
    for item in &editable.images {
        assert_eq!(
            item.image,
            import
                .images
                .iter()
                .find(|v| v.key == item.key)
                .unwrap()
                .image
        );
    }
    let book = Bundle::open(&dir.path().join(index.atlas.as_ref().unwrap()))?;
    assert_eq!(book.book.sprites.len(), 2);
    let (mut map, mut disk) = Disk::open(&path)?;
    assert_eq!(map.regions().count(), 0);
    let window = index.window([0., 0.], [[-272., -16.], [-232., 0.]])?;
    map.stream(window.clone(), &mut disk)?;
    let hit = map.damage(4, [-33, -1], 3)?.unwrap();
    assert_eq!(hit.action.as_deref(), Some("break"));
    assert_eq!(hit.shapes.len(), 2);
    map.stream([], &mut disk)?;
    disk.flush(&mut map)?;
    let (mut loaded, mut disk) = Disk::open(&path)?;
    assert!(disk.index().light_map.is_none());
    loaded.stream(window.clone(), &mut disk)?;
    assert!(loaded.get(4, [-33, -1]).is_none());
    assert_eq!(loaded.get(4, [-32, -1]).unwrap().id, 2);
    let bad = disk.names[&Region::locate(4, [-32, -1]).0].clone();
    fs::write(dir.path().join(bad), b"bad").unwrap();
    let (mut empty, mut other) = Disk::open(&path)?;
    assert!(empty.stream(window, &mut other).is_err());
    assert_eq!(empty.regions().count(), 0);
    Ok(())
}

#[test]
fn staggered_and_hexagonal_offset_coordinates_include_negative_rows() -> Result<()> {
    for orientation in ["hexagonal", "staggered"] {
        for axis in ["x", "y"] {
            for parity in ["even", "odd"] {
                let source = json!({
                    "tilewidth":36,"tileheight":30,"orientation":orientation,"hexsidelength":10,
                    "staggeraxis":axis,"staggerindex":parity
                });
                let p = Projection::new(&source)?;
                for n in [-3, -2, 0, 1, 2] {
                    let [x, y] = if axis == "y" { [0, n] } else { [n, 0] };
                    let cell = p.cell(x, y)?;
                    let center = p.layout.center(cell);
                    assert_eq!(p.layout.pick(center), Some(cell));
                    let shifted = (n % 2 == 0) == (parity == "even");
                    let k = usize::from(axis == "x");
                    assert!(
                        (center[k] - p.layout.size[k] * if shifted { 1. } else { 0.5 }).abs()
                            < 0.001
                    );
                }
                assert_eq!(
                    p.tile(0x30000001).unwrap().transform,
                    if orientation == "hexagonal" { 24 } else { 4 }
                );
            }
        }
    }
    Ok(())
}

#[test]
fn object_geometry_templates_and_visibility_survive_cooking() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("map.tmx");
    std::fs::write(
        dir.path().join("sprite.png"),
        super::super::tests::png([8, 8], [200, 10, 30, 255]),
    )
    .unwrap();
    std::fs::write(dir.path().join("s.tsx"),r#"<tileset columns="1" tilewidth="8" tileheight="8" tilecount="1"><image source="sprite.png"/></tileset>"#).unwrap();
    std::fs::write(dir.path().join("prop.tx"),r#"<template><tileset source="s.tsx" firstgid="1"/><object gid="1" width="8" height="8"><properties><property name="mass" type="int" value="2"/></properties></object></template>"#).unwrap();
    std::fs::write(
        &file,
        r##"<map orientation="orthogonal" tilewidth="8" tileheight="8">
<tileset firstgid="7" source="s.tsx"/><objectgroup name="Interactive" id="1" offsetx="2">
<object id="1" x="5" y="16" template="prop.tx" visible="0"/>
<object id="2" x="0" y="0"><polygon points="0,0 20,0 0,20"/></object>
<object id="3" x="10" y="0" rotation="90"><polyline points="0,0 4,0 4,2"/></object>
<object id="4" x="0" y="0"><text color="#FF8080">Test</text></object>
</objectgroup></map>"##,
    )
    .unwrap();
    let imported = Imported::open(dir.path(), &file)?;
    let out = dir.path().join("map.xrworld");
    imported.write(&out, AtlasSettings::default())?;
    let reloaded = Imported::reopen(&out)?;
    assert_eq!(imported.index.landmarks, reloaded.index.landmarks);
    let list = &reloaded.index.landmarks;
    assert!(matches!(list[0].shape, ObjectShape::Tile(Tile { id: 7, .. })) && !list[0].visible);
    assert_eq!(list[0].properties["mass"], 2);
    assert!(matches!(list[3].shape, ObjectShape::Text(_)));
    let p = list[2].waypoint(3., [2., 0.]).unwrap();
    assert!((p[0] - 12.).abs() < 0.001 && (p[1] - 3.).abs() < 0.001);
    let hits = reloaded.index.objects_at([6., 5.], [0.; 2], 0.);
    assert_eq!(hits.iter().map(|v| v.id).collect::<Vec<_>>(), vec![2]);
    Ok(())
}

fn sparse_world() -> Result<Imported> {
    let mut world = Imported::parse(
        &serde_json::to_vec(&json!({
           "orientation":"orthogonal","tilewidth":8,"tileheight":8,
           "tilesets":[{"firstgid":1,"tilewidth":8,"tileheight":8,"columns":1,"tilecount":1}],
           "layers":[{"id":1,"name":"route","type":"tilelayer","width":1,"height":1,"data":[1]}]
        }))
        .unwrap(),
    )?;
    let mut im = Image::blank([8, 8])?;
    im.put([0, 0], [255; 4]);
    world.images.push(SpriteInput::centered("tile-1", im));
    Ok(world)
}
#[test]
fn unresident_chunks_survive_edit_eviction_and_save_as() -> Result<()> {
    let mut input = sparse_world()?;
    let dir = tempfile::tempdir().unwrap();
    input.map.transaction((0..620).map(|i| Edit {
        layer: 1,
        at: [i * 32, 0],
        value: Some(Tile::new(1)),
    }))?;
    let p = dir.path().join("first.xrworld");
    input.write(&p, AtlasSettings::default())?;
    let mut w = Imported::reopen(&p)?;
    assert_eq!(w.map.regions().count(), 512);
    let area = |k: f32| [[k * 256., 0.], [k * 256. + 44., 14.]];
    w.open_window(area(600.))?;
    assert!(w.map.regions().count() < 5);
    assert!(w.map.get(1, [600 * 32, 0]).is_some());
    let patch = w.map.transaction([Edit {
        layer: 1,
        at: [600 * 32, 0],
        value: None,
    }])?;
    w.open_window(area(0.))?;
    assert!(w.map.get(1, [0, 0]).is_some());
    let copy = dir.path().join("other/second.xrworld");
    let i = w.write(&copy, AtlasSettings::default())?;
    assert_eq!(i.chunks.len(), 620);
    let mut loaded = Imported::reopen(&copy)?;
    loaded.open_window(area(600.))?;
    assert!(loaded.map.get(1, [600 * 32, 0]).is_none());
    loaded.open_window(area(619.))?;
    assert!(loaded.map.get(1, [619 * 32, 0]).is_some());
    w.apply_history(&patch.previous)?;
    assert_eq!(w.map.get(1, [600 * 32, 0]), Some(Tile::new(1)));
    let mut old = Imported::reopen(&p)?;
    old.open_window(area(600.))?;
    assert!(old.map.get(1, [600 * 32, 0]).is_some());
    Ok(())
}

#[test]
fn prefetch_discards_late_replies_and_only_swaps_a_verified_window() -> Result<()> {
    let mut input = sparse_world()?;
    input.map.transaction([32, 64].map(|x| Edit {
        layer: 1,
        at: [x, 0],
        value: Some(Tile::new(1)),
    }))?;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("test.xrworld");
    let index = input.write(&p, AtlasSettings::default())?;
    let mut pager = Pager::new(&index)?;
    let mut map = index.world()?;
    let region = |i| Region {
        layer: 1,
        chunk: [i, 0],
    };
    let get = |f: &Fetch| fs::read(dir.path().join(&f.file)).unwrap();
    let stale = pager.plan(&map, [region(0)])?.remove(0);
    let mut replies = pager.plan(&map, [region(1), region(2)])?;
    assert!(!pager.accept(&stale, get(&stale))?);
    replies.reverse();
    assert!(pager.accept(&replies[0], get(&replies[0]))?);
    assert!(!pager.commit(&mut map)?);
    assert!(pager.accept(&replies[1], vec![0; 5]).is_err());
    assert_eq!(map.regions().count(), 0);
    pager.accept(&replies[1], get(&replies[1]))?;
    assert!(pager.commit(&mut map)?);
    map.transaction([Edit {
        layer: 1,
        at: [32, 0],
        value: None,
    }])?;
    let root = dir.path().to_owned();
    let io = RegionIo::new(move |n| fs::read(root.join(n)).map_err(|e| e.to_string()))?;
    let todo = pager.prefetch(&index, &map, [[0.; 2], [8.; 2]], [12., 0.], 0, 3)?;
    io.submit(&pager, todo)?;
    let start = std::time::Instant::now();
    while !io.poll(&mut pager, &mut map)? {
        assert!(start.elapsed().as_secs() < 10);
        std::thread::yield_now();
    }
    assert_eq!(map.get(1, [0, 0]), Some(Tile::new(1)));
    assert_eq!(pager.changes().len(), 1);
    assert!(pager.plan(&map, [region(1)])?.is_empty());
    assert!(pager.commit(&mut map)?);
    assert_eq!(map.get(1, [32, 0]), None);
    Ok(())
}

#[test]
fn regional_baking_replaces_just_changed_footprints_and_checks_external_maps() -> Result<()> {
    let mut w = sparse_world()?;
    w.map.transaction([Edit {
        layer: 1,
        at: [3200, 0],
        value: Some(Tile::new(1)),
    }])?;
    let dir = tempfile::tempdir().unwrap();
    let section = |x: f32, c| LightMap {
        bounds: [[x, 0.], [x + 16., 16.]],
        size: [2, 2],
        direct: vec![[1.; 3]; 4],
        indirect: vec![[c; 3]; 4],
        distance: vec![1.; 4],
        ao: vec![0.75; 4],
    };
    w.freeze_region(section(0., 0.1))?;
    w.freeze_region(section(25600., 0.8))?;
    let path = dir.path().join("lit.xrworld");
    let initial = w.write(&path, Default::default())?;
    assert_eq!(initial.irradiance.len(), 2);
    let mut loaded = Imported::reopen(&path)?;
    let a = loaded.preview_pages([[0., 0.], [16., 16.]])?.unwrap();
    assert!((a.indirect[0][0] - 0.1).abs() < 1e-4);
    loaded.map.transaction([Edit {
        layer: 1,
        at: [0, 0],
        value: None,
    }])?;
    let second = loaded.write(&dir.path().join("copy/moved.xrworld"), Default::default())?;
    assert_eq!(second.irradiance.len(), 1);
    assert_eq!(second.irradiance[0].file, initial.irradiance[1].file);
    loaded.freeze_region(section(0., 0.3))?;
    let replaced = loaded.write(&path, Default::default())?;
    assert_eq!(replaced.irradiance.len(), 2);
    let mut reads = 0;
    let light = replaced
        .visible_light([[0., 0.], [16., 16.]], [2, 2], |n| {
            reads += 1;
            Ok(fs::read(dir.path().join(n)).unwrap())
        })?
        .unwrap();
    assert_eq!(reads, 1);
    assert!((light.indirect[0][1] - 0.3).abs() < 1e-5);
    let mut invalid = replaced.clone();
    invalid.lights.ambient = [2.; 3];
    assert!(
        invalid
            .visible_light([[0.; 2], [15.; 2]], [2; 2], |n| Ok(fs::read(
                dir.path().join(n)
            )
            .unwrap()))
            .is_err()
    );
    Ok(())
}

#[test]
fn tiled_modes_origins_and_repeating_images_survive_import_and_cooking() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let mut png = vec![];
    xrack_assets::write_rgba_png(&mut png, [8; 2], &[255; 256])?;
    fs::write(dir.path().join("sky.png"), png).unwrap();
    let file = dir.path().join("source.tmx");
    fs::write(&file,r#"<map orientation="orthogonal" tilewidth="8" tileheight="8" parallaxoriginx="120">
    <tileset firstgid="1" columns="1" tilecount="1" tilewidth="8" tileheight="8"><image source="sky.png"/></tileset>
    <imagelayer name="sky" id="1" repeatx="1" mode="screen" parallaxx="0.6"><image source="sky.png"/></imagelayer>
    <layer name="path" id="2" width="1" height="1" mode="multiply"><data encoding="csv">1</data></layer>
    <objectgroup id="3" name="sun" mode="hard-light"/>
    </map>"#).unwrap();
    let import = Imported::open(dir.path(), &file)?;
    assert_eq!(import.warnings.len(), 1);
    assert!(import.warnings[0].contains("sun") && import.warnings[0].contains("hard-light"));
    let out = dir.path().join("sky.xrworld");
    import.write(&out, Default::default())?;
    let saved = Imported::reopen(&out)?;
    let sky = &saved.index.layers[0];
    assert_eq!(sky.translation([120., 10.]), [0.; 2]);
    assert!((sky.translation([130., 10.])[0] - 4.).abs() < 1e-4);
    assert_eq!(sky.blend, Blend::Screen);
    assert_eq!(sky.image.as_ref().unwrap().repeat, [true, false]);
    assert_eq!(saved.index.layers[1].blend, Blend::Multiply);
    Ok(())
}

#[test]
fn shared_surface_survives_tile_atlas_repack_with_companion_pages() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("tiles.tmj");
    let mut bytes = Vec::new();
    xrack_assets::write_rgba_png(&mut bytes, [8; 2], &[255; 256])?;
    fs::write(dir.path().join("stone.png"), bytes).unwrap();
    fs::write(
        dir.path().join("rock.xrm2d"),
        r#"{"settings":{"smooth":true,"cast":3},"emission":"stone.png"}"#,
    )
    .unwrap();
    fs::write(&main, json!({
        "orientation":"orthogonal","tilewidth":8,"tileheight":8,"parallaxoriginx":-16,
        "tilesets":[{"firstgid":1,"tilewidth":8,"tileheight":8,"columns":1,"tilecount":1,"image":"stone.png",
          "tiles":[{"id":0,"properties":[{"name":"xr_material","type":"file","value":"rock.xrm2d"}]}]}],
        "layers":[{"id":1,"mode":"screen","type":"tilelayer","width":1,"height":1,"data":[1]}]}).to_string()).unwrap();
    let w = Imported::open(dir.path(), &main)?;
    let path = dir.path().join("temp/map.xrworld");
    let first = w.write(&path, Default::default())?;
    let reload = Imported::reopen(&path)?;
    let book = reload.sprites(Default::default())?.book;
    let mat = book.material("tile-1", 7, Material::default())?;
    assert_eq!(mat.cast, 3);
    assert!(mat.smooth && mat.glow.is_some_and(|p| p >= 8));
    let second = reload.write(&dir.path().join("copy/map.xrworld"), Default::default())?;
    assert_eq!(first.atlas, second.atlas);
    assert_eq!(first.layers[0].blend, Blend::Screen);
    assert_eq!(first.layers[0].parallax_origin, [-16., 0.]);
    Ok(())
}

#[test]
fn a_broken_support_updates_the_navigation_mask_shadows_and_particle_field() -> Result<()> {
    let mut world = sparse_world()?;
    let tile = world.map.palette.get_mut(&1).unwrap();
    tile.hit_points = 1;
    tile.solid = true;
    tile.occludes = true;
    let p = world.map.layout.center([0; 2]);
    let bounds = [[-8.; 2], [24.; 2]];
    let check = |w: &Imported, solid: bool| -> Result<()> {
        let snapshot = w.index.contacts(&w.map, bounds, 0)?;
        let nav = snapshot.navigation(2., 0.)?;
        assert_eq!(nav.is_open(p.map(f64::from), |_| true), !solid);
        assert_eq!(snapshot.occlusion.is_empty(), !solid);
        assert_eq!(snapshot.collisions.edges().is_empty(), !solid);
        assert_eq!(snapshot.particles(2., 4.)?.shapes.is_empty(), !solid);
        Ok(())
    };
    check(&world, true)?;
    world.map.damage_at(1, [0, 0], 1, 0)?;
    check(&world, false)?;
    Ok(())
}

#[test]
fn a_mixed_light_map_keeps_remote_regions_and_undo_restores_the_visible_page() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let mut source = sparse_world()?;
    let make = |x: f32, value: f32| LightMap {
        bounds: [[x, 0.], [x + 16., 16.]],
        size: [2; 2],
        direct: vec![[0.; 3]; 4],
        indirect: vec![[value; 3]; 4],
        distance: vec![0.; 4],
        ao: vec![1.; 4],
    };
    source.freeze_base(make(0., 0.15))?;
    source.freeze_region(make(0., 0.3))?;
    source.freeze_region(make(128., 0.7))?;
    let file = dir.path().join("lit.xrworld");
    let catalog = source.write(&file, Default::default())?;
    assert!(catalog.light_map.is_some());
    assert_eq!(catalog.irradiance.len(), 2);
    let mut reread = Imported::reopen(&file)?;
    let mut previous = reread.light_revision();
    reread.clear_bakes([[0., 0.], [16., 16.]]);
    let cleared = reread.write(&dir.path().join("copy/cleared.xrworld"), Default::default())?;
    assert!(cleared.light_map.is_none());
    assert_eq!(cleared.irradiance, &catalog.irradiance[1..]);
    reread.exchange_lighting(&mut previous);
    let copy = reread.write(
        &dir.path().join("roundtrip/lit.xrworld"),
        Default::default(),
    )?;
    assert_eq!(copy.light_map, catalog.light_map);
    assert_eq!(copy.irradiance, catalog.irradiance);
    let sample = copy
        .visible_light([[0., 0.], [16., 16.]], [4, 4], |p| {
            Ok(fs::read(dir.path().join("roundtrip").join(p)).unwrap())
        })?
        .unwrap();
    assert!((sample.indirect[0][0] - 0.3).abs() < 1e-5);
    Ok(())
}
