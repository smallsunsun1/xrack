use super::*;

fn one() -> EffectGraph {
    EffectGraph {
        frequency: 10,
        emitters: vec![Layer {
            rate: 0,
            burst: 1,
            ..Default::default()
        }],
        ..Default::default()
    }
}
#[test]
fn invalid_wires_cycles_and_runaway_expansion_fail_before_spawning() {
    let mut g = one();
    g.emitters[0]
        .spawn
        .push(Operation::Pass, [Input::Socket(2)]);
    assert!(g.validate().is_err());
    g.emitters[0]
        .spawn
        .push(Operation::Pass, [Input::Socket(1)]);
    assert!(g.validate().is_err());
    g.emitters[0].spawn.nodes[1].inputs[0] = Input::scalar(2.);
    assert!(g.validate().is_ok());
    let mut sub = Graph::default();
    sub.push(Operation::Include("loop".into()), []);
    g.subgraphs.insert("loop".into(), sub);
    assert!(g.validate().is_err());
    assert!(EffectGraph::decode(br#"{"rate":-1}"#).is_err());
}
#[test]
fn collision_child_is_delayed_and_inherits_contact_and_custom_data() -> Result<(), String> {
    let mut g = one();
    g.attributes.push("charge".into());
    g.colliders.push(Collider::Box {
        center: [0., 0., 0.],
        extent: [0.02, 3., 1.],
    });
    let e = &mut g.emitters[0];
    e.position = [-2., 1., 0.];
    e.velocity = [50., 0., 0.];
    e.collision = Some(Collision {
        kill: true,
        ..Default::default()
    });
    e.impact.push(
        Operation::Store(Attribute::Custom("charge".into())),
        [Input::scalar(7.)],
    );
    g.emitters.push(Layer {
        rate: 0,
        name: "child".into(),
        capacity: 3,
        ..Default::default()
    });
    let mut link = Link::new(Some("source"), Signal::Collision, "child", 5);
    link.inherit.push("charge".into());
    g.links.push(link);
    let compiled = g.compile(Limits::default())?;
    let mut system = compiled.instance();
    system.inspect = Some(Inspect {
        slot: 0,
        ..Default::default()
    });
    let hit = system.step();
    assert_eq!((hit.collisions, hit.alive, hit.expired), (1, 0, 1));
    assert_eq!(system.events()[0].signals(), SPAWN | IMPACT | EXPIRE);
    assert_eq!(system.traces()[0].stage, Stage::Impact);
    let children = system.step();
    assert_eq!((children.born, children.rejected), (3, 2));
    assert_eq!(system.emitter_stats()[1].rejected, 2);
    assert_eq!(system.emitter_stats()[0].rejected, 0);
    let counts = system.emitter_stats().to_vec();
    let snapshot = system.checkpoint()?.encode()?;
    system.reset();
    assert!(
        system
            .emitter_stats()
            .iter()
            .all(|p| *p == Statistics::default())
    );
    system.restore(&Snapshot::decode(&compiled, &snapshot)?)?;
    assert_eq!(system.emitter_stats(), counts);

    for p in system.particles().iter().filter(|p| p.alive()) {
        assert_eq!(p.data[EXTRA][0], 7.);
        assert!((p.position()[0] + 0.02).abs() < 0.001);
        assert_eq!(p.tag[2], 1);
    }
    Ok(())
}
#[test]
fn closed_graph_rewinds_exactly_with_history() -> Result<(), String> {
    let g = showcase(Space::Canvas);
    let bytes = g.encode()?;
    let rebuilt = EffectGraph::decode(&bytes)?;
    assert_eq!(g, rebuilt);
    let program = g.compile(Limits::default())?;
    let mut system = program.instance();
    system.seek(110, 120)?;
    assert!(system.stats().alive > 25);
    let particles = system.particles().to_vec();
    let active = (0..particles.len())
        .find(|&s| system.trail(s).len() > 4)
        .ok_or("no ribbon")?;
    let trail = system.trail(active);
    system.seek(0, 0)?;
    system.seek(110, 120)?;
    assert_eq!(system.particles(), particles);
    assert_eq!(system.trail(active), trail);
    assert!(system.particles().iter().all(|p| p.position()[2] == 0.));
    Ok(())
}
#[test]
fn limits_keep_important_emitters_and_report_overflow() -> Result<(), String> {
    let mut g = one();
    g.emitters.push(Layer {
        name: "important".into(),
        rate: 0,
        burst: 20,
        priority: 10,
        ..Default::default()
    });
    let program = g.compile(Limits {
        particles: 7,
        events: 2,
        ..Default::default()
    })?;
    assert_eq!(
        (program.emitters[0].count, program.emitters[1].count),
        (0, 7)
    );
    let mut engine = program.instance();
    let stats = engine.step();
    assert_eq!(engine.emitter_stats()[0], Statistics::default());
    assert_eq!(engine.emitter_stats()[1], stats);
    assert_eq!((stats.rejected, stats.lost_events, stats.born), (13, 5, 7));
    Ok(())
}
#[test]
fn feedback_goes_both_directions_and_consumes_messages_once() -> Result<(), String> {
    use std::time::Duration;
    let mut g = one();
    g.emitters[0].burst = 0;
    g.links.push(Link::new(None, Signal::Birth, "source", 1));
    let prog = g.compile(Limits::default())?;
    let mut app = crate::GameApp::new(Duration::from_millis(100)).map_err(|e| e.to_string())?;
    app.add_plugin(EffectPlugin).map_err(|e| e.to_string())?;
    let bus = app
        .world
        .resource_mut::<Bus>()
        .ok_or("missing effects bus")?;
    bus.insert(Source(2), prog.instance());
    bus.bind_gpu(Source(7), prog.clone());
    bus.links.push(EventFilter {
        from: Source(2),
        source_emitter: None,
        mask: SPAWN,
        target: Source(7),
        signal: Signal::Birth,
    });
    app.world.send(EffectInput {
        target: Source(2),
        event: Event::external(&prog, &Signal::Birth, [1., 2., 3.])?,
    });
    app.step().map_err(|e| e.to_string())?;
    assert_eq!(app.world.current_events::<EffectOutput>().len(), 1);
    let bus = app
        .world
        .resource_mut::<Bus>()
        .ok_or("missing effects bus")?;
    let mut commands = bus.drain_gpu(Source(7));
    assert_eq!(commands.len(), 1);
    let mut event = commands.remove(0);
    event.particle.tag[0] = 0;
    bus.publish_gpu(Source(7), 4, &[event]);
    app.step().map_err(|e| e.to_string())?;
    let events = app.world.current_events::<EffectOutput>();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].source, Source(7));
    assert_eq!(events[0].tick, 4);
    Ok(())
}
#[test]
fn sdf_and_flow_are_trilinear_and_signed() -> Result<(), String> {
    let grid = Grid {
        origin: [-1.; 3],
        step: [0.25; 3],
        size: [9; 3],
    };
    let field = Field::from_fn(grid.clone(), |p| p[1])?;
    assert!((field.sample([0.2, -0.4, 0.]) - -0.4).abs() < 1e-5);
    let mut flow = VectorField::from_fn(grid, |p| p)?;
    assert!((flow.sample([0.2, -0.4, 0.])[0] - 0.2).abs() < 1e-5);
    flow.paint([0.; 3], 0.2, [0., 3., 0.], 1.)?;
    assert_eq!(flow.sample([0.; 3]), [0., 3., 0.]);
    let [a, b, c, d] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let sdf = Field::bake_mesh(
        Grid {
            origin: [-0.5; 3],
            step: [0.125; 3],
            size: [16; 3],
        },
        &[[a, c, b], [a, b, d], [a, d, c], [b, c, d]],
    )?;
    assert!(sdf.sample([0.125; 3]) < 0.);
    assert!(sdf.sample([1.; 3]) > 0.);
    Ok(())
}

