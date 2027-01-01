use super::*;

#[test]
fn replay_keeps_the_scene_path_and_stacking_order_of_repeat_painters() {
    let bounds = Rect::new(0.0, 0.0, 64.0, 48.0);
    let mut geometry = Geometry::new(bounds, 1.0, wgpu::TextureFormat::Rgba8Unorm, true);
    let paths = [
        PaintPath::Child([0]),
        PaintPath::RepeatItem([1, 0]),
        PaintPath::Child([2]),
        PaintPath::RepeatItem([1, 1]),
    ];
    let replay = geometry.replay_index.as_mut().unwrap();
    for (index, path) in paths.into_iter().enumerate() {
        replay.children.push(Some(IndexedChild {
            group: 0,
            path,
            item: index,
            clipped_surface: false,
        }));
        geometry
            .index
            .add(Rect::new(index as f32 * 4.0, 0.0, 24.0, 24.0), 1);
    }
    assert_eq!(replay.entry_for_path(&[1, 1]), Some(3));
    assert_eq!(replay.entry_for_path(&[2]), Some(2));
    let mut damage = DamageRegions::default();
    assert!(damage.insert(Rect::new(13.0, 3.0, 2.0, 2.0)));
    let replay = geometry.damaged_children(&damage).unwrap();
    let actual: Vec<_> = replay[&[][..]].iter().map(|entry| entry.path).collect();
    assert_eq!(actual, paths);
}

#[test]
fn skipping_earlier_rows_keeps_tall_overlapping_damage() {
    let mut regions = DamageRegions::default();
    assert!(regions.insert(Rect::new(0.0, 0.0, 2.0, 100.0)));
    for row in 0..64 {
        assert!(regions.insert(Rect::new(4.0, row as f32 * 3.0, 2.0, 1.0)));
    }
    assert_eq!(regions.rectangles().len(), 65);
    assert!(regions.insert(Rect::new(1.0, 95.0, 2.0, 2.0)));
    assert_eq!(regions.rectangles().len(), 65);
    assert_eq!(
        regions.rectangles()[0].as_rect(),
        Rect::new(0.0, 0.0, 3.0, 100.0)
    );
}

#[test]
fn full_damage_list_merges_nearby_updates_but_not_sparse_sets() {
    let mut regions = DamageRegions::default();
    for index in 0..COMPACT_REGIONS {
        assert!(regions.insert(Rect::new(index as f32 * 30.0, 0.0, 24.0, 10.0)));
    }
    assert!(regions.insert(Rect::new(COMPACT_REGIONS as f32 * 30.0, 0.0, 24.0, 10.0)));
    assert_eq!(regions.rectangles().len(), COMPACT_REGIONS);
    assert_eq!(regions.rectangles().last().unwrap().width, 54);
    assert!(regions.merged_to_fit);

    assert!(regions.insert(Rect::new(5000.0, 100.0, 24.0, 10.0)));
    assert_eq!(regions.rectangles().len(), COMPACT_REGIONS);
    assert_eq!(regions.rectangles().last().unwrap().x, 5000);

    let mut sparse = DamageRegions::default();
    for index in 0..MAX_REGIONS {
        assert!(sparse.insert(Rect::new(index as f32 * 80.0, 0.0, 24.0, 10.0)));
    }
    assert!(!sparse.merged_to_fit);
    let expected = sparse;
    assert!(!sparse.insert(Rect::new(5100.0, 100.0, 24.0, 10.0)));
    assert_eq!(sparse, expected);
}

#[test]
fn paint_work_reports_a_painter_in_each_region_it_overlaps() {
    let mut index = PaintIndex::new(Rect::new(0.0, 0.0, 100.0, 100.0));
    index.add(Rect::new(0.0, 0.0, 40.0, 12.0), 3);
    index.add(Rect::new(20.0, 0.0, 12.0, 12.0), 5);
    let mut regions = DamageRegions::default();
    assert!(regions.insert(Rect::new(2.0, 2.0, 4.0, 4.0)));
    assert!(regions.insert(Rect::new(20.0, 2.0, 4.0, 4.0)));
    let mut hits = Vec::new();
    let work = index.paint_work(Some(&regions), &mut Vec::new(), |region, painter| {
        hits.push((region, painter))
    });
    assert_eq!(work, (8, 8));
    assert_eq!(hits, [(0, 0), (1, 0), (1, 1)]);
}

