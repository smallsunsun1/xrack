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