#[test]
fn combustion_pressure_obstacles_and_budget_preserve_domain() -> Result<(), String> {
    let mut graph = hearth(Space::World);
    graph.colliders.push(Collider::Sphere {
        center: [0., 0., 0.],
        radius: 0.55,
    });
    let program = graph.compile(Limits {
        volume_cells: 2048,
        ..Default::default()
    })?;
    let plan = program.flow.as_ref().unwrap();
    assert!(plan.cells <= 2048);
    let before = &graph.medium.as_ref().unwrap().grid;
    let after = &plan.medium.grid;
    for i in 0..3 {
        assert_eq!(
            before.size[i] as f32 * before.step[i],
            after.size[i] as f32 * after.step[i]
        );
        assert_eq!(
            before.origin[i] - before.step[i] * 0.5,
            after.origin[i] - after.step[i] * 0.5
        );
    }
    let mut solver = program.instance();
    solver.inject(Injection {
        center: [0., -1.3, 0.],
        density: 16.,
        heat: 10.,
        radius: 0.6,
        ..Default::default()
    })?;
    for _ in 0..28 {
        solver.step();
    }
    let state = solver.flow().unwrap();
    assert!(state.after < state.before && state.before > 0.);
    assert!(
        state
            .voxels()
            .iter()
            .any(|v| v.density > 0. && v.heat > 0.4 && v.fuel > 0.)
    );
    assert!(state.solid().contains(&1));
    for (v, w) in state.voxels().iter().zip(state.solid()) {
        assert!(v.velocity.iter().all(|x| x.is_finite()));
        if *w == 1 {
            assert_eq!(v, &Voxel::default());
        }
    }
    solver.reset();
    assert!(
        solver
            .flow()
            .unwrap()
            .voxels()
            .iter()
            .all(|v| *v == Voxel::default())
    );
    Ok(())
}
#[test]
fn stand_alone_smoke_and_invalid_input_are_explicit() -> Result<(), String> {
    let mut graph = hearth(Space::Canvas);
    graph.emitters.clear();
    assert!(graph.validate().is_err());
    graph.medium.as_mut().unwrap().emitters.clear();
    let mut simulation = graph.compile(Limits::mobile(false))?.instance();
    simulation.parameter("burner", [0.; 4])?;
    assert!(simulation.inject(Injection::default()).is_err());
    simulation.step();
    assert!(
        simulation
            .flow()
            .unwrap()
            .voxels()
            .iter()
            .all(|v| v.density == 0.)
    );
    simulation.parameter("burner", [0., 0., 0., 1.])?;
    simulation.step();
    assert!(
        simulation
            .flow()
            .unwrap()
            .voxels()
            .iter()
            .any(|v| v.density > 0.)
    );
    Ok(())
}

