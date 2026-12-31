use super::*;
fn image() -> Image {
    let mut i = Image::blank([6, 6]).unwrap();
    for y in 1..5 {
        for x in 1..5 {
            if !(x == 2 && y == 2) {
                i.put([x, y], [x as u8 * 41, y as u8 * 39, 17, 255])
            }
        }
    }
    i
}
#[test]
fn holes_diagonals_and_degenerate_outlines() {
    let im = image();
    let paths = contours(&im, 0).unwrap();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths.iter().map(Contour::signed_area).sum::<f32>(), 15.);
    assert!(intersections(&paths, [1.1, 1.8]));
    assert!(!intersections(&paths, [2.1, 2.8]));
    assert_eq!(collider([2, 2], |p| p[0] == p[1]).unwrap().len(), 2);
    let shape = Contour {
        vertices: vec![[0., 0.], [2., 0.], [2., 1.], [1., 1.], [1., 2.], [0., 2.]],
    };
    assert_eq!(triangulate(&shape).unwrap().indices.len(), 12);
    assert_eq!(shape.cast([0.5, 3.], [0., -1.], 5.).unwrap().0, 1.);
    let bow = Contour {
        vertices: vec![[0.; 2], [2., 2.], [0., 2.], [2., 0.]],
    };
    assert!(triangulate(&bow).is_err());
    let mesh = Mesh::from_alpha(&im, 0).unwrap();
    assert!(mesh.indices.len() < 15 * 6);
}
#[test]
fn packing_is_stable_and_keeps_source_coordinates() -> Result<()> {
    let mut actor = SpriteInput::centered("hat", image());
    actor.sockets.insert(
        "grip".into(),
        Attachment {
            at: [1., 1.],
            rotation: 0.,
        },
    );
    let mut wide = Image::blank([3, 6])?;
    for y in 0..6 {
        for x in 0..3 {
            wide.put([x, y], [1, 2, 3, 255])
        }
    }
    let wide = SpriteInput::centered("wide", wide);
    let settings = AtlasSettings {
        side: 14,
        padding: 1,
        ..Default::default()
    };
    let a = Atlas::pack(&[actor.clone(), wide.clone()], settings)?;
    let b = Atlas::pack(&[wide, actor.clone()], settings)?;
    assert_eq!(a.frames, b.frames);
    let frame = &a.frames["hat"];
    assert_eq!(frame.trim, [1, 1]);
    assert_eq!(
        frame.socket("grip", Transform::default()).unwrap().offset,
        [-2., -2.]
    );
    let page = &a.pages[frame.page as usize].pixels;
    for y in 1..5 {
        for x in 1..5 {
            let uv = frame.uv([x as f32 + 0.5, y as f32 + 0.5], page.size());
            assert_eq!(order::sample(page, uv, false), actor.image.get([x, y]));
        }
    }
    assert!(Atlas::pack(&[actor.clone(), actor], settings).is_err());
    Ok(())
}
fn rig() -> Result<Skin> {
    Skin::bind(
        Mesh::grid([3., 3.], [3, 3])?,
        (0..5)
            .map(|i| Joint {
                name: format!("b{i}"),
                parent: None,
                rest: Transform::trs([i as f32, 0.], 0., [1.; 2]),
                tip: [0., 3.],
            })
            .collect(),
        0.3,
    )
}
#[test]
fn auto_bind_weights_shapes_and_wardrobe_updates() -> Result<()> {
    let mut skin = rig()?;
    let rest = skin.rest();
    let pose = skin.pose(&rest)?;
    let deformed = skin.deform(&pose, &BTreeMap::new())?;
    for (&a, &b) in skin.mesh.points.iter().zip(&deformed.positions) {
        assert!(len(sub(a, b)) < 1e-5)
    }
    let locked = skin.weights[0].influence(0);
    assert!(skin.paint(4, [0.; 2], 1., 0.1, &[0].into())? > 0);
    assert_eq!(skin.weights[0].influence(0), locked);
    assert!(skin.weights[0].influence(4) > 0.);
    assert_eq!(skin.sculpt("smile", [0.; 2], 0.3, [0., 1.])?, 1);
    let posed = skin.deform(&pose, &[("smile".into(), 0.5)].into())?;
    assert!((posed.positions[0][1] - 0.5).abs() < 1e-5);
    let mut spring = ChainSpring::default();
    let result = spring.solve(
        &skin,
        &rest,
        &[Spring {
            joint: 1,
            frequency: 1.5,
            damping: 0.7,
            gravity: [1., 0.],
            limit: 0.45,
        }],
        0.1,
    )?;
    assert_ne!(result.world[1], rest[1]);
    let lib = Library {
        slots: [(
            "hand".into(),
            Slot {
                bone: "b1".into(),
                socket: None,
                default: "axe".into(),
                variants: [("axe".into(), "blue".into()), ("bow".into(), "red".into())].into(),
                order: 2,
            },
        )]
        .into(),
    };
    let mut gear = Costume::default();
    assert!(
        lib.dress(
            &mut gear,
            [("hand".into(), "bow".into()), ("invalid".into(), "".into())]
        )
        .is_err()
    );
    assert_eq!(lib.resolve(&gear, "hand"), Some("blue"));
    lib.dress(&mut gear, [("hand".into(), "bow".into())])?;
    assert_eq!(lib.resolve(&gear, "hand"), Some("red"));
    Ok(())
}
#[test]
fn scrolling_negative_coordinates_destruction_and_transactional_reload() -> Result<()> {
    let mut info = TileInfo::new("ground");
    info.solid = true;
    info.occludes = true;
    info.hit_points = 3;
    for kind in [
        GridKind::Orthogonal,
        GridKind::Isometric,
        GridKind::HexFlat,
        GridKind::HexPointy,
    ] {
        let layout = Layout {
            kind,
            hex_side: None,
            origin: [16., 17.],
            size: [32., 24.],
        };
        for c in [[-34, 28], [24, -31], [0, 0], [232, -198]] {
            assert_eq!(layout.pick(layout.center(c)), Some(c))
        }
        let mut map = WorldMap::new(layout, [(3, info.clone())].into())?;
        let patch = map.fill(0, [-1, 0], Some(Tile::new(3)), [[-1, 0], [1, 1]])?;
        assert_eq!(patch.chunks.len(), 2);
        let walls = map.segments(0, [[-1, 0], [1, 1]], false)?;
        // Adjacent and overlapping physics windows share a seam. A second
        // observer must not add duplicate faces or cancel a boundary.
        let windows = [[[-1, 0], [0, 1]], [[0, 0], [1, 1]], [[-1, 0], [1, 1]]];
        assert_eq!(map.segments_over(0, &windows, false, 0)?, walls);
        assert_eq!(
            walls.len(),
            if matches!(kind, GridKind::HexFlat | GridKind::HexPointy) {
                10
            } else {
                4
            }
        );
        assert!(map.damage(0, [-1, 0], 1)?.is_none());
        assert!(map.undo(&patch).is_err());
        let mut store = BTreeMap::new();
        map.stream([], &mut store)?;
        map.stream(patch.chunks.iter().copied(), &mut store)?;
        assert!(map.damage(0, [-1, 0], 2)?.is_some());
        let bad = Region {
            chunk: [99, 98],
            layer: 0,
        };
        store.insert(bad, b"truncated".to_vec());
        assert!(map.stream([bad], &mut store).is_err());
        assert!(map.get(0, [0, 0]).is_some());
        map.stream([], &mut store)?;
        map.stream(patch.chunks, &mut store)?;
        assert!(map.get(0, [-1, 0]).is_none());
    }
    Ok(())
}
#[test]
fn group_masks_camera_and_spline_are_consistent() -> Result<()> {
    let mesh = Mesh::grid([16., 12.], [1, 1])?;
    let mut mask = Draw::new(0, mesh.clone());
    mask.clip = Clip::Write(9);
    mask.key.plane = -1;
    let mut coat = Draw::new(1, mesh.clone());
    coat.key.group = 42;
    coat.key.at = [0., 12.];
    coat.clip = Clip::Inside(9);
    let mut leg = coat.clone();
    leg.id = 3;
    leg.key.at = [0., 1.];
    leg.key.part = -1;
    let mut other = Draw::new(2, mesh);
    other.key.at = [0., 9.];
    other.clip = Clip::Outside(9);
    let list = [coat, mask, other, leg];
    assert_eq!(order(&list, SortAxis::Y)?, [1, 2, 3, 0]);
    assert_eq!(
        View {
            items: &list,
            textures: &[],
            sort: SortAxis::Y
        }
        .pick([8., 7.])?,
        Some(1)
    );
    let mut camera = Camera::new([640., 360.]);
    camera.follow(
        &[
            Focus {
                at: [0.; 2],
                radius: 4.,
                weight: 1.,
            },
            Focus {
                at: [128., 0.],
                radius: 4.,
                weight: 1.,
            },
        ],
        12.,
        4.,
        0.,
        1.,
    )?;
    assert_eq!(camera.matrix()?.map([64., 0.]), [320., 180.]);
    let p = Path {
        keys: vec![
            Control {
                at: [0.; 2],
                incoming: [0.; 2],
                outgoing: [1., 2.],
                width: 1.,
            },
            Control {
                at: [3., 0.],
                incoming: [-1., 2.],
                outgoing: [0.; 2],
                width: 2.,
            },
        ],
        closed: false,
    };
    let stroke = p.stroke(0.02, 2.)?;
    assert!(stroke.length > 3. && stroke.mesh.indices.len() > 6);
    assert_eq!(stroke.boundaries.len(), 1);
    Ok(())
}
#[test]
fn extended_light_lists_soft_visibility_occlusion_and_bounce() -> Result<()> {
    let mut light = Lighting::default();
    for i in 0..32 {
        light.lights.push(Lamp {
            mask: if i == 31 { 1 } else { 2 },
            ..Lamp::point([0.5, 0.5], 3., [1.; 3])
        });
    }
    for x in 0..16 {
        light
            .edges
            .push(Occluder::line([3. + x as f32, 0.], [3. + x as f32, 1.]));
    }
    let bounds = [[0., 0.], [20., 4.]];
    let bins = light.bins(bounds, [20, 4])?;
    assert_eq!(bins.at([0.5, 0.5]).len(), 32);
    assert_eq!(bins.at([15., 0.5]).len(), 0);
    assert_eq!(
        light.irradiance(&bins, &[], [0.5, 0.5], [0., 0., 1.], 1),
        [1.; 3]
    );
    assert_eq!(light.visibility([1., 0.5], [6., 0.5], 1), 0.);
    let map = light.bake(bounds, [20, 4], &[], 4, |_| Receiver {
        mask: 1,
        ..Default::default()
    })?;
    assert!(map.indirect[1][0] > 0.);
    assert!(map.ao[2] < 1.);
    assert_eq!(map.image(true)?.size(), [20, 4]);
    Ok(())
}

