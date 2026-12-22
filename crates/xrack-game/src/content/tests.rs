use super::*;
pub(super) struct Scratch(pub(super) PathBuf);
impl Scratch {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let path = std::env::temp_dir().join(format!(
            "xrack-content-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn actor(id: u64) -> Object {
    Object::new(PersistentId(id), 7, [1., 2., 3.])
}

#[test]
fn independent_cell_edits_merge_and_crossings_preserve_identity() -> io::Result<()> {
    let dir = Scratch::new();
    let base = Snapshot::open(&dir.0)?;
    let mut left = base.edit();
    let mut right = base.edit();
    left.set([0, 0], vec![actor(1)])?;
    right.set([1, 0], vec![actor(2)])?;
    let old = left.commit()?;
    let both = right.commit()?;
    assert_eq!(both.changed_cells(&old), vec![[1, 0]]);
    let mut conflict = base.edit();
    conflict.set([0, 0], vec![actor(3)])?;
    assert_eq!(
        conflict.commit().err().unwrap().kind(),
        io::ErrorKind::AlreadyExists
    );
    let mut relocate = both.edit();
    relocate.relocate(
        [0, 0],
        PersistentId(1),
        WorldPosition::new([0, 0], [129., 2., 3.])?,
    )?;
    let next = relocate.commit()?;
    assert_eq!(next.read([1, 0])?, [actor(1), actor(2)]);
    assert!(next.entry([0, 0]).is_none());
    assert_eq!(old.read([0, 0])?, [actor(1)]);
    let mut dup = next.edit();
    dup.set([2, 0], vec![actor(2)])?;
    assert!(dup.commit().is_err());
    assert_eq!(Snapshot::open(&dir.0)?.revision(), next.revision());
    Ok(())
}

#[test]
fn corrupt_unloaded_cell_does_not_prevent_other_cells_from_loading() -> io::Result<()> {
    let dir = Scratch::new();
    let mut edit = Snapshot::open(&dir.0)?.edit();
    edit.set([0, 0], vec![actor(1)])?;
    edit.set([1, 0], vec![actor(2)])?;
    let world = edit.commit()?;
    let hash = &world.entry([1, 0]).unwrap().payload.hash;
    fs::write(dir.0.join("objects").join(hash), b"bad")?;
    let read = Snapshot::open(&dir.0)?;
    assert_eq!(read.read([0, 0])?, [actor(1)]);
    assert!(read.read([1, 0]).is_err());
    assert!(read.validate().is_err());
    Ok(())
}
#[test]
fn cook_scope_includes_target_and_all_input_boundaries() -> io::Result<()> {
    let dir = Scratch::new();
    let c = Cache::new(&dir.0);
    let first = c.derive("a", "b", &[b"12", b"3"], || Ok(vec![7]))?;
    assert!(!first.hit);
    assert!(c.derive("a", "b", &[b"12", b"3"], || panic!())?.hit);
    assert!(!c.derive("a", "b", &[b"1", b"23"], || Ok(vec![8]))?.hit);
    assert!(!c.derive("c", "b", &[b"12", b"3"], || Ok(vec![8]))?.hit);
    fs::write(dir.0.join("objects").join(first.blob.hash), b"x")?;
    assert!(!c.derive("a", "b", &[b"12", b"3"], || Ok(vec![7]))?.hit);
    let tex = c.texture(
        "metal",
        PixelFormat::Bgra8,
        [3, 1],
        &[9, 0, 0, 255, 15, 0, 0, 255, 30, 0, 0, 255],
    )?;
    let data = c.read(&tex.blob)?;
    let view = Texture::decode(&data)?;
    assert_eq!(view.levels[1], ([1, 1], [0, 0, 18, 255].as_slice()));
    for cut in 0..data.len() {
        assert!(Texture::decode(&data[..cut]).is_err());
    }
    Ok(())
}

#[test]
fn reimport_removes_stale_entries_without_clobbering_other_namespaces() -> io::Result<()> {
    let dir = Scratch::new();
    let mut map = crate::map::WorldMap::new([256, 256], [1, 1])?;
    map.place("tree", [0, 0])?;
    map.place("oak", [190, 1])?;
    let resolve =
        |_: &crate::map::Placement, p: WorldPosition| Ok(Object::new(PersistentId(0), 1, p.local));
    let mut edit = Snapshot::open(&dir.0)?.edit();
    edit.import(&map, 10, [0, 0], 1., resolve)?;
    edit.import(&map, 11, [0, 0], 1., resolve)?;
    let world = edit.commit()?;
    assert_eq!(world.read([0, 0])?.len(), 2);
    let mut edit = world.edit();
    map.objects.clear();
    edit.import(&map, 10, [0, 0], 1., resolve)?;
    let next = edit.commit()?;
    assert_eq!(next.read([0, 0])?[0].id, PersistentId::authored(11, 1));
    Ok(())
}

#[test]
fn spatial_import_uses_signed_world_cells_and_preserves_the_basis() -> io::Result<()> {
    use crate::scene::SceneTransform;
    let dir = Scratch::new();
    let base = Snapshot::open(&dir.0)?;
    let mut changes = base.edit();
    let mut map = crate::map::WorldMap::new([16, 16], [32, 32])?;
    let id = map.place("beam", [2, 3])?;
    let transform = SceneTransform {
        x: -130.5,
        y: 28.25,
        z: 129.5,
        pitch: -15.,
        yaw: 34.,
        roll: 16.,
        scale_x: 2.,
        scale_y: 0.75,
        scale_z: 1.5,
    };
    map.set_transform3d(id, transform)?;
    changes.import(&map, 42, [0, 0], 1., |_, pos| {
        Ok(Object::new(PersistentId(1), 7, pos.local))
    })?;
    let installed = changes.commit()?;
    let expected = WorldPosition::new([0, 0], [transform.x, transform.y, transform.z])?;
    let rows = installed.read(expected.cell)?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, PersistentId::authored(42, id));
    assert_eq!(rows[0].position, expected.local);
    for (a, b) in transform.matrix().coefficients()[..9]
        .iter()
        .zip(rows[0].transform().coefficients())
    {
        assert!((a - b).abs() < 1e-8);
    }
    Ok(())
}

#[test]
fn shared_cache_promotes_verified_pages_and_survives_disconnects() -> io::Result<()> {
    let dir = Scratch::new();
    let shared = dir.0.join("team");
    let writer = Cache::new(dir.0.join("worker-a")).with_shared(&shared, SharedAccess::Publish);
    let local = dir.0.join("worker-b");
    let reader = Cache::new(&local).with_shared(&shared, SharedAccess::ReadOnly);
    let expected = writer.derive("desktop", "model", &[b"data"], || Ok(vec![1, 2, 3]))?;
    let result = reader.derive("desktop", "model", &[b"data"], || {
        panic!("unexpected rebuild")
    })?;
    assert_eq!(expected.blob, result.blob);
    assert!(result.hit);
    assert_eq!(reader.stats().shared_hits, 1);
    assert_eq!(reader.stats().transferred_bytes, 3);
    assert!(
        !reader
            .derive("mobile", "model", &[b"data"], || Ok(vec![8]))?
            .hit
    );
    assert_eq!(fs::read_dir(shared.join("recipes"))?.count(), 1);
    let object = shared.join("objects").join(&expected.blob.hash);
    fs::write(&object, [7, 7, 7])?;
    let third = Cache::new(dir.0.join("worker-c")).with_shared(&shared, SharedAccess::ReadOnly);
    assert!(
        !third
            .derive("desktop", "model", &[b"data"], || Ok(vec![1, 2, 3]))?
            .hit
    );
    assert_eq!(fs::read(&object)?, [7, 7, 7]);
    fs::rename(&shared, dir.0.join("unmounted"))?;
    assert!(
        reader
            .derive("desktop", "model", &[b"data"], || panic!())?
            .hit
    );
    assert_eq!(reader.stats().local_hits, 1);
    fs::write(&shared, b"unavailable")?;
    let fallback = writer.derive("desktop", "another", &[b"data"], || Ok(vec![4]))?;
    assert_eq!(writer.read(&fallback.blob)?, [4]);
    assert_eq!(writer.stats().publish_errors, 1);
    Ok(())
}

#[test]
fn automatic_hlod_reuses_only_unchanged_cells_and_preserves_protected_rows() -> io::Result<()> {
    use super::hlod::{AutoHlod, Hlod};
    use crate::partition::SimulationTier;
    let dir = Scratch::new();
    let base = Snapshot::open(&dir.0)?;
    let mut edit = base.edit();
    for i in 0..2 {
        let mut rows = (0..48)
            .map(|n| {
                Object::new(
                    PersistentId::authored(i + 1, n + 1),
                    1,
                    [f64::from(n) * 2., 0., 3.],
                )
            })
            .collect::<Vec<_>>();
        rows[0].collision = Some([1.; 3]);
        rows[1].asset = 2;
        rows[2].layers = 2;
        edit.set([i64::from(i), 0], rows)?;
    }
    let map = edit.commit()?;
    let settings = AutoHlod {
        groupable: [1].into(),
        medium_rows: 14,
        far_rows: 5,
        max_scale: 2.,
    };
    let (_, report) = Hlod::prepare_auto(&map, &settings, None, false)?;
    assert_eq!(report.reused_levels, 0);
    assert!(!report.published);
    assert!(Hlod::open(&map).is_err());
    assert!(report.peak_cell.is_some());
    let size = report.medium_bytes + report.far_bytes;
    assert!(size > 0 && Hlod::prepare_auto(&map, &settings, Some(size - 1), true).is_err());
    assert!(Hlod::open(&map).is_err());
    assert!(
        Hlod::prepare_auto(&map, &settings, Some(size), true)?
            .1
            .published
    );
    assert!(
        report.far_rows <= 10 && report.medium_rows <= 28 && report.medium_rows > report.far_rows
    );
    let (baked, report) = Hlod::bake_auto(&map, &settings)?;
    assert_eq!(report.reused_levels, 4);
    let proxies = baked.read(&map, [0, 0], SimulationTier::Background)?;
    assert!(proxies.iter().all(|r| r.collision.is_none()));
    for n in 1..=3 {
        assert!(proxies.iter().any(|r| r.id == PersistentId::authored(1, n)));
    }
    assert!(
        Hlod::bake_auto(
            &map,
            &AutoHlod {
                far_rows: 1,
                ..settings.clone()
            }
        )
        .is_err()
    );
    assert_eq!(
        Hlod::open(&map)?.read(&map, [0, 0], SimulationTier::Background)?,
        proxies
    );
    let mut change = map.edit();
    let mut moved = map.read([0, 0])?;
    moved[3].position[2] += 11.;
    change.set([0, 0], moved)?;
    let next = change.commit()?;
    assert_eq!(Hlod::bake_auto(&next, &settings)?.1.reused_levels, 2);
    Ok(())
}