#[test]
fn cached_state_resumes_serials_fields_feedback_and_voxels() -> Result<(), String> {
    for mut effect in [showcase(Space::World), hearth(Space::Canvas)] {
        let program = effect.compile(Limits::desktop())?;
        let mut original = program.instance();
        for _ in 0..27 {
            original.step();
        }
        let blob = original.checkpoint()?.encode()?;
        let snapshot = Snapshot::decode(&program, &blob)?;
        let mut restored = program.instance();
        restored.restore(&snapshot)?;
        for _ in 0..5 {
            assert_eq!(restored.step(), original.step());
            assert_eq!(restored.events(), original.events());
            assert_eq!(restored.history(), original.history());
            assert_eq!(restored.particles(), original.particles());
            assert_eq!(
                restored.flow().map(Flow::voxels),
                original.flow().map(Flow::voxels)
            );
        }
        effect.seed = effect.seed.wrapping_add(1);
        let changed = effect.compile(Limits::desktop())?;
        assert!(Snapshot::decode(&changed, &blob).is_err());
        assert!(Snapshot::decode(&program, &blob[..blob.len() - 1]).is_err());
        let mut invalid = serde_json::from_slice::<serde_json::Value>(&blob).unwrap();
        invalid["tick"] = 0.into();
        invalid["stats"]["alive"] = 999999.into();
        assert!(Snapshot::decode(&program, &serde_json::to_vec(&invalid).unwrap()).is_err());
    }
    Ok(())
}

#[test]
fn long_frames_keep_unsimulated_ticks_in_the_clock() -> Result<(), String> {
    let mut sim = one().compile(Limits::default())?.instance();
    assert_eq!(sim.advance(10.1)?.len(), 32);
    assert_eq!(sim.backlog(), 69);
    while sim.backlog() > 0 {
        sim.advance(0.)?;
    }
    assert_eq!(sim.tick(), 101);
    Ok(())
}