#[test]
fn hexagonal_paint_and_picking_follow_the_actual_side_length() -> Result<()> {
    for kind in [GridKind::HexPointy, GridKind::HexFlat] {
        let layout = Layout {
            kind,
            hex_side: Some(7.),
            origin: [12., 24.],
            size: [40., 36.],
        };
        let start = [-33, 17];
        for c in layout.neighbors(start) {
            for v in layout.polygon(c).vertices {
                let interior = add(mul(v, 0.98), mul(layout.center(c), 0.02));
                assert_eq!(layout.pick(interior), Some(c));
            }
        }
        let brush = Brush {
            stamps: vec![([1, 0], Some(Tile::new(1)))],
        };
        let edit = brush.stamp(layout, 2, start, 1, false)?[0];
        assert_eq!(edit.at, [-33, 18]);
        let offset = edit.value.unwrap().offset([1., 0.], layout.size);
        assert!((offset[0] - 20.).abs() < 0.0001 && (offset[1] - 34.641).abs() < 0.001);
        assert_eq!(brush.stamp(layout, 2, start, 6, false)?[0].at, [-32, 17]);
    }
    Ok(())
}

#[test]
fn casts_slide_along_shared_boundaries_and_bake_hollow_shapes() -> Result<()> {
    use crate::{physics::Projection, vfx};
    let wall = Boundary::new([([0., 10.], [100., 10.])])?;
    for body in [
        Projection::circle([5., 2.], 1.).unwrap(),
        Projection::rectangle([5., 2.], [0.5, 1.]).unwrap(),
        Projection::capsule([4., 2.], [6., 2.], 1.).unwrap(),
    ] {
        let travel = wall.travel(body, [20., 5000.], 0.2, 0., 0.)?;
        assert!((travel.position[1] - 9.).abs() < 0.001);
        assert!((travel.position[0] - 9.).abs() < 0.001);
        assert_eq!(travel.contacts.len(), 1);
        assert!((travel.contacts[0].point[1] - 10.).abs() < 0.001);
        assert!(travel.contacts[0].speed > 4999.);
    }
    let outline = Boundary::from_paths(&contours(&image(), 0)?, Transform::default())?;
    let f = outline.distance_field(
        vfx::Grid {
            origin: [0.; 3],
            size: [13, 13, 9],
            step: [0.5; 3],
        },
        4.,
    )?;
    assert!(f.sample([1.5, 1.5, 0.]) < 0.);
    assert!(f.sample([2.5, 2.5, 0.]) > 0.);
    assert!(f.sample([1.5, 1.5, 3.]) > 0.);
    Ok(())
}
#[test]
fn planar_fragment_inertia_matches_the_plate_across_triangulations() -> Result<()> {
    use xrack_runtime::{PhysicsWorld3D, Vector3D};
    let world = PhysicsWorld3D::new(Vector3D::default(), 1. / 60.);
    let burst = Burst {
        pieces: 1,
        ..Default::default()
    };
    for subdivisions in [[1, 1], [4, 3]] {
        let plate = Mesh::grid([80., 60.], subdivisions)?;
        let shards = burst.split(&plate, Transform::trs([200., -400.], 0., [1.; 2]))?;
        let batch = Debris::attach(
            &world,
            shards,
            DebrisSettings::default(),
            1,
            Material::default(),
        )?;
        let id = batch.handles()[0];
        let center = world.local_center_of_mass(id);
        assert_eq!([center.x, center.y, center.z], [0.; 3]);
        let expected = world.mass(id) * (0.8 * 0.8 + 0.6 * 0.6) / 12.;
        assert!((world.principal_inertia(id).z - expected).abs() < 1e-6);
        assert!((world.inertia_column(id, 2).z - expected).abs() < 1e-6);
    }
    Ok(())
}

#[test]
fn fracture_retains_area_uv_and_contact_feedback_until_expiration() -> Result<()> {
    use crate::vfx;
    use xrack_runtime::{PhysicsWorld3D, Point3D, Vector3D};
    let world = PhysicsWorld3D::new(Vector3D::new(0., 9.81, 0.), 1. / 120.);
    let boundary = Boundary::new([([-400., 200.], [400., 200.])])?;
    let floor = world.add_body(
        Point3D::new(0., 0., 0.),
        Vector3D::default(),
        boundary.walls(0.01, 5., 25.)?,
        0.,
        0.8,
        0.3,
    );
    assert_ne!(floor, 0);
    assert!(world.set_contact_reports(floor, true, false));
    let mesh = Mesh::grid([80., 60.], [1, 1])?;
    let burst = Burst {
        seed: 3278,
        origin: [40., 30.],
        pieces: 9,
        speed: 40.,
        ..Default::default()
    };
    let parts = burst.split(&mesh, Transform::default())?;
    assert_eq!(parts, burst.split(&mesh, Transform::default())?);
    assert_eq!(parts.len(), 9);
    assert!((parts.iter().map(|p| p.area).sum::<f32>() - 4800.).abs() < 0.1);
    for part in &parts {
        for (&p, &uv) in part.mesh.points.iter().zip(&part.mesh.uv) {
            assert!(len(sub(add(p, part.center), [uv[0] * 80., uv[1] * 60.])) < 0.0001);
        }
    }
    let mut debris = Debris::attach(
        &world,
        parts,
        DebrisSettings {
            ttl: 1.4,
            ..Default::default()
        },
        1,
        Material::default(),
    )?;
    let first = debris.handles()[0];
    let mut hits = vec![];
    let mut moved = false;
    for _ in 0..190 {
        assert!(world.step());
        hits.extend(
            debris
                .collect(1. / 120., 1e-5)?
                .into_iter()
                .filter(|e| e.other == floor),
        );
        moved |= debris.draws().iter().any(|d| d.transform.offset[1] > 120.);
    }
    assert!(moved && !hits.is_empty());
    assert!(debris.handles().is_empty() && debris.draws().is_empty());
    assert!(!world.remove(first) && world.remove(floor));
    let graph = vfx::showcase(vfx::Space::Canvas).compile(vfx::Limits::desktop())?;
    let event = hits[0].effect(&graph, &vfx::Signal::Channel("fire".into()))?;
    assert!(event.valid(&graph));
    Ok(())
}

