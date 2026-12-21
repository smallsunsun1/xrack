use super::*;
use crate::{map::WorldMap, terrain::Terrain};
fn brush() -> Brush {
    Brush {
        species: Species::Fir,
        radius: 80,
        density: 95,
        scale: 100,
        seed: 15,
        max_slope: 35,
        mirror: true,
        erase: false,
    }
}
#[test]
fn mirrored_strokes_are_stable_terrain_aware_and_portable() -> io::Result<()> {
    let mut m = WorldMap::new([24, 16], [32, 32])?;
    let extent = m.extent().unwrap();
    let t = Terrain::sample(
        [48, 32],
        50,
        |_| 0,
        |[x, _]| {
            if x.abs() < 2. {
                Surface::Water
            } else {
                Surface::Grass
            }
        },
    )?;
    let g = Ground {
        extent,
        terrain: Some(&t),
    };
    let v = &mut m.scene.foliage;
    let line = |v: &mut Foliage, b: Brush| v.stroke(g, [55, 72], [401, 168], b, |_| true);
    let count = line(v, brush())?;
    assert!(count > 24 && count % 2 == 0);
    assert_eq!(line(v, brush())?, 0);
    let plants = v.plants().unwrap();
    for &Plant([x, z], s, size, seed) in plants {
        assert!(x.abs_diff(384) > 61);
        assert!(plants.contains(&Plant([767 - x, 511 - z], s, size, seed)));
    }
    let original = v.clone();
    assert!(
        line(
            v,
            Brush {
                radius: 0,
                ..brush()
            }
        )
        .is_err()
    );
    assert!(original.same_snapshot(v));
    assert_eq!(
        line(
            v,
            Brush {
                erase: true,
                ..brush()
            }
        )?,
        count
    );
    assert!(v.is_empty());
    *v = original;
    assert_eq!(WorldMap::from_tiled(&m.to_tiled()?)?, m);
    Ok(())
}
#[test]
fn cell_files_are_random_access_and_detect_corruption() -> io::Result<()> {
    let mut v = Foliage::default();
    let extent = [1200, 320];
    v.stroke(
        Ground {
            extent,
            terrain: None,
        },
        [20, 60],
        [1160, 120],
        brush(),
        |_| true,
    )?;
    let (index, mut bytes) = v.pack(extent)?;
    let base = std::env::temp_dir().join(format!("xrack-cells-{}.tmj", std::process::id()));
    let file = base.with_extension("xrf");
    std::fs::write(&file, &bytes)?;
    let source = PageFile::open(&base, &index, extent)?;
    assert_eq!(source.unpack()?, v);
    let pages = index.pages().unwrap();
    bytes[0] ^= 32;
    std::fs::write(&file, &bytes)?;
    assert!(source.read(pages[0].cell).is_err());
    assert!(source.read(pages[1].cell).is_ok());
    assert!(source.read([-12, 48]).is_err());
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn curve_keeps_bends_and_capacity_failure_rolls_back() -> io::Result<()> {
    let mut layer = Foliage::default();
    let ground = Ground {
        extent: [2048, 2048],
        terrain: None,
    };
    let trace = [[80, 110], [80, 670], [720, 670]];
    let mut wet = brush();
    wet.mirror = false;
    wet.density = 100;
    wet.radius = 46;
    wet.species = Species::Grass;
    assert!(layer.stroke_path(ground, &trace, wet, |_| true)? > 900);
    assert!(
        layer
            .plants()
            .unwrap()
            .iter()
            .all(|p| p.0[0] < 127 || p.0[1] >= 624)
    );
    let before = layer.clone();
    wet.radius = 1900;
    assert!(
        layer
            .stroke(ground, [1024, 1024], [1024, 1024], wet, |_| true)
            .is_err()
    );
    assert!(before.same_snapshot(&layer));
    assert!(layer.stroke_path(ground, &[], wet, |_| true).is_err());
    assert!(
        layer
            .stroke(ground, [0, 0], [u32::MAX, 0], wet, |_| true)
            .is_err()
    );
    Ok(())
}

#[test]
fn large_layer_roundtrips_and_reduces_distant_instances() -> io::Result<()> {
    let mut map = WorldMap::new([48; 2], [32; 2])?;
    let extent = map.extent().unwrap();
    let count = map.scene.foliage.stroke(
        Ground {
            extent,
            terrain: None,
        },
        [768; 2],
        [768; 2],
        Brush {
            radius: 1200,
            species: Species::Grass,
            density: 80,
            mirror: false,
            ..brush()
        },
        |_| true,
    )?;
    assert!(count > 10_000);
    let author_bytes = map.to_tiled()?;
    let (index, packed) = map.scene.foliage.pack(extent)?;
    let pages = index.pages().unwrap();
    let proxies = pages.iter().map(|p| p.proxies.len()).sum::<usize>();
    assert!(proxies * 4 < count);
    assert_eq!(packed.len(), count * 12);
    map.scene.foliage = index;
    let wire = map.to_tiled()?;
    assert_eq!(WorldMap::from_tiled(&wire)?, map);
    println!(
        "vegetation: {count} instances, {proxies} distant proxies, source {} B, index {} B, pages {} B",
        author_bytes.len(),
        wire.len(),
        packed.len()
    );
    Ok(())
}

#[test]
fn terrain_filter_rejects_steep_slopes_and_masked_cells() -> io::Result<()> {
    let ground = Terrain::sample([16, 16], 100, |[x, _]| (x * 90.) as i16, |_| Surface::Grass)?;
    let point = Ground {
        extent: [512; 2],
        terrain: Some(&ground),
    };
    let mut trees = Foliage::default();
    let count = trees.stroke(point, [256; 2], [256; 2], brush(), |_| true)?;
    assert_eq!(count, 0);
    let b = Brush {
        max_slope: 60,
        mirror: false,
        ..brush()
    };
    assert!(trees.stroke(point, [256; 2], [256; 2], b, |a| a[0] < 256)? > 0);
    assert!(trees.plants().unwrap().iter().all(|p| p.0[0] < 256));
    Ok(())
}

#[test]
fn a_new_road_clears_only_its_footprint_and_rebuilds_canopies() -> io::Result<()> {
    let before = Terrain::sample([16, 16], 100, |_| 0, |_| Surface::Grass)?;
    let mut after = before.clone();
    after.stroke_path(
        &[[-4., 0.], [4., 0.]],
        2.,
        crate::terrain::Brush::GradeRoad { max_percent: 12 },
        false,
        1.,
    )?;
    let extent = [512, 256];
    let kept = Plant([256, 230], Species::Oak, 95, 2);
    let mut source = Foliage(Arc::new(Data::Inline(vec![
        Plant([256, 128], Species::Fir, 110, 1),
        kept,
    ])));
    let old = source.clone();
    let (mut pages, _) = source.pack(extent)?;
    assert!(pages.clear_new_corridors(extent, &before, &after).is_err());
    assert_eq!(source.clear_new_corridors(extent, &before, &after)?, 1);
    assert_eq!(source.plants().unwrap(), &[kept]);
    let (pages, _) = source.pack(extent)?;
    assert_eq!(pages.pages().unwrap()[0].proxies[0].center, kept.0);
    assert_eq!(old.len(), 2);
    Ok(())
}