#[test]
fn expression_groups_use_named_arguments_and_explicit_outputs() -> Result<(), String> {
    let mut g = one();
    let mut child = Graph {
        arguments: vec!["x".into()],
        ..Default::default()
    };
    let mut a = Key::linear(0., [0.; 4]);
    a.outgoing = Some([0.; 4]);
    let mut b = Key::linear(1., [1.; 4]);
    b.incoming = Some([0.; 4]);
    child.result = Some(child.push(Operation::Curve(vec![a, b]), [Input::Argument("x".into())]));
    g.subgraphs.insert("smooth".into(), child);
    let stage = &mut g.emitters[0].spawn;
    let t = stage.push(Operation::Pass, [Input::scalar(0.25)]);
    let end = stage.push(
        Operation::Call {
            group: "smooth".into(),
            sockets: 1,
        },
        [Input::Socket(t)],
    );
    stage.push(Operation::Store(Attribute::Color), [Input::Socket(end)]);
    let mut sim = g.compile(Limits::desktop())?.instance();
    sim.inspect = Some(Inspect::default());
    sim.step();
    assert_eq!(sim.particles()[0].color(), [0.15625; 4]);
    assert!(
        sim.traces()
            .iter()
            .any(|t| t.group.as_deref() == Some("smooth"))
    );
    a.hold = true;
    assert_eq!(a.between(b, 0.99), [0.; 4]);
    assert_eq!(a.between(b, 1.), [1.; 4]);
    g.subgraphs.get_mut("smooth").unwrap().nodes[0].kind = Operation::Kill;
    assert!(g.validate().is_err());
    Ok(())
}

#[test]
fn shared_budget_reserves_feedback_and_resists_frame_time_jitter() -> Result<(), String> {
    let program = one().compile(Limits::default())?;
    let mut budget = Governor::new(120, 8192, 16.)?;
    let mut important = Demand::new(Source(2), &program);
    important.interactive = true;
    important.particles = 60;
    let mut distant = Demand {
        source: Source(1),
        particles: 80,
        baked: true,
        priority: 1,
        ..Demand::new(Source(1), &program)
    };
    let near = Demand {
        source: Source(3),
        particles: 55,
        priority: 2,
        ..distant
    };
    let plan = budget.assign(&[distant, important, near])?;
    assert_eq!(plan.particles, 115);
    assert_eq!(
        plan.choices[&Source(1)].representation,
        Representation::Sheet
    );
    assert_eq!(plan.choices[&Source(2)].slots, 60);
    distant.visible = false;
    assert_eq!(
        budget.assign(&[distant])?.choices[&Source(1)].representation,
        Representation::Hidden
    );
    assert!(budget.assign(&[near, near]).is_err());
    for i in 0..25 {
        budget.observe(Some(if i % 2 == 0 { 16.5 } else { 15.5 }))?;
    }
    assert_eq!(budget.fraction(), 1.);
    for _ in 0..100 {
        budget.observe(Some(26.))?;
    }
    assert_eq!(budget.fraction(), 0.25);
    let plan = budget.assign(&[important, near])?;
    assert_eq!(plan.excess, [30, 0]);
    assert_eq!(plan.choices[&Source(2)].slots, 60);
    for _ in 0..300 {
        budget.observe(Some(5.))?;
    }
    assert_eq!(budget.fraction(), 1.);
    Ok(())
}

#[test]
fn tightening_slots_stops_future_births_without_erasing_live_state() -> Result<(), String> {
    let mut graph = one();
    graph.emitters[0].burst = 7;
    graph.emitters[0].rate = 40;
    graph.emitters[0].lifetime = 0.5;
    let p = graph.compile(Limits::default())?;
    let mut sim = p.instance();
    sim.admit(3);
    assert_eq!(sim.step().born, 3);
    sim.admit(0);
    assert_eq!(sim.step().alive, 3);
    let checkpoint = sim.checkpoint()?;
    let mut new = p.instance();
    new.restore(&checkpoint)?;
    assert_eq!(new.admitted(), 0);
    for _ in 0..12 {
        assert_eq!(new.step().born, 0);
    }
    assert_eq!(new.stats().alive, 0);
    new.admit(4);
    assert_eq!(new.step().born, 4);
    Ok(())
}