#[test]
fn binds_paint_back_to_the_deformed_triangle_and_its_differential() -> Result<()> {
    let grid = Mesh::grid([120., 60.], [3, 2])?;
    let bend = Transform::trs([16., 34.], 0.62, [0.8, 1.25]);
    let pose = grid.points.iter().map(|&p| bend.map(p)).collect::<Vec<_>>();
    let world = Transform::trs([300., 60.], -0.3, [2., 2.]);
    let at = [53., 42.];
    let delta = [4., -6.];
    let cursor = world.map(bend.map(at));
    let stroke = world.vector(bend.vector(delta));
    let inverse = grid.bind_transform(&pose, world, cursor)?.unwrap();
    assert!(len(sub(inverse.map(cursor), at)) < 0.0001);
    assert!(len(sub(inverse.vector(stroke), delta)) < 0.0001);
    assert!(grid.bind_transform(&pose, world, [-4., 12.])?.is_none());
    assert!(grid.bind_transform(&pose[1..], world, cursor).is_err());
    Ok(())
}

#[test]
fn light_baking_respects_holes_masks_and_color_emission() -> Result<()> {
    let mut floor = Draw::new(1, Mesh::grid([64., 32.], [1; 2])?);
    floor.material.tint = [1., 1., 1., 1.];
    let mut mask = Draw::new(2, Mesh::grid([16., 32.], [1; 2])?);
    mask.clip = Clip::Write(1);
    mask.transform.offset = [8., 0.];
    let mut emit = Draw::new(3, Mesh::grid([64., 32.], [1; 2])?);
    emit.clip = Clip::Inside(1);
    emit.material.emission = [2., 0., 0.];
    emit.material.sheet = Some(0);
    let mut paint = Image::blank([8, 4])?;
    for j in 0..4 {
        paint.put([1, j], [255; 4]);
        paint.put([2, j], [255; 4]);
    }
    let bake = |image: Image| {
        View {
            items: &[floor.clone(), mask.clone(), emit.clone()],
            textures: &[image],
            sort: SortAxis::Document,
        }
        .bake(&Lighting::default(), [[0., 0.], [64., 32.]], [8, 4], 2)
    };
    let visible = bake(paint.clone())?;
    let blocked = bake(Image::blank([8, 4])?)?;
    assert!(visible.indirect[11][0] > blocked.indirect[11][0] + 0.1);
    assert_eq!(visible.indirect[14], blocked.indirect[14]);
    paint.put([2, 1], [0; 4]);
    assert!(bake(paint)?.indirect[11][0] < visible.indirect[11][0]);
    Ok(())
}

#[test]
fn textured_terrain_splits_repeats_before_packed_page_rotation() -> Result<()> {
    let path = Path {
        closed: false,
        keys: vec![
            Control {
                at: [0., 4.],
                incoming: [0.; 2],
                outgoing: [24., 0.],
                width: 4.,
            },
            Control {
                at: [72., 4.],
                incoming: [-24., 0.],
                outgoing: [0.; 2],
                width: 4.,
            },
        ],
    };
    let frame = Frame {
        page: 0,
        rect: [12, 20, 8, 16],
        size: [16, 8],
        trim: [0, 0],
        rotated: true,
        pivot: [8., 4.],
        sockets: Default::default(),
        collision: vec![],
        silhouette: vec![],
    };
    let mesh = path.stroke(0.3, 20.)?.packed(&frame, [64; 2])?;
    assert_eq!(mesh.points.len(), 16);
    for &[x, y] in &mesh.uv {
        assert!((12.5..=19.5).contains(&(x * 64.)) && (20.5..=35.5).contains(&(y * 64.)));
    }
    assert_eq!(mesh.points[2], mesh.points[4]);
    assert_ne!(mesh.uv[2], mesh.uv[4]);
    let mut strip = Strip {
        decorations: vec![],
        path,
        layer: 1,
        border: 1,
        fill: None,
        tolerance: 0.2,
        repeat: 20.,
        solid: true,
        occludes: true,
    };
    strip.validate(&[(1, TileInfo::new("road"))].into())?;
    assert_eq!(strip.contours()?.len(), 1);
    strip.decorations.push(Decoration::along(1, 18.));
    assert_eq!(
        strip
            .details(
                &strip.path.stroke(0.2, 20.)?,
                &[(1, TileInfo::new("road"))].into()
            )?
            .len(),
        4
    );

    assert!(!strip.visible([[100., 100.], [120., 120.]], [0.; 2]));
    Ok(())
}

#[test]
fn straight_collapsed_handles_form_an_exact_ring_and_bowties_fail() -> Result<()> {
    let key = |at| Control {
        at,
        width: 27.,
        incoming: [0.; 2],
        outgoing: [0.; 2],
    };
    let mut path = Path {
        closed: true,
        keys: [[250., 42.], [552., 42.], [552., 235.], [250., 235.]]
            .map(key)
            .to_vec(),
    };
    let stroke = path.stroke(0.05, 48.)?;
    assert_eq!(stroke.length, 990.);
    assert_eq!(stroke.mesh.indices.len(), 24);
    for ring in &stroke.boundaries {
        assert_eq!(ring.vertices.len(), 4);
        ring.validate()?;
    }
    let edge = Strip {
        layer: 1,
        path: path.clone(),
        border: 1,
        fill: None,
        tolerance: 0.05,
        repeat: 48.,
        solid: false,
        occludes: false,
        decorations: vec![Decoration {
            corner: Some(0.6),
            ..Decoration::along(1, 20.)
        }],
    };
    assert_eq!(
        edge.details(&stroke, &[(1, TileInfo::new("border"))].into())?
            .len(),
        4
    );
    path.keys.swap(2, 3);
    assert!(path.fill(0.05).is_err());
    Ok(())
}