#[test]
fn large_work_estimates_count_shared_painters_once_and_clear_scratch() {
    let viewport = Rect::new(0.0, 0.0, 1600.0, 80.0);
    let mut index = PaintIndex::new(viewport);
    index.add(viewport, 7);
    for column in 0..180 {
        index.add(Rect::new(column as f32 * 8.0, 2.0, 4.0, 4.0), 2);
    }
    index.enable_grid();
    let mut seen = Vec::new();
    for offset in 0..2 {
        let mut regions = DamageRegions::default();
        for column in (offset..180).step_by(3) {
            assert!(regions.insert(Rect::new(column as f32 * 8.0, 2.0, 4.0, 4.0)));
        }
        let count = regions.rectangles().len();
        let mut hits = 0;
        let work = index.paint_work(Some(&regions), &mut seen, |_, _| hits += 1);
        assert_eq!(work, (367, 7 + count as u64 * 2));
        assert_eq!(hits, count * 2);
    }
}

#[test]
fn reposition_invalidates_cached_damage() {
    let viewport = Rect::new(0.0, 0.0, 200.0, 100.0);
    let mut geometry = Geometry::new(viewport, 1.0, wgpu::TextureFormat::Rgba8Unorm, false);
    geometry.index.add(Rect::new(0.0, 0.0, 32.0, 20.0), 1);
    let mut seed = DamageRegions::default();
    assert!(seed.insert(Rect::new(1.0, 1.0, 2.0, 2.0)));
    for offset in 0..32 {
        assert!(seed.insert(Rect::new((offset * 4) as f32, 50.0, 2.0, 2.0)));
    }
    let expanded = geometry.resolve_stable_damage(seed).regions().unwrap();
    assert_eq!(expanded.rectangles()[0].width, 32);
    assert_eq!(geometry.damage_plans.borrow().len(), 1);

    geometry.reposition(0, Rect::new(64.0, 0.0, 32.0, 20.0));
    assert!(geometry.damage_plans.borrow().is_empty());
    assert_eq!(geometry.resolve_stable_damage(seed).regions(), Some(seed));
}

#[test]
fn dense_grid_matches_linear_queries_after_entries_move() {
    let viewport = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    let mut index = PaintIndex::new(viewport);
    for row in 0..64 {
        for column in 0..64 {
            index.add(
                Rect::new(
                    column as f32 * 30.0 + 2.0,
                    row as f32 * 16.0 + 0.25,
                    24.0,
                    10.0,
                ),
                1,
            );
        }
    }
    let background = index.entries.len();
    index.add(viewport, 1);
    index.enable_grid();
    let grid = index.grid.get().unwrap();
    assert_eq!(grid.bands, 32);
    assert_eq!(grid.wide, [background]);

    let check = |index: &PaintIndex| {
        for region in [
            Rect::new(1.0, 0.0, 28.0, 12.0),
            Rect::new(54.0, 29.0, 30.0, 10.0),
            Rect::new(32.5, 16.1, 0.25, 0.25),
            Rect::new(1700.0, 912.0, 68.0, 48.0),
            viewport,
        ] {
            let mut found = Vec::new();
            assert!(index.visit(region, |id, _, _| {
                found.push(id);
                true
            }));
            found.sort_unstable();
            let expected: Vec<_> = index
                .entries
                .iter()
                .enumerate()
                .filter_map(|(id, &(rect, _))| overlap(rect, region).then_some(id))
                .collect();
            assert_eq!(found, expected, "query {region:?}");
        }
    };
    check(&index);
    index.reposition(0, Rect::new(1720.0, 930.0, 24.0, 10.0));
    index.reposition(background, Rect::new(12.0, 2.0, 18.0, 9.0));
    check(&index);
    index.reposition(background, viewport);
    check(&index);
}