#[test]
fn channel_routes_use_names_and_reject_wrong_types_and_duplicate_gpu_ticks() -> Result<(), String> {
    let mut a = one();
    a.attributes = vec!["score".into(), "heading".into(), "active".into()];
    a.channels = vec!["unlock".into()];
    a.payloads.insert(
        "unlock".into(),
        [
            ("score".into(), FieldType::Integer),
            ("active".into(), FieldType::Flag),
            ("heading".into(), FieldType::Direction),
        ]
        .into(),
    );
    let mut b = a.clone();
    b.attributes.reverse();
    let src = a.compile(Limits::desktop())?;
    let dst = b.compile(Limits::desktop())?;
    let mut values: Payload = [
        ("score".into(), Datum::Integer(4)),
        ("active".into(), Datum::Flag(true)),
        ("heading".into(), Datum::Direction([0., 1., 2.])),
    ]
    .into();
    let input = Event::message(&src, "unlock", [1.; 3], &values)?;
    let mut out = input;
    out.particle.tag[0] = 0;
    let mut bus = Bus::default();
    bus.bind_gpu(Source(1), src.clone());
    bus.bind_gpu(Source(2), dst.clone());
    bus.links.push(EventFilter {
        from: Source(1),
        source_emitter: Some(0),
        mask: out.signals(),
        target: Source(2),
        signal: Signal::Channel("unlock".into()),
    });
    bus.publish_gpu(Source(1), 17, &[out]);
    bus.publish_gpu(Source(1), 17, &[out]);
    bus.publish_gpu(Source(1), 6, &[out]);
    assert_eq!(bus.advance(0.)?.len(), 1);
    assert_eq!(bus.skipped, 2);
    assert!(bus.flush_gpu(Source(2), |_| Err("busy".into())).is_err());
    let routed = bus.drain_gpu(Source(2));
    assert_eq!(routed.len(), 1);
    assert_eq!(routed[0].payload(&dst, "unlock")?, values);
    assert_eq!(routed[0].particle.data[EXTRA][0], 1.);
    values.insert("score".into(), Datum::Scalar(4.));
    assert!(Event::message(&src, "unlock", [1.; 3], &values).is_err());
    b.payloads
        .get_mut("unlock")
        .unwrap()
        .insert("score".into(), FieldType::Flag);
    assert!(
        out.routed(
            &src,
            b.compile(Limits::default())?.as_ref(),
            &Signal::Channel("unlock".into())
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn scene_queries_keep_object_transforms_layers_and_solid_flags() -> Result<(), String> {
    use xrack_runtime::{Color, scene3d::SceneObject};
    let color = Color(0xffffffff);
    let mut wall =
        SceneObject::cuboid("wall", [14., 2., 0.], [0.4, 4., 4.], [0., 0., 45.], color).unwrap();
    wall.layers = 2;
    let visible = SceneObject::sphere("other", [10., 2., 0.], 3., color).unwrap();
    let mut trigger = visible.clone().with_trigger(true);
    trigger.layers = 2;
    let items = [
        wall.clone(),
        visible.clone(),
        wall.with_collidable(false),
        trigger,
    ];
    let selection = SceneSelection {
        layers: 2,
        ..Default::default()
    };
    let s = selection.capture(&items, [14., 2., 0.], 2.)?;
    assert_eq!(s.shapes.len(), 1);
    let (t, n, _) = s.cast([-2., 0., 0.], [4., 0., 0.], 0.05).unwrap();
    assert!((0.43..0.46).contains(&t), "{t}");
    assert!(n[0] < -0.6 && n[1].abs() > 0.6);
    let sphere = SceneSelection {
        objects: ["other".to_owned()].into(),
        ..Default::default()
    }
    .capture(&items, [10., 2., 0.], 3.)?;
    assert!((sphere.distance([0.; 3]) + 1.).abs() < 0.001);
    let solid = SceneSelection {
        layers: 2,
        detail: Detail::Surface(Grid {
            origin: [-1.; 3],
            step: [0.125; 3],
            size: [17; 3],
        }),
        ..Default::default()
    };
    let sdf = solid.capture(&items, [14., 2., 0.], 2.)?;
    assert!(sdf.distance([0.; 3]) < -0.06);
    assert!(sdf.distance([1., 0., 0.]) > 0.45);
    Ok(())
}

#[test]
fn restarting_an_empty_decorative_pool_keeps_global_emitter_time() {
    let mut graph = one();
    let layer = &mut graph.emitters[0];
    layer.delay = 80_000;
    layer.burst = 5;
    layer.duration = Some(2);
    let mut state = graph.compile(Limits::desktop()).unwrap().instance();
    state.restart_at(79_999);
    assert_eq!(state.step().born, 0);
    assert_eq!(state.step().born, 5);
    state.restart_at(80_001);
    assert!(state.events().is_empty());
    assert_eq!(state.step().alive, 0);
    assert_eq!(state.tick(), 80_002);
}

#[test]
fn optical_detail_respects_the_profile_and_rejects_unbounded_sources() {
    let mut effect = hearth(Space::World);
    let high = effect.compile(Limits::desktop()).unwrap();
    let low = effect
        .compile(Limits {
            quality: Quality::Low,
            ..Limits::mobile(false)
        })
        .unwrap();
    let near = high.flow.as_ref().unwrap();
    let far = low.flow.as_ref().unwrap();
    assert!(near.medium.optics.detail > 0.);
    assert_eq!(far.medium.optics.detail, 0.);
    assert_eq!(far.medium.optics.light_steps, 0);
    assert!(far.cells <= 8192);
    assert_eq!(near.medium.optics.core, far.medium.optics.core);
    effect.medium.as_mut().unwrap().optics.detail = 1.2;
    assert!(effect.validate().is_err());
    effect.medium.as_mut().unwrap().optics = Optics {
        core_heat: 0.,
        ..Default::default()
    };
    assert!(effect.validate().is_err());
    effect.medium.as_mut().unwrap().optics = Optics {
        flame_extinction: -0.5,
        ..Default::default()
    };
    assert!(effect.validate().is_err());
}

fn route_batches(steps: &[u32], rates: [u32; 2]) -> Result<Vec<(u64, u64)>, String> {
    let mut src = EffectGraph {
        frequency: rates[0],
        emitters: vec![Layer::default()],
        ..Default::default()
    };
    src.emitters[0].rate = 0;
    src.emitters[0].burst = 1;
    let parent = src.compile(Limits::desktop())?;
    let mut target = src.clone();
    target.emitters[0].burst = 0;
    target.frequency = rates[1];
    target
        .links
        .push(Link::new(None, Signal::Birth, "source", 1));
    let child = target.compile(Limits::desktop())?;
    let mut bus = Bus::default();
    bus.insert(Source(10), parent.instance());
    bus.insert(Source(20), child.instance());
    bus.links.push(EventFilter {
        from: Source(10),
        source_emitter: None,
        mask: parent.signal(&Signal::Birth).unwrap(),
        target: Source(20),
        signal: Signal::Birth,
    });
    let mut events = vec![];
    for &step in steps {
        for e in bus.advance(step as f64 / 120.)? {
            events.push((e.source.0, e.tick));
        }
    }
    assert_eq!((bus.skipped, bus.rejected), (0, 0));
    Ok(events)
}
#[test]
fn local_routes_use_tick_boundaries_across_partial_frames_and_catchup() -> Result<(), String> {
    for hz in [[120, 120], [60, 120], [120, 60], [75, 90], [240, 60]] {
        let fine = route_batches(&[1; 12], hz)?;
        assert!(fine.iter().any(|e| e.0 == 20));
        assert_eq!(fine, route_batches(&[12], hz)?);
        assert_eq!(fine, route_batches(&[3, 2, 3, 4], hz)?);
    }
    assert_eq!(route_batches(&[2], [120, 120])?, vec![(10, 0), (20, 1)]);
    assert_eq!(
        route_batches(&[1; 60], [120, 60])?,
        route_batches(&[60, 0], [120, 60])?
    );
    Ok(())
}

#[test]
fn formulas_reject_unchecked_code_and_recursive_dependencies() -> Result<(), String> {
    let mut kernel = Kernel {
        inputs: vec![FieldType::Scalar],
        output: FieldType::Scalar,
        expression: "a sin 2 * 1 +".into(),
    };
    assert_eq!(kernel.compile()?.evaluate([[0.; 4]; 3]), [1.; 4]);
    for text in ["a b +", "a a", "a +", "a NaN *", "@compute", "a return"] {
        kernel.expression = text.into();
        assert!(kernel.compile().is_err(), "{text}");
    }
    let mut g = one();
    let p = SimulationPass {
        name: "solve".into(),
        dependencies: vec!["solve".into()],
        group: "block".into(),
        after: Stage::Update,
        iterations: 2,
    };
    g.subgraphs.insert("block".into(), Graph::default());
    g.emitters[0].passes.push(p);
    assert!(g.compile(Limits::default()).is_err());
    g.emitters[0].passes.clear();
    g.imports.insert("wind".into(), "flow.xrvfxlib".into());
    let module = Module {
        imports: g.imports.clone(),
        ..Default::default()
    };
    let bytes = serde_json::to_vec(&g).unwrap();
    assert!(EffectGraph::link(&bytes, |_| Ok(serde_json::to_vec(&module).unwrap())).is_err());
    Ok(())
}

#[test]
fn spatial_batches_filter_actual_bounds_and_survive_negative_cells() -> Result<(), String> {
    let mut graph = one();
    graph.attributes.push("size".into());
    graph.channels.push("splash".into());
    let schema: Channel = [("size".into(), FieldType::Integer)].into();
    graph.payloads.insert("splash".into(), schema.clone());
    let program = graph.compile(Limits::default())?;
    let mut bus = Bus::default();
    bus.spatial.declare("splash", schema, 10.)?;
    for i in [1, 2] {
        let x = (i - 1) as f32 * 6.;
        bus.bind_gpu(Source(i), program.clone());
        bus.subscribe(
            Source(i),
            "splash",
            Bounds {
                min: [x - 4., -5., -5.],
                max: [x + 4., 5., 5.],
            },
        )?;
    }
    let message = |x: f32, v| Message {
        point: [x, 0., 0.],
        values: [("size".into(), v)].into(),
    };
    assert!(
        bus.spatial
            .publish(
                "splash",
                vec![
                    message(1., Datum::Integer(33)),
                    message(0., Datum::Flag(true))
                ]
            )
            .is_err()
    );
    bus.spatial.publish(
        "splash",
        vec![
            message(-1., Datum::Integer(2)),
            message(3., Datum::Integer(1)),
            message(6., Datum::Integer(5)),
        ],
    )?;
    let result = bus.dispatch();
    assert_eq!(
        result,
        Delivery {
            batches: 1,
            messages: 3,
            delivered: 4,
            skipped: 0,
            cells: 2
        }
    );
    for id in [1, 2] {
        assert_eq!(bus.drain_gpu(Source(id)).len(), 2);
    }
    assert_eq!(bus.spatial.pending(), 0);
    bus.advance(0.)?;
    assert_eq!(bus.spatial.last, result);
    assert_eq!(bus.dispatch(), Delivery::default());
    bus.remove(Source(1));
    bus.spatial
        .publish("splash", vec![message(-1., Datum::Integer(4))])?;
    assert_eq!(bus.dispatch().delivered, 0);
    Ok(())
}

#[test]
fn wide_group_calls_inline_into_three_operand_instructions() -> Result<(), String> {
    let mut root = one();
    let mut group = Graph {
        arguments: (0..MAX_ARGUMENTS).map(|i| format!("p{i}")).collect(),
        ..Default::default()
    };
    let mut out = group.push(Operation::Pass, [Input::Argument("p0".into())]);
    for i in 1..MAX_ARGUMENTS {
        out = group.push(
            Operation::Add,
            [Input::Socket(out), Input::Argument(format!("p{i}"))],
        );
    }
    group.result = Some(out);
    root.subgraphs.insert("sum".into(), group);
    let stage = &mut root.emitters[0].spawn;
    let value = stage.push(
        Operation::Call {
            group: "sum".into(),
            sockets: MAX_ARGUMENTS as u8,
        },
        (0..MAX_ARGUMENTS)
            .map(|i| Input::scalar(i as f32 / 256.))
            .collect::<Vec<_>>(),
    );
    stage.push(Operation::Store(Attribute::Color), [Input::Socket(value)]);
    let mut sim = root.compile(Limits::desktop())?.instance();
    sim.step();
    assert_eq!(sim.particles()[0].color(), [120. / 256.; 4]);
    root.subgraphs
        .get_mut("sum")
        .unwrap()
        .arguments
        .push("overflow".into());
    assert!(root.validate().is_err());
    Ok(())
}