#[test]
fn rig_keys_loop_across_zero_and_blend_only_the_selected_joint_branch() -> Result<()> {
    let mut s = rig()?;
    s.joints[2].parent = Some(1);
    s.sculpt("crease", [0.; 2], 0.3, [0., 1.])?;
    let k = |ms, turn: f32, x, ease| MotionKey {
        at_ms: ms,
        ease,
        value: JointDelta {
            radians: turn.to_radians(),
            offset: [x, 0.],
            ..Default::default()
        },
    };
    let mut base = RigClip::default();
    let row = base.joints.entry(0).or_default();
    RigClip::put(row, k(750, -179., 7., Ease::Smooth));
    RigClip::put(row, k(250, 179., 1., Ease::Linear));
    RigClip::put(row, k(750, -179., 5., Ease::Smooth));
    assert_eq!(row.len(), 2);
    let mid = base.joint(0, 500).unwrap();
    assert!((mid.radians.abs() - std::f32::consts::PI).abs() < 0.0002);
    assert_eq!(mid.offset, [3., 0.]);
    assert_eq!(base.joint(0, 0).unwrap().offset, [3., 0.]);
    assert_eq!(base.joint(0, 1_000_000_000), base.joint(0, 0));
    base.morphs.insert(
        "crease".into(),
        vec![
            MotionKey {
                at_ms: 100,
                value: 0.3,
                ease: Ease::Hold,
            },
            MotionKey {
                at_ms: 900,
                value: 0.9,
                ease: Ease::Linear,
            },
        ],
    );
    assert_eq!(base.weight("crease", 899), Some(0.3));
    assert_eq!(base.weight("crease", 900), Some(0.9));
    let mut overlay = RigClip {
        looping: false,
        ..Default::default()
    };
    for i in [0, 1, 2] {
        overlay.joints.insert(
            i,
            vec![k(0, 0., 0., Ease::Linear), k(300, 60., 2., Ease::Linear)],
        );
    }
    s.motion.clips = [("idle".into(), base), ("reach".into(), overlay)].into();
    s.motion.active = Some("idle".into());
    s.validate()?;
    let mut play = RigPlayback {
        layers: vec![MotionLayer {
            clip: "reach".into(),
            weight: 0.5,
            mode: MixMode::Additive,
            time_ms: u64::MAX,
            root: Some(1),
        }],
        ..Default::default()
    };
    let sample = s.animate(&play, 500)?;

    let rows = s.joint_mix(&play, 500, 0)?;
    assert_eq!(rows[0].contribution, 1.);
    assert!(rows[1].masked && rows[1].keyed);
    assert_eq!(rows[1].contribution, 0.);
    assert_eq!(s.joint_mix(&play, 500, 2)?[1].contribution, 0.5);
    assert_eq!(sample.shapes["crease"], 0.3);
    assert_eq!(sample.deltas[0].offset, mid.offset);
    assert!((sample.deltas[0].radians.cos() - mid.radians.cos()).abs() < 1e-5);
    assert_eq!(sample.deltas[1].offset, [1., 0.]);
    assert_eq!(sample.deltas[2].offset, [1., 0.]);
    assert_eq!(sample.deltas[3], JointDelta::default());
    play.layers[0].root = None;
    play.layers[0].mode = MixMode::CrossFade;

    let rows = s.joint_mix(&play, 500, 0)?;
    assert_eq!([rows[0].contribution, rows[1].contribution], [0.5, 0.5]);
    let rest = s.joint_mix(&play, 500, 3)?;
    assert!(!rest[1].keyed && !rest[1].masked);
    assert_eq!(rest[1].contribution, 0.5);
    assert_eq!(s.animate(&play, 500)?.shapes["crease"], 0.15);
    play.layers[0].weight = f32::NAN;
    assert!(s.animate(&play, 500).is_err());
    let encoded = serde_json::to_vec(&s).unwrap();
    let mut decoded: Skin = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(s, decoded);
    decoded
        .motion
        .clips
        .get_mut("idle")
        .unwrap()
        .joints
        .get_mut(&0)
        .unwrap()[1]
        .at_ms = 1;
    assert!(decoded.validate().is_err());
    Ok(())
}

#[test]
fn remeshing_keeps_authored_vertices_and_projects_deltas_into_new_faces() -> Result<()> {
    let mut src = rig()?;
    for (weights, p) in src.weights.iter_mut().zip(&src.mesh.points) {
        *weights = Influences::rigid(if p[0] <= 1. { 2 } else { 3 });
    }
    src.shapes.push(Morph {
        name: "fold".into(),
        delta: src.mesh.points.iter().map(|v| [2. * v[0], -v[1]]).collect(),
    });
    src.motion.active = Some("crease".into());
    let mut clip = RigClip::default();
    clip.morphs.insert(
        "fold".into(),
        vec![MotionKey {
            at_ms: 0,
            value: 0.8,
            ease: Ease::Smooth,
        }],
    );
    src.motion.clips.insert("crease".into(), clip);
    let dst = src.remesh(Mesh::grid([4., 4.], [8, 8])?, 0.4)?;
    assert_eq!(src.motion, dst.motion);
    assert_eq!(src.joints, dst.joints);
    for (i, &p) in dst.mesh.points.iter().enumerate() {
        let w = dst.weights[i];
        assert!((w.weight.iter().sum::<f32>() - 1.).abs() < 1e-6);
        if p[0] <= 3. && p[1] <= 3. {
            assert_eq!(dst.shapes[0].delta[i], [p[0] * 2., -p[1]]);
            assert_eq!(w.influence(3), (p[0] - 1.).clamp(0., 1.));
        } else {
            assert_eq!(dst.shapes[0].delta[i], [0.; 2]);
        }
    }
    Ok(())
}

#[test]
fn continuous_strokes_and_mirrored_multi_cell_brushes_cross_signed_chunks() -> Result<()> {
    for kind in [
        GridKind::Orthogonal,
        GridKind::Isometric,
        GridKind::HexPointy,
        GridKind::HexFlat,
    ] {
        let layout = Layout {
            kind,
            origin: [50., -17.],
            size: [30., 40.],
            hex_side: None,
        };
        let path = layout.stroke([-43, 33], [41, -35])?;
        assert_eq!(path.first(), Some(&[-43, 33]));
        assert_eq!(path.last(), Some(&[41, -35]));
        assert!(
            path.windows(2)
                .all(|p| layout.neighbors(p[0]).contains(&p[1]))
        );
        assert!(layout.stroke([0, 0], [800_000, 0]).is_err());
        let mut world = WorldMap::new(
            layout,
            [(1, TileInfo::new("a")), (2, TileInfo::new("b"))].into(),
        )?;
        world.transaction([
            Edit {
                layer: 3,
                at: [-1, -1],
                value: Some(Tile::new(1)),
            },
            Edit {
                layer: 3,
                at: [0, -1],
                value: Some(Tile::new(2)),
            },
        ])?;
        let brush = Brush::capture(&world, 3, [0, -1], [-1, -2], true)?;
        assert_eq!(brush.stamps.len(), 4);
        brush.validate(&world)?;
        let ink = Brush::capture(&world, 3, [0, -1], [-1, -2], false)?;
        let patch = world.transaction(ink.stamp(layout, 3, [31, 32], 1, true)?)?;
        assert_eq!(world.get(3, [31, 32]).unwrap().id, 2);
        assert_eq!(patch.applied.len(), 2);
        world.undo(&patch)?;
        assert!(world.get(3, [31, 32]).is_none());
        assert!(Brush::capture(&world, 3, [0, 0], [300, 300], true).is_err());
    }
    Ok(())
}

