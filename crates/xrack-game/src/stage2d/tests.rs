use super::*;

#[test]
fn local_asset_rules_reject_upward_and_absolute_references() {
    assert_eq!(
        asset("spells/torch.xrskill", "vfx/fire.xrvfx").unwrap(),
        "spells/vfx/fire.xrvfx"
    );
    for path in ["C:/map", "/project/fx", "../fx", "stage/../fx", "dir\\file"] {
        assert!(asset("stage", path).is_err());
    }
}

#[test]
fn recorded_events_retain_typed_inputs_and_reject_stale_graphs() -> Result<()> {
    let mut graph = vfx::EffectGraph {
        space: vfx::Space::Canvas,
        frequency: 60,
        attributes: vec!["origin".into(), "depth".into()],
        emitters: vec![vfx::Layer {
            rate: 0,
            ..Default::default()
        }],
        channels: vec!["splash".into()],
        payloads: [(
            "splash".into(),
            [
                ("origin".into(), vfx::FieldType::Point),
                ("depth".into(), vfx::FieldType::Scalar),
            ]
            .into(),
        )]
        .into(),
        links: vec![vfx::Link::new(
            None,
            vfx::Signal::Channel("splash".into()),
            "source",
            3,
        )],
        ..Default::default()
    };
    let mut skill = Skill {
        graph: "wave.xrvfx".into(),
        cues: vec![
            Marker {
                tick: 3,
                action: Action::Emit(Emission {
                    channel: "splash".into(),
                    fields: [
                        (
                            "origin".into(),
                            Binding {
                                source: Source::Socket,
                                fallback: None,
                            },
                        ),
                        (
                            "depth".into(),
                            Binding {
                                source: Source::WaterDepth,
                                fallback: Some(vfx::Datum::Scalar(0.25)),
                            },
                        ),
                    ]
                    .into(),
                    ..Default::default()
                }),
            },
            Marker {
                tick: 3,
                action: Action::Sound {
                    file: "splash.wav".into(),
                },
            },
        ],
        ..Default::default()
    };
    let scene = Scene {
        duration: 12,
        casts: vec![
            Cast {
                id: "primary".into(),
                skill: "launch.xrskill".into(),
                offset: [16., 32.],
                ..Default::default()
            },
            Cast {
                id: "secondary".into(),
                skill: "launch.xrskill".into(),
                offset: [20., 48.],
                start: 3,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let prepare = |graph: &vfx::EffectGraph, skill: &Skill, tier| {
        let graph = graph.clone();
        let skill = skill.clone();
        Plan::prepare(scene.clone(), tier, move |key| match key {
            "wave.xrvfx" => graph.encode(),
            "launch.xrskill" => skill.encode(),
            _ => Err(format!("Unexpected file {key}")),
        })
    };
    let plan = prepare(&graph, &skill, vfx::DeviceTier::Desktop)?;
    assert_eq!(plan.users["wave.xrvfx"].len(), 2);
    let first = plan.record()?;
    assert!(first.frames[3].triggers.is_empty());
    assert_eq!(
        first.frames[4].triggers[0].event.particle.position(),
        [16., 32., 0.]
    );
    assert_eq!(
        first.frames[7].triggers[0].event.particle.position(),
        [20., 48., 0.]
    );
    assert!(
        first.frames[7]
            .bindings
            .iter()
            .any(|r| r.field == "splash.depth" && r.fallback)
    );
    let data = first.encode()?;
    let low = prepare(&graph, &skill, vfx::DeviceTier::MobileCpu)?;
    assert_eq!(Take::decode(&low, &data)?.frames[7].sounds, ["splash.wav"]);
    graph.seed += 1;
    assert!(Take::decode(&prepare(&graph, &skill, vfx::DeviceTier::Desktop)?, &data).is_err());
    if let Action::Emit(e) = &mut skill.cues[0].action {
        e.fields.get_mut("depth").unwrap().fallback = None;
    }
    let invalid = prepare(&graph, &skill, vfx::DeviceTier::Desktop)?;
    assert!(invalid.record().err().unwrap().contains("splash.depth"));
    Ok(())
}

#[test]
fn proximity_tracks_actor_centers_and_filters_before_stable_ties() -> Result<()> {
    let actor = |id: &str, x: f32, plane| Actor {
        id: id.into(),
        at: [x, 0.],
        plane,
        ..Default::default()
    };
    let mut scene = Scene {
        actors: vec![
            actor("owner", 0., 2),
            actor("other", 1., 3),
            actor("Z", -5., 2),
            actor("A", 5., 2),
        ],
        casts: vec![Cast {
            actor: Some("owner".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut frame = Sample {
        anchors: vec![[0.; 2]],
        ..Default::default()
    };
    let query = Neighborhood {
        radius: 5.,
        plane: Some(2),
        ..Default::default()
    };
    let (hit, value) = query.inspect(&scene, &frame, 0, Measure::Direction)?;
    let hit = hit.unwrap();
    assert_eq!(hit.nearest, Some(3));
    assert_eq!(hit.count, 2);
    assert_eq!(hit.center, Some([0.; 2]));
    assert_eq!(value, Some(vfx::Datum::Direction([1., 0., 0.])));
    scene.actors.swap(2, 3);
    assert_eq!(
        query
            .inspect(&scene, &frame, 0, Measure::Position)?
            .0
            .unwrap()
            .nearest,
        Some(2)
    );
    frame.hidden.insert("A".into());
    assert_eq!(
        query.inspect(&scene, &frame, 0, Measure::Position)?.1,
        Some(vfx::Datum::Point([-5., 0., 0.]))
    );
    frame.hidden.insert("Z".into());
    for (output, expected) in [
        (Measure::Count, Some(vfx::Datum::Integer(0))),
        (Measure::Hit, Some(vfx::Datum::Flag(false))),
        (Measure::Falloff, Some(vfx::Datum::Scalar(0.))),
        (Measure::Position, None),
        (Measure::Distance, None),
        (Measure::Center, None),
    ] {
        assert_eq!(query.inspect(&scene, &frame, 0, output)?.1, expected);
    }
    assert_eq!(
        Neighborhood {
            include_owner: true,
            ..query
        }
        .inspect(&scene, &frame, 0, Measure::Direction)?
        .1,
        Some(vfx::Datum::Direction([0.; 3]))
    );
    assert!(
        Neighborhood {
            from_target: true,
            ..query
        }
        .inspect(&scene, &frame, 0, Measure::Count)?
        .0
        .is_none()
    );
    assert!(
        Neighborhood {
            radius: f32::NAN,
            ..query
        }
        .validate()
        .is_err()
    );
    assert!(
        Binding {
            source: Source::Nearby {
                query,
                output: Measure::Count
            },
            fallback: None
        }
        .validate(vfx::FieldType::Point)
        .is_err()
    );
    Ok(())
}

#[test]
fn nearby_skill_projects_into_local_world_and_preserves_raw_readings_in_takes() -> Result<()> {
    use crate::art2d as art;
    let book = art::Book {
        materials: Default::default(),
        baked: None,
        canvas: [4; 2],
        pages: vec![art::SheetPage {
            file: "dots.png".into(),
            size: [4; 2],
        }],
        sprites: [(
            "dot".into(),
            art::Frame {
                page: 0,
                rect: [0, 0, 4, 4],
                size: [4; 2],
                trim: [0; 2],
                rotated: false,
                pivot: [0.; 2],
                sockets: BTreeMap::new(),
                collision: vec![],
                silhouette: vec![],
            },
        )]
        .into(),
        exposures: vec![art::Exposure {
            millis: 10,
            parts: vec![],
            guides: Default::default(),
        }],
        sequences: BTreeMap::new(),
        rigs: BTreeMap::new(),
        wardrobes: BTreeMap::new(),
    };
    let graph = vfx::EffectGraph {
        space: vfx::Space::World,
        frequency: 60,
        attributes: vec!["target".into()],
        parameters: [("aim".into(), [0., 0., 0., 1.]), ("speed".into(), [0.; 4])].into(),
        types: [
            ("aim".into(), vfx::FieldType::Point),
            ("speed".into(), vfx::FieldType::Direction),
        ]
        .into(),
        emitters: vec![vfx::Layer::default()],
        channels: vec!["go".into()],
        payloads: [(
            "go".into(),
            [("target".into(), vfx::FieldType::Point)].into(),
        )]
        .into(),
        links: vec![vfx::Link::new(
            None,
            vfx::Signal::Channel("go".into()),
            "source",
            1,
        )],
        ..Default::default()
    };
    let binding = |output, fallback| Binding {
        source: Source::Nearby {
            query: Neighborhood {
                radius: 6.,
                ..Default::default()
            },
            output,
        },
        fallback: Some(fallback),
    };
    let aim = binding(Measure::Position, vfx::Datum::Point([9.; 3]));
    let script = Skill {
        graph: "arrow.xrvfx".into(),
        bindings: [
            ("aim".into(), aim.clone()),
            (
                "speed".into(),
                binding(Measure::Velocity, vfx::Datum::Direction([0.; 3])),
            ),
        ]
        .into(),
        cues: vec![Marker {
            tick: 1,
            action: Action::Emit(Emission {
                channel: "go".into(),
                fields: [("target".into(), aim)].into(),
                ..Default::default()
            }),
        }],
        ..Default::default()
    };
    let scene = Scene {
        duration: 5,
        pixels_per_meter: 2.,
        actors: vec![Actor {
            id: "target".into(),
            atlas: "dots.xratlas".into(),
            sprite: Some("dot".into()),
            at: [10., 12.],
            path: vec![Waypoint {
                tick: 4,
                at: [10., 20.],
            }],
            ..Default::default()
        }],
        casts: vec![Cast {
            id: "arrow".into(),
            skill: "arrow.xrskill".into(),
            offset: [10., 10.],
            local: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let plan = Plan::prepare(scene, vfx::DeviceTier::Desktop, move |k| match k {
        "arrow.xrvfx" => graph.encode(),
        "dots.xratlas" => book.encode(),
        "arrow.xrskill" => script.encode(),
        _ => Err(format!("Unexpected source {k}")),
    })?;
    let mut take = plan.record()?;
    let f = &take.frames[2];
    assert_eq!(f.bindings.len(), 3);
    assert!(
        f.bindings
            .iter()
            .all(|r| r.cast == 0 && r.nearby.as_ref().unwrap().at == Some([10., 14.]))
    );
    assert_eq!(f.values[0].2, [0., -2., 0., 1.]);
    assert_eq!(f.values[1].2, [0., -60., 0., 0.]);
    let lane = plan.skills[0].program.attribute("target").unwrap();
    assert_eq!(f.triggers[0].event.particle.data[lane], [0., -2., 0., 1.]);
    assert!(take.frames[5].bindings[0].fallback);
    assert_eq!(take.frames[5].values[0].2, [9., 9., 9., 1.]);
    assert_eq!(
        Take::decode(&plan, &take.encode()?)?.frames[2].bindings,
        f.bindings
    );
    take.frames[2].bindings[0].nearby.as_mut().unwrap().nearest = Some(10);
    assert!(take.validate(&plan).is_err());
    Ok(())
}