#[test]
fn weighted_ik_drives_the_tip_with_all_solvers_and_plant_tracks_support() -> Result<()> {
    let mut rig = Skin::bind(
        Mesh::grid([8., 4.], [4, 3])?,
        vec![
            Joint {
                name: "upper".into(),
                rest: Transform::default(),
                parent: None,
                tip: [4., 0.],
            },
            Joint {
                name: "lower".into(),
                rest: Transform::trs([4., 0.], 0., [1.; 2]),
                parent: Some(0),
                tip: [4., 0.],
            },
        ],
        1.,
    )?;
    let targets = BTreeMap::new();
    for solver in [Solver::Limb, Solver::Fabrik, Solver::Ccd] {
        rig.motion.constraints = vec![Constraint {
            name: "foot".into(),
            end: 1,
            count: 2,
            target: [4., 4.],
            pole: [4., 0.],
            weight: 1.,
            iterations: 40,
            solver,
        }];
        rig.validate()?;
        let local = rig.constrained(&rig.rest(), &targets)?;
        let pose = rig.pose(&local)?;
        let tip = pose.world[1].map(rig.joints[1].tip);
        assert!(len(sub(tip, [4., 4.])) < 0.01, "{solver:?}: {tip:?}");
        let passive = [(
            "foot".into(),
            Target {
                point: [1., 4.],
                influence: Some(0.),
            },
        )]
        .into();
        assert_eq!(rig.constrained(&rig.rest(), &passive)?, rig.rest());
    }
    let mut plant = Plant::default();
    let origin = Transform::default();
    plant.track(Some([5., 6.]), origin, origin)?;
    let foot = plant
        .track(
            Some([5., 6.]),
            Transform::trs([3., 0.], 0., [1.; 2]),
            Transform::trs([1., 0.], 0., [1.; 2]),
        )?
        .unwrap();
    assert_eq!(foot.point, [7., 6.]);
    assert!(plant.track(None, origin, origin)?.is_none());
    Ok(())
}
#[test]
fn branch_edits_keep_attachments_and_mirrored_keys_consistent() -> Result<()> {
    let mut rig = Skin::bind(
        Mesh::grid([12., 6.], [6, 3])?,
        vec![Joint {
            name: "spine".into(),
            rest: Transform::default(),
            parent: None,
            tip: [6., 0.],
        }],
        1.,
    )?;
    let arm = rig.append_bone("arm".into(), Some(0), [5., 1.], [2., 2.])?;
    rig.refine([3., 1.], 6., 1., &Default::default(), true)?;
    let mut clip = RigClip::default();
    clip.joints.insert(
        arm,
        vec![MotionKey {
            at_ms: 0,
            value: JointDelta {
                radians: 0.25,
                ..Default::default()
            },
            ease: Ease::Linear,
        }],
    );
    rig.motion.clips.insert("rest".into(), clip);
    let other = rig.mirror_branch(arm, 6., ".R")?;
    assert_eq!(
        rig.motion.clips["rest"].joint(other, 0).unwrap().radians,
        -0.25
    );
    assert_eq!(
        rig.pose(&rig.rest())?.world[other as usize].offset,
        [7., 1.]
    );
    let weights = rig
        .weights
        .iter()
        .map(|w| w.influence(0))
        .collect::<Vec<_>>();
    rig.refine([4., 4.], 20., 0.6, &[0].into(), false)?;
    for (i, v) in weights.iter().enumerate() {
        assert!((rig.weights[i].influence(0) - v).abs() < 1e-5);
    }
    rig.remove_bone(arm)?;
    assert_eq!(rig.joints[1].name, "arm.R");
    assert!(rig.motion.clips["rest"].joints.contains_key(&1));
    let mut dest = rig.clone();
    dest.motion = Default::default();
    dest.retarget(&rig)?;
    assert_eq!(dest.motion, rig.motion);
    Ok(())
}
#[test]
fn state_blends_and_cues_cross_loops_once_and_reject_instant_cycles() -> Result<()> {
    let mut bank = MotionBank::default();
    let clip = |name: &str| RigClip {
        duration_ms: 100,
        cues: vec![Cue {
            kind: CueKind::Hit,
            name: name.into(),
            at_ms: 25,
            joint: None,
        }],
        ..Default::default()
    };
    bank.clips = [
        ("idle".into(), clip("rest")),
        ("walk".into(), clip("step")),
        ("strike".into(), clip("hit")),
    ]
    .into();
    bank.graph.entry = "go".into();
    bank.graph.states.insert(
        "go".into(),
        MotionState {
            parameter: "speed".into(),
            vertical: String::new(),
            sync: None,
            points: vec![
                BlendPoint {
                    at: 0.,
                    y: 0.,
                    clip: "idle".into(),
                },
                BlendPoint {
                    at: 1.,
                    y: 0.,
                    clip: "walk".into(),
                },
            ],
        },
    );
    bank.graph
        .states
        .insert("fire".into(), MotionState::single("strike"));
    bank.graph.transitions = vec![
        Transition {
            from: "go".into(),
            to: "fire".into(),
            gate: Gate::After(200),
            fade_ms: 50,
            minimum_ms: 0,
            priority: 0,
            interrupt: Interrupt::Open,
            curve: Ease::Linear,
        },
        Transition {
            from: "fire".into(),
            to: "go".into(),
            gate: Gate::Finished,
            fade_ms: 0,
            minimum_ms: 0,
            priority: 0,
            interrupt: Interrupt::Open,
            curve: Ease::Linear,
        },
    ];
    let mut a = Animator::default();
    a.parameters.insert("speed".into(), 0.75);
    let mut b = a.clone();
    let combined = a.advance(&bank, 225)?;
    assert_eq!(combined.state, "fire");
    assert_eq!(
        combined
            .events
            .iter()
            .map(|e| (e.at_ms, e.cue.name.as_str()))
            .collect::<Vec<_>>(),
        [(25, "step"), (125, "step"), (225, "hit")]
    );
    let mut actual = vec![];
    for _ in 0..9 {
        actual.extend(b.advance(&bank, 25)?.events);
    }
    assert_eq!(actual, combined.events);
    assert_eq!(a.advance(&bank, 75)?.state, "go");
    for t in &mut bank.graph.transitions {
        t.gate = Gate::After(0);
    }
    assert!(a.advance(&bank, 1).is_err());
    assert_eq!(a.state(), "go");
    Ok(())
}

#[test]
fn rule_tiles_share_atlas_patterns_at_signed_chunk_boundaries() -> Result<()> {
    use crate::{atlas as a, terrain::Surface};
    let mut set = a::TileSet::new(
        "art/tiles.xrtex".into(),
        a::Grid {
            columns: 3,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    set.tiles[0].patterns.push(a::TerrainPattern {
        connected: 2,
        variants: vec![a::TileVariant {
            strip: a::Strip {
                first: 1,
                frames: 2,
                ticks: 1,
            },
            weight: 1,
        }],
        ..Default::default()
    });
    let mut dirt = TileInfo::new("surface");
    dirt.hit_points = 8;
    dirt.terrain = Some(AutoTile::from_set(&set, Surface::Grass, vec![1, 2, 3], 60)?);
    let layout = Layout {
        origin: [0.; 2],
        size: [12.; 2],
        kind: GridKind::Orthogonal,
        hex_side: None,
    };
    let mut map = WorldMap::new(
        layout,
        [(1, dirt), (2, TileInfo::new("a")), (3, TileInfo::new("b"))].into(),
    )?;
    let tile = Tile::new(1);
    map.transaction([-1, 0].map(|x| Edit {
        layer: 7,
        at: [x, 0],
        value: Some(tile),
    }))?;
    assert_eq!(map.appearance(7, [-1, 0], tile, 0)?.frame, "a");
    assert_eq!(map.appearance(7, [-1, 0], tile, 17)?.frame, "b");
    map.damage(7, [0, 0], 8)?;
    assert_eq!(map.appearance(7, [-1, 0], tile, 17)?.frame, "surface");
    assert_eq!(map.get(7, [-1, 0]), Some(tile));
    Ok(())
}

#[test]
fn packed_maps_follow_trim_rotation_and_physical_padding() -> Result<()> {
    let source = image();
    for rotated in [false, true] {
        let frame = Frame {
            page: 0,
            rect: if rotated { [1, 1, 3, 4] } else { [1, 1, 4, 3] },
            size: [6, 6],
            trim: [1, 1],
            rotated,
            pivot: [0.; 2],
            sockets: BTreeMap::new(),
            collision: vec![],
            silhouette: vec![],
        };
        let mut atlas = Atlas {
            pages: vec![AtlasPage {
                pixels: Image::blank([8; 2])?,
            }],
            frames: [("hat".into(), frame.clone())].into(),
        };
        let style = SurfaceMaps {
            silhouette: vec![],
            material: Default::default(),
            channels: std::array::from_fn(|_| Some(source.clone())),
        };
        let styles = atlas.pack_surfaces([("hat".into(), style)].into(), 1)?;
        let s = styles["hat"];
        assert_eq!(
            [s.normals, s.mask, s.surface, s.glow],
            [Some(1), Some(2), Some(3), Some(4)]
        );
        for p in atlas.pages.iter().skip(1) {
            for x in 1..5 {
                for y in 1..4 {
                    let uv = frame.uv([x as f32 + 0.5, y as f32 + 0.5], p.pixels.size());
                    assert_eq!(order::sample(&p.pixels, uv, false), source.get([x, y]));
                }
            }
            assert_eq!(p.pixels.get([0, 0]), p.pixels.get([1, 1]));
        }
    }
    Ok(())
}

#[test]
fn rig_space_preserves_phase_across_eight_directions_and_rewinds_masked_actions() -> Result<()> {
    let mut skin = rig()?;
    let mut state = MotionState::single("idle");
    state.parameter = "x".into();
    state.vertical = "y".into();
    state.sync = Some("stride".into());
    let mut clip = RigClip {
        duration_ms: 200,
        ..Default::default()
    };
    skin.motion.clips.insert("idle".into(), clip.clone());
    for (i, [x, y]) in [
        [1., 0.],
        [0.71, 0.71],
        [0., 1.],
        [-0.71, 0.71],
        [-1., 0.],
        [-0.71, -0.71],
        [0., -1.],
        [0.71, -0.71],
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("run-{i}");
        state.points.push(BlendPoint {
            at: x,
            y,
            clip: name.clone(),
        });
        skin.motion.clips.insert(name, clip.clone());
    }
    for p in &state.points {
        let clips = state.samples(&[("x".into(), p.at), ("y".into(), p.y)].into())?;
        assert_eq!(
            clips.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0,
            p.clip
        );
        assert!((clips.iter().map(|v| v.1).sum::<f32>() - 1.).abs() < 1e-5);
    }
    clip.duration_ms = 100;
    clip.cues.push(Cue {
        kind: CueKind::Foot,
        name: "foot".into(),
        joint: None,
        at_ms: 20,
    });
    skin.motion.clips.insert("stride".into(), clip.clone());
    clip.cues[0].name = "hit".into();
    clip.cues[0].kind = CueKind::Hit;
    clip.looping = false;
    for j in [0, 2] {
        clip.joints.insert(
            j,
            vec![MotionKey {
                at_ms: 0,
                ease: Ease::Linear,
                value: JointDelta {
                    radians: 0.8,
                    ..Default::default()
                },
            }],
        );
    }
    skin.motion.clips.insert("slash".into(), clip);
    let g = &mut skin.motion.graph;
    g.entry = "move".into();
    g.states.insert(g.entry.clone(), state);
    g.overlays.push(MotionOverlay {
        clip: "slash".into(),
        parameter: "attack".into(),
        mode: MixMode::Override,
        root: 2,
        synchronized: false,
        states: vec!["move".into()],
    });
    skin.validate()?;
    let mut replay = MotionReplay::default();
    replay.record(0, [("x".into(), 1.)].into())?;
    replay.record(3, [("y".into(), 1.), ("attack".into(), 1.)].into())?;
    let first = replay.sample(&skin.motion, 4, 60)?;
    assert_eq!(first.play.clip.as_deref(), Some("run-2"));
    assert_eq!(first.play.time_ms, Some(132));
    let pose = skin.animate(&first.play, 66)?;
    assert!((pose.deltas[2].radians - 0.8).abs() < 1e-5);
    assert_eq!(pose.deltas[0].radians, 0.);
    assert_eq!(
        first
            .events
            .iter()
            .map(|e| (e.cue.name.as_str(), e.at_ms))
            .collect::<Vec<_>>(),
        [("foot", 20), ("hit", 53)]
    );
    assert!(replay.sample(&skin.motion, 4, 60)?.events.is_empty());
    let previous = replay.sample(&skin.motion, 1, 60)?;
    assert!(previous.events.is_empty());
    assert_eq!(previous.play.clip.as_deref(), Some("run-0"));
    assert_eq!(replay.sample(&skin.motion, 4, 60)?.events, first.events);
    skin.motion
        .graph
        .states
        .insert("hurt".into(), MotionState::single("idle"));
    for (from, to, gate) in [
        ("move", "hurt", Gate::Above("hurt".into(), 0.5)),
        ("hurt", "move", Gate::After(40)),
    ] {
        skin.motion.graph.transitions.push(Transition {
            from: from.into(),
            to: to.into(),
            gate,
            fade_ms: 16,
            minimum_ms: 0,
            priority: 9,
            interrupt: Interrupt::Open,
            curve: Ease::Linear,
        });
    }
    replay.record(5, [("attack".into(), 1.), ("hurt".into(), 1.)].into())?;
    replay.record(6, [("attack".into(), 0.), ("hurt".into(), 0.)].into())?;
    let hit = replay.sample(&skin.motion, 5, 60)?;
    assert_eq!(hit.state, "hurt");
    assert!(hit.play.layers.iter().all(|v| v.root.is_none()));
    assert_eq!(replay.sample(&skin.motion, 10, 60)?.state, "move");
    skin.motion.graph.states.get_mut("move").unwrap().points[1].at = 0.;
    assert!(skin.validate().is_err());
    Ok(())
}

#[test]
fn motion_priority_and_interrupts_preserve_a_continuous_mix_and_fixed_cues() -> Result<()> {
    let mut bank = MotionBank::default();
    bank.graph.entry = "idle".into();
    for name in ["idle", "walk", "jump", "hurt"] {
        bank.clips.insert(
            name.into(),
            RigClip {
                duration_ms: 500,
                ..Default::default()
            },
        );
        bank.graph
            .states
            .insert(name.into(), MotionState::single(name));
    }
    let route = |from: &str, to: &str, priority: i32, gate: Gate| Transition {
        from: from.into(),
        to: to.into(),
        gate,
        priority,
        fade_ms: 200,
        minimum_ms: 0,
        interrupt: Interrupt::HigherPriority,
        curve: Ease::Smooth,
    };
    bank.graph.transitions = vec![
        route("idle", "jump", 1, Gate::Above("go".into(), 0.5)),
        route(
            "idle",
            "walk",
            3,
            Gate::All(vec![Gate::Above("go".into(), 0.5), Gate::After(10)]),
        ),
        route("walk", "jump", 1, Gate::After(20)),
        route(
            "walk",
            "hurt",
            9,
            Gate::Any(vec![Gate::Above("hit".into(), 0.5), Gate::After(150)]),
        ),
        route("hurt", "idle", 0, Gate::Finished),
    ];
    bank.graph.transitions[0].minimum_ms = 10;
    let mut a = Animator::default();
    a.parameters.insert("go".into(), 1.);
    let walk = a.advance(&bank, 70)?;
    assert_eq!(walk.state, "walk");
    assert_eq!(walk.play.layers.len(), 1);
    a.parameters.insert("hit".into(), 1.);
    let interrupt = a.advance(&bank, 0)?;
    assert_eq!(interrupt.state, "hurt");
    assert_eq!(
        walk.transitions,
        [TransitionHit {
            edge: 1,
            at_ms: 10,
            exit_ms: 10,
            interrupted: false
        }]
    );
    assert_eq!(
        interrupt.transitions,
        [TransitionHit {
            edge: 3,
            at_ms: 70,
            exit_ms: 60,
            interrupted: true
        }]
    );
    assert_eq!(interrupt.play.clip, walk.play.clip);
    assert_eq!(interrupt.play.layers[0].weight, walk.play.layers[0].weight);
    a.parameters.clear();
    assert_eq!(a.advance(&bank, 500)?.state, "idle");
    bank.graph.transitions[1].interrupt = Interrupt::Locked;
    let mut locked = Animator::default();
    locked.parameters = [("go".into(), 1.), ("hit".into(), 1.)].into();
    assert_eq!(locked.advance(&bank, 209)?.state, "walk");
    assert_eq!(locked.advance(&bank, 1)?.state, "hurt");
    Ok(())
}

#[test]
fn caster_contours_include_holes_opacity_masks_clips_and_dissolve() -> Result<()> {
    let mut grid = Mesh::grid([6., 6.], [1, 1])?;
    // Center a full 6 by 6 texture in the same coordinate system as the draw.
    grid.points = grid.uv.iter().map(|p| mul(*p, 6.)).collect();
    let mut item = Draw::new(1, grid);
    item.material = Material {
        cast: 8,
        shadow: ShadowSource::Alpha,
        cutoff: 0.5,
        sheet: Some(0),
        ..Default::default()
    };
    let images = [image(), Image::blank([6; 2])?];
    let edges = |items: &[Draw]| {
        View {
            items,
            textures: &images,
            sort: SortAxis::Document,
        }
        .shadow_edges()
    };
    let paths = edges(&[item.clone()])?;
    assert_eq!(paths.len(), 8);
    assert!(
        paths
            .iter()
            .all(|e| e.mask == 8 && e.a[0] >= 1. && e.a[0] <= 5.)
    );
    item.material.mask = Some(1);
    assert!(edges(&[item.clone()])?.is_empty());
    item.material.mask = None;
    item.material.dissolve = 1.;
    assert!(edges(&[item.clone()])?.is_empty());
    item.material.dissolve = 0.;
    item.clip = Clip::Inside(3);
    let mut mask = item.clone();
    mask.id = 0;
    mask.clip = Clip::Write(3);
    mask.material.cast = 0;
    mask.material.sheet = Some(1);
    assert!(edges(&[mask.clone(), item.clone()])?.is_empty());
    mask.material.sheet = Some(0);
    assert_eq!(edges(&[mask, item.clone()])?.len(), 8);
    item.clip = Clip::None;
    item.material.shadow = ShadowSource::Outline;
    item.silhouette = vec![Contour {
        vertices: vec![[0., 0.], [0.5, 0.], [0.5, 1.], [0., 1.]],
    }];
    item.transform = Transform::trs([12., 0.], 0., [-1., 1.]);
    let outline = edges(&[item.clone()])?;
    assert_eq!(outline.len(), 4);
    assert!(outline.iter().all(|e| e.a[0] >= 9.));
    item.material.shadow = ShadowSource::Mesh;
    assert_eq!(edges(&[item])?.len(), 4);
    Ok(())
}

#[test]
fn one_way_lifts_slopes_and_conveyors_share_signed_tile_coordinates() -> Result<()> {
    let mut info = TileInfo::new("lift");
    info.solid = true;
    info.occludes = true;
    info.hit_points = 1;
    info.platform = Some(Platform {
        one_way: true,
        travel: [8., -4.],
        period_ms: 1000,
        conveyor: 2.,
        ..Default::default()
    });
    let layout = Layout {
        kind: GridKind::Orthogonal,
        size: [16., 16.],
        origin: [0.; 2],
        hex_side: None,
    };
    let mut map = WorldMap::new(layout, [(1, info)].into())?;
    map.transaction([Edit {
        layer: 9,
        at: [-1, 0],
        value: Some(Tile::new(1)),
    }])?;
    assert!(
        map.landing(9, Feet::at([-16., 3.], [-16., -20.], 2.), 0, 0)?
            .is_none()
    );
    let feet = Feet::at([-16., -13.], [-16., 0.], 2.);
    let hit = map.landing(9, feet, 0, 0)?.unwrap();
    assert_eq!(hit.cell, [-1, 0]);
    assert_eq!(hit.point[1], -8.);
    assert_eq!(map.carry(9, hit, 0, 500), [9., -4.]);
    assert!(map.landing(9, Feet { drop: true, ..feet }, 0, 0)?.is_none());
    assert!(
        map.segments_at(9, [[-3, -3], [3, 3]], false, 500)?
            .is_empty()
    );
    let shadows = map.segments_at(9, [[-3, -3], [3, 3]], true, 500)?;
    assert!(shadows.iter().any(|(a, b)| a[1] == -12. && b[1] == -12.));
    let broken = map.damage_at(9, [-1, 0], 1, 500)?.unwrap();
    assert_eq!(broken.position, [-8., -4.]);
    assert_eq!(map.carry(9, hit, 0, 500), [0.; 2]);
    assert!(map.landing(9, feet, 0, 0)?.is_none());
    let ramp = map.palette.get_mut(&1).unwrap();
    ramp.outlines = vec![Contour {
        vertices: vec![[-0.5, 0.5], [0.5, -0.5], [0.5, 0.5]],
    }];
    ramp.platform = None;
    map.transaction([Edit {
        layer: 9,
        at: [0, 0],
        value: Some(Tile::new(1)),
    }])?;
    let foot = Feet::at([0., -9.], [0., 9.], 0.);
    let surface = map.landing(9, foot, 0, 16)?.unwrap();
    assert_eq!(surface.point, [0., 0.]);
    assert!(surface.normal[1] < -0.7);
    assert!(
        map.landing(
            9,
            Feet {
                max_slope: 0.5,
                ..foot
            },
            0,
            16
        )?
        .is_none()
    );
    Ok(())
}

#[test]
fn a_removed_caster_discards_only_its_local_baked_texels() {
    let light = LightDamage {
        layer: 1,
        bounds: [[42., 42.], [54., 54.]],
        cast: 1,
    };
    let info:WorldIndex=serde_json::from_value(serde_json::json!({
   "layout":{"kind":"Orthogonal","size":[8,8],"origin":[0,0],"hex_side":null},
   "palette":{},"layers":[{"key":1,"order":0,"name":"Caster","visible":true,"offset":[0,0],"parallax":[1,1],"tint":[1,1,1,1],"properties":{}}],
   "strips":[],"landmarks":[],"properties":{},"chunks":[]
 })).unwrap();
    let mut baked = LightMap {
        size: [16, 16],
        bounds: [[0., 0.], [128., 128.]],
        indirect: vec![[1.; 3]; 256],
        direct: vec![[1.; 3]; 256],
        ao: vec![0.4; 256],
        distance: vec![1.; 256],
    };
    let bounds = baked.bounds;
    info.repair_bake(&mut baked, [64.; 2], bounds, &[light], |area, size| {
        let n = (size[0] * size[1]) as usize;
        Ok(LightMap {
            bounds: area,
            size,
            indirect: vec![[0.; 3]; n],
            direct: vec![[0.; 3]; n],
            distance: vec![0.; n],
            ao: vec![1.; n],
        })
    })
    .unwrap();
    assert_eq!(baked.indirect[6 * 16 + 6], [0.; 3]);
    assert_eq!(baked.ao[6 * 16 + 6], 1.);
    assert_eq!(baked.indirect[0], [1.; 3]);
    assert_eq!(baked.ao[255], 0.4);
}

#[test]
fn controller_records_two_transitions_inside_one_fixed_step_even_when_state_returns() -> Result<()>
{
    let mut bank = MotionBank::default();
    bank.graph.entry = "a".into();
    bank.clips.insert("pose".into(), RigClip::default());
    for name in ["a", "b"] {
        bank.graph
            .states
            .insert(name.into(), MotionState::single("pose"));
    }
    for (from, to) in [("a", "b"), ("b", "a")] {
        bank.graph.transitions.push(Transition {
            from: from.into(),
            to: to.into(),
            minimum_ms: 0,
            fade_ms: 0,
            gate: Gate::After(7),
            priority: 0,
            curve: Ease::Linear,
            interrupt: Interrupt::Open,
        });
    }
    let mut journal = MotionReplay::default();
    let sample = journal.sample(&bank, 1, 60)?;
    assert_eq!(sample.state, "a");
    assert_eq!(sample.elapsed, 2);
    assert_eq!(
        sample
            .transitions
            .iter()
            .map(|t| (t.edge, t.at_ms))
            .collect::<Vec<_>>(),
        [(0, 7), (1, 14)]
    );
    let next = journal.sample(&bank, 2, 60)?;
    assert_eq!(next.transitions.len(), 2);
    assert!(journal.sample(&bank, 0, 60)?.transitions.is_empty());
    assert_eq!(
        journal.sample(&bank, 1, 60)?.transitions,
        sample.transitions
    );
    Ok(())
}

#[test]
fn parent_expiry_survives_child_handoffs_and_parallel_fades_replay() -> Result<()> {
    let mut skin = rig()?;
    let b = &mut skin.motion;
    let edge = |a: &str, z: &str, t: u32, fade_ms: u32| Transition {
        from: a.into(),
        to: z.into(),
        gate: Gate::After(t),
        priority: 1,
        fade_ms,
        minimum_ms: 0,
        interrupt: Interrupt::Open,
        curve: Ease::Linear,
    };
    let group = |entry: &str, children: &[&str]| StateGroup {
        entry: entry.into(),
        children: children.iter().map(|&s| s.to_owned()).collect(),
    };
    for (name, j) in [
        ("stand", 0.),
        ("stride", 0.),
        ("fall", 0.),
        ("arm", 0.4),
        ("throw", 1.2),
    ] {
        let mut clip = RigClip {
            duration_ms: 400,
            ..Default::default()
        };
        if j > 0. {
            for i in [0, 1] {
                clip.joints.insert(
                    i,
                    vec![MotionKey {
                        at_ms: 0,
                        ease: Ease::Linear,
                        value: JointDelta {
                            radians: j,
                            ..Default::default()
                        },
                    }],
                );
            }
            clip.cues.push(Cue {
                kind: CueKind::Hit,
                name: name.into(),
                joint: Some(1),
                at_ms: 12,
            });
        }
        b.clips.insert(name.into(), clip);
    }
    let g = &mut b.graph;
    g.entry = "ground".into();
    g.states = ["stand", "stride", "fall"]
        .into_iter()
        .map(|k| (k.into(), MotionState::single(k)))
        .collect();
    g.groups
        .insert("move".into(), group("stand", &["stand", "stride"]));
    g.groups.insert("ground".into(), group("move", &["move"]));
    g.transitions = vec![
        edge("stand", "stride", 25, 0),
        edge("ground", "fall", 80, 15),
    ];
    let upper = MotionGraph {
        entry: "arm".into(),
        states: ["arm", "throw"]
            .into_iter()
            .map(|k| (k.into(), MotionState::single(k)))
            .collect(),
        transitions: vec![edge("arm", "throw", 20, 60)],
        ..Default::default()
    };
    g.regions.insert(
        "upper".into(),
        MotionRegion {
            graph: upper,
            root: Some(1),
            mode: MixMode::CrossFade,
            parameter: Some("aim".into()),
        },
    );
    g.rename_node("stride", "run")?;
    assert_eq!(g.path("run"), ["ground", "move", "run"]);
    skin.validate()?;
    let mut replay = MotionReplay::default();
    replay.record(0, [("aim".into(), 0.5)].into())?;
    let f = replay.sample(&skin.motion, 3, 60)?;
    assert_eq!(f.state, "run");
    assert_eq!(f.regions["upper"].state, "throw");
    assert_eq!(f.regions["upper"].transitions[0].at_ms, 20);
    assert_eq!(
        f.events.iter().map(|e| e.at_ms).collect::<Vec<_>>(),
        [12, 32]
    );
    let pose = skin.animate(&f.play, 50)?;
    assert_eq!(pose.deltas[0], JointDelta::default());
    assert!((pose.deltas[1].radians - 0.4).abs() < 1e-5);
    let f2 = replay.sample(&skin.motion, 6, 60)?;
    assert_eq!(f2.transitions[0].at_ms, 80);
    assert_eq!(f2.elapsed, 20);
    assert_eq!(f2.state, "fall");
    assert_eq!(f2.regions["upper"].elapsed_ms, 80);
    let rewind = replay.sample(&skin.motion, 3, 60)?;
    assert_eq!(rewind.play, f.play);
    assert!(rewind.events.is_empty() && rewind.regions["upper"].transitions.is_empty());
    assert_eq!(replay.sample(&skin.motion, 6, 60)?.play, f2.play);
    let mut silent = Animator::default();
    let muted = silent.advance(&skin.motion, 50)?;
    assert!(muted.events.is_empty());
    assert_eq!(muted.regions["upper"].state, "throw");
    skin.motion
        .graph
        .groups
        .get_mut("ground")
        .unwrap()
        .children
        .insert("ground".into());
    assert!(skin.validate().is_err());
    Ok(())
}

#[test]
fn named_transfer_changes_axis_length_and_shape_without_touching_the_target_on_error() -> Result<()>
{
    let mut source = rig()?;
    source.sculpt("blink", [0., 0.], 0.5, [0., 1.])?;
    let mut clip = RigClip::default();
    clip.joints.insert(
        0,
        vec![MotionKey {
            at_ms: 0,
            ease: Ease::Linear,
            value: JointDelta {
                offset: [0., 1.5],
                radians: 0.3,
                ..Default::default()
            },
        }],
    );
    clip.morphs.insert(
        "blink".into(),
        vec![MotionKey {
            at_ms: 0,
            ease: Ease::Hold,
            value: 0.6,
        }],
    );
    clip.cues.push(Cue {
        kind: CueKind::Signal,
        name: "cast".into(),
        joint: Some(0),
        at_ms: 0,
    });
    source.motion.clips.insert("go".into(), clip);
    source.motion.graph.entry = "casting".into();
    source
        .motion
        .graph
        .states
        .insert("casting".into(), MotionState::single("go"));
    let mut target = rig()?;
    target.sculpt("wink", [0., 0.], 0.5, [0., 1.])?;
    target.joints[0].name = "forearm".into();
    target.joints[0].tip = [6., 0.];
    let spec = Retarget {
        joints: [("b0".into(), "forearm".into())].into(),
        shapes: [("blink".into(), "wink".into())].into(),
        controller: true,
        prefix: "fx_".into(),
        ..Default::default()
    };
    let before = target.clone();
    let (candidate, report) = spec.prepare(&source, &target)?;
    assert_eq!(before, target);
    assert_eq!(report.keys, 2);
    assert_eq!(target.transfer_motion(&source, &spec)?, report);
    assert_eq!(candidate, target.motion);
    assert_eq!(
        target.motion.graph.states["casting"].points[0].clip,
        "fx_go"
    );
    let out = &target.motion.clips["fx_go"];
    assert_eq!(out.morphs["wink"][0].value, 0.6);
    let d = out.joints[&0][0].value;
    assert!(len(sub(d.offset, [3., 0.])) < 1e-5);
    assert_eq!(d.radians, 0.3);
    let keep = target.clone();
    assert!(target.transfer_motion(&source, &spec).is_err());
    let mut bad = spec;
    bad.joints.insert("b1".into(), "forearm".into());
    assert!(target.transfer_motion(&source, &bad).is_err());
    assert_eq!(target, keep);
    Ok(())
}

#[test]
fn region_markers_are_qualified_filtered_by_joint_and_consistent_after_seek() -> Result<()> {
    let mut skin = rig()?;
    let mut clip = RigClip::default();
    for (i, name, joint) in [
        (5, "unrelated", Some(0)),
        (7, "wrist", Some(1)),
        (9, "voice", None),
    ] {
        clip.cues.push(Cue {
            at_ms: i,
            kind: CueKind::Signal,
            name: name.into(),
            joint,
        });
    }
    let bank = &mut skin.motion;
    bank.clips.insert("still".into(), RigClip::default());
    bank.clips.insert("action".into(), clip);
    let state = |key: &str| MotionGraph {
        entry: "one".into(),
        states: [("one".into(), MotionState::single(key))].into(),
        ..Default::default()
    };
    bank.graph = state("still");
    bank.graph.regions.insert(
        "gesture".into(),
        MotionRegion {
            graph: state("action"),
            mode: MixMode::Override,
            root: Some(1),
            parameter: None,
        },
    );
    skin.validate()?;
    let mut cursor = MotionReplay::default();
    let markers = cursor.sample_rig(&skin, 1, 60)?.events;
    assert_eq!(
        markers
            .iter()
            .map(|v| v.cue.name.as_str())
            .collect::<Vec<_>>(),
        ["wrist", "voice"]
    );
    assert!(
        markers
            .iter()
            .all(|q| q.track == CueTrack::Region("gesture".into()))
    );
    assert_eq!(cursor.last_cue(), markers.last());
    assert!(cursor.sample_rig(&skin, 0, 60)?.events.is_empty());
    assert_eq!(cursor.sample_rig(&skin, 1, 60)?.events, markers);
    assert!(cursor.sample_rig(&skin, 1, 60)?.events.is_empty());
    Ok(())
}
