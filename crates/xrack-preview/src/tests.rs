use super::inspection::{contains_password, inspect_nodes};
use super::*;

#[test]
fn world_offset_guards_both_part_tickets_and_returns_only_pose_fields() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let source = r#"struct Offset { valid:bool, center:point2d, position:point3d, orientation:quaternion3d, secret:string }
            export component Demo inherits Window {
                public function xrack-world-offset(i:int,t:int,p:int,u:int)->Offset {
                    Offset {valid:i==2 && p==3 && t==9007199254740993 && u==5, center:Point2D.new(-2px, 5px),
                        position:Point3D.new(1,2,3), orientation:Quaternion3D.identity(), secret:"payload"}
                }
            }"#;
    host.load("links.xr", source, Default::default(), None)
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let query = |parent, parent_ticket: &str| Request::WorldOffset {
        child: 2,
        ticket: "9007199254740993".into(),
        parent,
        parent_ticket: parent_ticket.into(),
    };
    assert!(host.request(query(2, "5")).is_err());
    assert!(host.request(query(3, "6")).is_err());
    assert!(host.request(query(3, "0")).is_err());
    let (reply, bytes) = host.request(query(3, "5")).unwrap();
    assert!(bytes.is_empty());
    assert_eq!(
        reply.world_offset.unwrap(),
        serde_json::json!({"center":[-2.,5.],"position":[1.,2.,3.],"orientation":[0.,0.,0.,1.]})
    );
}

#[test]
fn world_batch_checks_all_rows_and_invokes_the_typed_method_once() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let text = r#"struct Delta {
            index:int, ticket:int, center:point2d, position:point3d, rotation:vector3d, scale:vector3d,
        }
        export component Demo inherits Window {
            out property <int> calls;
            out property <float> total;
            public function xrack-world-batch(edits:[Delta]) -> bool {
                root.calls += 1;
                let mut sum = 0.0;
                for edit in edits {
                    if edit.ticket != 9007199254740993 + edit.index { return false; }
                    sum += edit.position.z + edit.center.y / 1px + edit.rotation.x * edit.scale.y;
                }
                root.total = sum;
                true
            }
        }"#;
    host.load("group.xr", text, Default::default(), None)
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let active = host.active.as_ref().unwrap().instance.clone();
    let edit = |i: i64| PlacementEdit {
        index: i,
        ticket: (9007199254740993_i64 + i).to_string(),
        center: [1., 2.],
        position: [0., 0., 3.],
        rotation: [4., 0., 0.],
        scale: [1., 0.5, 1.],
    };
    let mut send = |edits| host.request(Request::WorldBatch { edits });
    assert!(send(vec![]).is_err());
    assert!(send(vec![edit(1), edit(1)]).is_err());
    let mut invalid = edit(2);
    invalid.scale[0] = 0.;
    assert!(send(vec![edit(1), invalid]).is_err());
    assert_eq!(active.get("calls").unwrap(), Value::Int(0));
    send(vec![edit(1), edit(2)]).unwrap();
    assert_eq!(active.get("calls").unwrap(), Value::Int(1));
    assert_eq!(active.get("total").unwrap(), Value::Float(14.));
    let mut stale = edit(2);
    stale.ticket = "1".into();
    assert!(send(vec![edit(1), stale]).is_err());
    assert_eq!(active.get("total").unwrap(), Value::Float(14.));
}

#[test]
fn world_steps_and_impulses_require_a_live_generation_and_bounded_inputs() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let text = r#"export component Demo inherits Window {
            out property <int> ticks;
            out property <float> velocity;
            public function xrack-world-drive(id:string,a:int,b:int,x:float) -> bool {
                if id != "lift" || a != 9007199254740993 || b != 9 || x < 0 || x > 1.5 { return false; }
                root.velocity=x; true
            }
            public function xrack-world-step() -> float { root.ticks += 1; root.ticks == 3 ? 4.5 : 0.0 }
            public function xrack-world-impulse(i:int,t:int,v:vector3d) -> bool {
                if i != 0 || t != 9007199254740993 {return false;}
                root.velocity += v.y; true
            }
        }"#;
    host.load("motion.xr", text, Default::default(), None)
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let app = host.active.as_ref().unwrap().instance.clone();
    for steps in [-1, 0, 5, i64::MAX] {
        assert!(
            host.request(Request::WorldStep {
                steps,
                threshold: None
            })
            .is_err()
        );
    }
    let kick = |ticket: &str, y| Request::WorldImpulse {
        index: 0,
        ticket: ticket.into(),
        amount: [0., y, 0.],
    };
    let key = "9007199254740993";
    assert!(host.request(kick("9007199254740992", 1.)).is_err());
    assert!(host.request(kick(key, f64::NAN)).is_err());
    let drive = |a: &str, b: &str, target: f64| Request::WorldDrive {
        id: "lift".into(),
        first_ticket: a.into(),
        second_ticket: b.into(),
        target,
    };
    assert!(host.request(drive("9007199254740992", "9", 1.)).is_err());
    assert!(host.request(drive(key, "8", 1.)).is_err());
    assert!(host.request(drive(key, "9", f64::NAN)).is_err());
    assert!(host.request(drive(key, "9", 2.)).is_err());
    assert_eq!(app.get("velocity").unwrap(), Value::Float(0.));
    host.request(drive(key, "9", 1.25)).unwrap();
    assert_eq!(app.get("velocity").unwrap(), Value::Float(1.25));
    host.request(drive(key, "9", 0.)).unwrap();
    host.request(kick(key, 4.8)).unwrap();
    for threshold in [0., -0.01, f64::NAN, f64::INFINITY] {
        assert!(
            host.request(Request::WorldStep {
                steps: 1,
                threshold: Some(threshold)
            })
            .is_err()
        );
    }
    let advance = host
        .request(Request::WorldStep {
            steps: 4,
            threshold: Some(4.5),
        })
        .unwrap()
        .0
        .world_advance
        .unwrap();
    assert_eq!(advance, serde_json::json!({"steps":3,"paused":true}));
    assert_eq!(app.get("velocity").unwrap(), Value::Float(4.8));
    assert_eq!(app.get("ticks").unwrap(), Value::Int(3));
    let normal = host
        .request(Request::WorldStep {
            steps: 4,
            threshold: None,
        })
        .unwrap()
        .0
        .world_advance
        .unwrap();
    assert_eq!(normal, serde_json::json!({"steps":4,"paused":false}));
    assert_eq!(app.get("ticks").unwrap(), Value::Int(7));
    assert!(host.active.as_ref().unwrap().windows.paused());
}

#[test]
fn world_drag_checks_the_generation_and_preserves_the_exact_coordinates() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let text = r#"export component Demo inherits Window {
            out property <float> height-read;
            public function xrack-world-transform(index:int,ticket:int,angles:vector3d,factors:vector3d) -> bool {
                if index != 1 || ticket != 9007199254740993 { return false; }
                root.height-read = angles.z * factors.y;
                true
            }
            public function xrack-world-drag(index:int,ticket:int,center:point2d,position:point3d) -> bool {
                if index != 1 || ticket != 9007199254740993 { return false; }
                root.height-read = center.y / 1px + position.z;
                true
            }
        }"#;
    host.load("edit.xr", text, Default::default(), None)
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let query = |index, ticket: &str, z| Request::WorldFrame {
        index,
        ticket: ticket.to_owned(),
        center: [3., 10.],
        position: [-1., 2., z],
        transform: None,
    };
    let app = host.active.as_ref().unwrap().instance.clone();
    let key = "9007199254740993";
    assert!(host.request(query(1, "9007199254740992", 4.)).is_err());
    assert!(host.request(query(1, key, f64::INFINITY)).is_err());
    assert!(host.request(query(-1, key, 2.)).is_err());
    assert_eq!(app.get("height-read").unwrap(), Value::Float(0.));
    host.request(query(1, key, 0.25)).unwrap();
    assert_eq!(app.get("height-read").unwrap(), Value::Float(10.25));
    let sample = |sy| {
        serde_json::from_value::<Request>(serde_json::json!({
            "type":"world_frame","index":1,"ticket":key,"center":[0.,0.],"position":[0.,0.,0.],
            "transform":{"rotation":[0.,10.,-45.],"scale":[1.,sy,1.]}
        }))
        .unwrap()
    };
    assert!(host.request(sample(0.)).is_err());
    assert!(host.request(sample(100.1)).is_err());
    assert_eq!(app.get("height-read").unwrap(), Value::Float(10.25));
    host.request(sample(1.5)).unwrap();
    assert_eq!(app.get("height-read").unwrap(), Value::Float(-67.5));
    assert!(host.active.as_ref().unwrap().windows.paused());
}

#[test]
fn world_snapshot_keeps_tickets_exact_and_omits_custom_payloads() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let query = |since| Request::WorldSnapshot {
        id: "world".into(),
        since,
        views: None,
    };
    assert!(host.request(query(None)).is_err());
    let text = r#"struct Item { id:string, part:string, prefab:string, kind:string, scope:string, home:string,
            parent:int, slot:int, ticket:int, value:int, removed:bool, center:point2d, position:point3d, data:string }
            struct BoxInfo {index:int,piece:int,kind:string,sensor:bool, layer:int, mask:int, center:point2d,
                map-size:vector2d, angle:float, position:point3d, size:vector3d, orientation:quaternion3d}
            struct Telemetry {index:int,ticket:int,mode:string,mass:float,sleeping:bool,velocity:vector3d,spin:vector3d,map-speed:vector2d}
            struct Sample {position:point3d,center:point2d,normal:vector3d,map-normal:vector2d,impulse:vector3d,strength:float}
            struct Hit {body:int,other:int,ticket:int,other-ticket:int,touching:bool,points:[Sample]}
            struct Constraint {id:string,kind:string,first:int,second:int,first-ticket:int,second-ticket:int,
                a:point3d,b:point3d,map-a:point2d,map-b:point2d,axis:vector3d,map-axis:vector2d,
                motor:bool,min:float,max:float,position:float,target:float,linear:float,angular:float}
            struct Report { room:string,visit:int,rows:[Item], boxes:[BoxInfo], sensing:bool, impacts:[Hit],reporting:bool,joints:[Constraint],
                motions:[Telemetry],physics-ready:bool }
            component Store inherits Rectangle {
                out property <int> revision;
                public function touch() { root.revision += 1; }
                public function reset() { root.revision = 2; }
            }
            export component Demo inherits Window {
                world := Store {}
                public function reset() { world.reset(); }
                out property <int> reads;
                in-out property <int> target: 2;
                in-out property <int> endpoint: 2;
                public function touch() { world.touch(); }
                public function xrack-world-snapshot() -> Report {
                    root.reads += 1;
                    Report {room:"hall",visit:2,rows:[Item { id:"player",part:"arm",prefab:"Rig",kind:"rod",
                        scope:"world",home:"",parent:-1,slot:4,ticket:9007199254740993,value:6,removed:false,
                        center:Point2D.new(12px,32px),position:Point3D.new(1,2,3),data:"private" },
                        Item {id:"deck",part:"base",prefab:"Tile",kind:"ground",scope:"world",home:"",parent:-1,
                            slot:3,ticket:2,value:0,removed:false,center:Point2D.new(0px,0px),position:Point3D.new(0,0,0),data:"private"}],
                        joints:[Constraint{id:"rail",kind:"Prismatic",first:0,second:1,first-ticket:9007199254740993,second-ticket:root.endpoint,
                            a:Point3D.new(1,0,0),b:Point3D.new(1,1,0),map-a:Point2D.new(10px,10px),map-b:Point2D.new(10px,0px),
                            axis:Vector3D.new(0,1,0),map-axis:Vector2D.new(0px,-10px),motor:true,min:0,max:2,position:1,target:1.5,linear:0.3,angular:0}],
                        reporting:true,impacts:[Hit{body:0,other:1,ticket:9007199254740993,other-ticket:root.target,touching:true,
                            points:[Sample {position:Point3D.new(0,0,0),center:Point2D.new(0px,0px),normal:Vector3D.new(0,1,0),
                                map-normal:Vector2D.new(0px,-32px),impulse:Vector3D.new(0,4,0),strength:4}]}],
                        motions:[Telemetry {index:0,ticket:9007199254740993,mode:"Planar",mass:1.5,sleeping:false,
                            velocity:Vector3D.new(0,3,0),spin:Vector3D.new(0,0,2),map-speed:Vector2D.new(0px,-96px)},
                            Telemetry {index:1,ticket:2,mode:"Fixed",mass:0,sleeping:false,
                                velocity:Vector3D.new(0,0,0),spin:Vector3D.new(0,0,0),map-speed:Vector2D.new(0px,0px)}],
                        physics-ready:true,sensing:true,boxes:[BoxInfo {index:0,piece:0,kind:"Box",sensor:true,layer:2,mask:4294967295,
                            center:Point2D.new(12px,32px),map-size:Vector2D.new(28px,15px),angle:30,
                            position:Point3D.new(1,2,3),size:Vector3D.new(3,2,1),orientation:Quaternion3D.identity()},
                            BoxInfo {index:0,piece:1,kind:"Sphere",sensor:true,layer:2,mask:4294967295,
                            center:Point2D.new(2px,3px),map-size:Vector2D.new(10px,10px),angle:0,
                            position:Point3D.new(1,0,3),size:Vector3D.new(1,1,1),orientation:Quaternion3D.identity()}]}
                }
            }"#;
    host.load("world.xr", text, Default::default(), None)
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let app = host.active.as_ref().unwrap().instance.clone();
    app.invoke("touch", &[]).unwrap();
    let (reply, bytes) = host.request(query(None)).unwrap();
    let revision = reply.world_revision.unwrap();
    let cached = host.request(query(Some(revision.clone()))).unwrap().0;
    assert!(cached.world_snapshot.is_none());
    assert_eq!(cached.world_revision.as_deref(), Some(revision.as_str()));
    assert_eq!(app.get("reads").unwrap(), Value::Int(1));
    app.invoke("touch", &[]).unwrap();
    let changed = host.request(query(Some(revision.clone()))).unwrap().0;
    assert!(changed.world_snapshot.is_some());
    assert_ne!(changed.world_revision, Some(revision));
    assert_eq!(app.get("reads").unwrap(), Value::Int(2));
    assert!(bytes.is_empty());
    let data = reply.world_snapshot.unwrap();
    assert_eq!(data["rows"][0]["ticket"], "9007199254740993");
    assert_eq!(data["sensing"], true);
    assert_eq!(data["boxes"][0]["mapSize"], serde_json::json!([28., 15.]));
    assert_eq!(data["boxes"][0]["mask"], 4294967295_u32);
    assert_eq!(data["boxes"][0]["angle"], 30.);
    assert_eq!(data["boxes"][1]["piece"], 1);
    assert_eq!(data["boxes"][1]["kind"], "Sphere");
    assert_eq!(data["physicsReady"], true);
    assert_eq!(data["impacts"][0]["strength"], 4.);
    assert_eq!(
        data["impacts"][0]["points"][0]["normal"],
        serde_json::json!([0., 1., 0.])
    );
    let rail = &data["joints"][0];
    assert_eq!(rail["first"]["ticket"], "9007199254740993");
    assert_eq!(rail["second"]["position"], serde_json::json!([1., 1., 0.]));
    assert_eq!(rail["position"], 1.);
    assert_eq!(rail["target"], 1.5);
    app.set("endpoint", Value::Int(4)).unwrap();
    assert!(host.request(query(None)).is_err());
    app.set("endpoint", Value::Int(2)).unwrap();
    app.set("target", Value::Int(3)).unwrap();
    assert!(host.request(query(None)).is_err());
    // Reload preserves public inputs. Restore the correct generation
    // before staging the next scene.
    app.set("target", Value::Int(2)).unwrap();
    assert_eq!(data["rows"][0]["motion"]["mass"], 1.5);
    assert_eq!(
        data["rows"][0]["motion"]["mapSpeed"],
        serde_json::json!([0., -96.])
    );
    assert_eq!(data["rows"][0]["center"], serde_json::json!([12., 32.]));
    assert!(!data.to_string().contains("private"));

    let old = changed.world_revision.unwrap();
    host.load(
        "world.xr",
        &text.replace("hall", "dock"),
        Default::default(),
        None,
    )
    .unwrap();
    // Staging a new candidate must not invalidate the active game.
    let pending = host.request(query(Some(old.clone()))).unwrap().0;
    assert!(pending.world_snapshot.is_none());
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let next = &host.active.as_ref().unwrap().instance;
    next.invoke("reset", &[]).unwrap();
    assert_eq!(
        next.cached_preview_child_integer("world", "revision", None),
        Some(2)
    );
    let reloaded = host.request(query(Some(old.clone()))).unwrap().0;
    assert_ne!(reloaded.world_revision, Some(old));
    assert_eq!(reloaded.world_snapshot.unwrap()["room"], "dock");
}

#[test]
fn graph_observation_reads_only_cached_public_members_and_preserves_ticket_precision() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let query = |id: &str| Request::AnimationGraph { id: id.to_owned() };
    assert!(host.request(query("graph")).is_err());
    let text = r#"struct Playback {ticket: int}
            component Graph inherits Rectangle {
                out property <int> state-index: -1;
                private property <int> transition-index: 8;
                out property <Playback> playback;
                callback go() => {
                    root.state-index = 2;
                    root.playback = Playback { ticket: 9007199254740993 };
                }
            }
            export component Stage inherits Window {
                graph := Graph {}
                callback go() => { graph.go(); }
            }"#;
    host.load("graph.xr", text, Default::default(), None)
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    host.active
        .as_ref()
        .unwrap()
        .instance
        .invoke("go", &[])
        .unwrap();
    assert!(
        host.request(query("missing"))
            .unwrap()
            .0
            .animation_graph
            .is_none()
    );
    let (reply, bytes) = host.request(query("graph")).unwrap();
    assert!(bytes.is_empty());
    let graph = reply.animation_graph.unwrap();
    assert_eq!(graph.state, 2);
    assert_eq!(graph.transition, -1);
    assert_eq!(graph.ticket, "9007199254740993");
}

#[test]
fn curve_samples_validate_overrides_and_read_the_paused_scene() {
    let query = |time, slot, slope| Request::CurveFrame {
        time,
        slot,
        values: [0.25, 2.0, slope, 1.],
    };
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    assert!(host.request(query(0., 0, 0.)).is_err());
    let text = r#"struct Values { time:float, t0:float, m0:float }
            export component App inherits Window {
                out property <float> current;
                callback xrack-curve-sample(time:float,slot:int,at:float,v:float,left:float,right:float) -> Values => {
                    root.current=time;
                    Values {time:time,t0:v,m0:slot==2 ? v+left+right : at}
                }
            }"#;
    host.load("curves.xr", text, Default::default(), None)
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    assert!(host.request(query(-1., 0, 0.)).is_err());
    assert!(host.request(query(0., 32768, 0.)).is_err());
    assert!(host.request(query(0., 0, f64::NAN)).is_err());
    let values = host
        .request(query(1.25, 2, -0.5))
        .unwrap()
        .0
        .curve_frame
        .unwrap();
    assert_eq!(values["t0"], 2.);
    assert_eq!(values["m0"], 2.5);
    let active = host.active.as_ref().unwrap();
    assert!(active.windows.paused());
    assert_eq!(active.instance.get("current").unwrap(), Value::Float(1.25));
}

#[test]
fn ik_editor_seeks_and_renders_one_paused_instance() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let sample = |time, slot| Request::IkFrame {
        time,
        slot,
        point: [3., 4., 5.],
    };
    assert!(host.request(sample(0., -1)).is_err());
    let text = r#"struct TestPose { anchor: point3d, joint: point3d, tip: point3d,
            target: point3d, pole: point3d, valid: bool, reached: bool, clockwise: bool, upper: float, lower: float }
            export component Arm inherits Window {
                out property <float> cursor;
                callback xrack-ik-sample(seconds:float, slot:int, p:point3d) -> TestPose => {
                    root.cursor=seconds;
                    TestPose {anchor:p,joint:p,tip:p,target:p,pole:p,valid:true,reached:slot==0,clockwise:false,upper:1,lower:2}
                }
            }"#;
    host.load("arm.xr", text, Default::default(), None).unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    assert!(host.request(sample(f64::NAN, 0)).is_err());
    assert!(host.request(sample(0., 1024)).is_err());
    let (reply, _) = host.request(sample(0.45, 0)).unwrap();
    let pose = reply.ik_frame.unwrap();
    assert_eq!(pose.tip, [3., 4., 5.]);
    assert!(pose.reached);
    let active = host.active.as_ref().unwrap();
    assert!(active.windows.paused());
    assert_eq!(active.instance.get("cursor").unwrap(), Value::Float(0.45));
}

#[test]
fn joint_sampling_reports_projected_slots_and_rejects_invalid_requests() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let query = |weight, count| Request::JointFrame {
        clip: "Walk".into(),
        time: 0.25,
        yaw: 15.,
        pitch: 5.,
        strength: weight,
        joints: [vec![1; count], vec![2, 3]],
    };
    assert!(host.request(query(1., 1)).is_err());
    let text = r#"export component XrackJointPreview inherits Window {
            in-out property <string> clip-name;
            in-out property <float> time;
            in-out property <float> yaw;
            in-out property <float> pitch;
            in-out property <float> strength;
            out property <float> duration: 2.0;
            out property <bool> valid <- root.clip-name == "Walk" && root.time == 0.25 && root.strength == 0.5;
            callback joint-at(target: bool, index: int) -> projectedpoint3d => {
                Scene3D.project(root.yaw,root.pitch,4,Point2D.new(300px,240px),
                    Point3D.new(index == 3 ? 100 : 0,target ? 0.2 : 0,0))
            }
        }"#;
    host.load("joints.xr", text, Default::default(), None)
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    assert!(host.request(query(1.1, 1)).is_err());
    assert!(host.request(query(1., 513)).is_err());
    let (reply, _) = host.request(query(0.5, 1)).unwrap();
    let frame = reply.joint_frame.unwrap();
    assert!(frame.valid);
    assert_eq!(frame.duration, 2.);
    assert!(frame.points[0][0].is_some());
    assert!(frame.points[1][0].is_some());
    assert!(frame.points[1][1].is_none());
}

#[test]
fn replay_files_use_only_the_active_components_typed_callbacks() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let source = r#"
            export component Replay inherits Window {
                in-out property <[string]> recorded: ["initial"];
                callback import-replay(tokens: [string]) -> bool => {
                    let valid = Model.at(tokens, 0, "") == "archive";
                    if valid { root.recorded = tokens; }
                    valid
                }
                callback export-replay() -> [string] => { root.recorded }
            }
            export component Other inherits Window {
                callback import-replay(tokens: string) -> bool => { true }
                callback export-replay() -> int => { 1 }
            }
        "#;
    host.load(
        "preview-replay.xr",
        source,
        BTreeMap::new(),
        Some("Replay".into()),
    )
    .unwrap();
    assert!(
        host.request(Request::SaveReplay).is_err(),
        "a staged scene is not active"
    );
    let activated = host
        .request(Request::Activate {
            scene_selection: None,
        })
        .unwrap()
        .0;
    let capabilities = activated.replay_files.unwrap();
    assert!(capabilities.load && capabilities.save);
    let archive = vec!["archive".to_owned(), "航线".to_owned()];
    let loaded = host
        .request(Request::LoadReplay {
            tokens: archive.clone(),
        })
        .unwrap()
        .0;
    assert_eq!(loaded.replay_loaded, Some(true));
    let rejected = host
        .request(Request::LoadReplay {
            tokens: vec!["wrong format".into()],
        })
        .unwrap()
        .0;
    assert_eq!(rejected.replay_loaded, Some(false));
    assert!(
        host.request(Request::LoadReplay {
            tokens: vec!["archive".to_owned(), "a".repeat(1024 * 1024)]
        })
        .is_err()
    );
    assert!(
        host.request(Request::LoadReplay {
            tokens: vec!["archive".to_owned(), "\0".repeat(180_000)],
        })
        .is_err(),
        "escaping can exceed the file limit even when the decoded string fits",
    );
    let saved = host.request(Request::SaveReplay).unwrap().0;
    assert_eq!(saved.replay_tokens, Some(archive));

    host.load(
        "preview-replay.xr",
        source,
        BTreeMap::new(),
        Some("Other".into()),
    )
    .unwrap();
    let activated = host
        .request(Request::Activate {
            scene_selection: None,
        })
        .unwrap()
        .0;
    assert!(activated.replay_files.is_none());
    assert!(
        host.request(Request::LoadReplay {
            tokens: vec!["archive".to_owned()]
        })
        .is_err()
    );
    assert!(host.request(Request::SaveReplay).is_err());
}

#[test]
fn game_save_files_do_not_dispatch_to_replay_callbacks() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let source = r#"
            export component World inherits Window {
                in-out property <[string]> state: ["fresh"];
                callback import-save(tokens: [string]) -> bool => {
                    let valid = Model.at(tokens, 0, "") == "world";
                    if valid { root.state = tokens; }
                    valid
                }
                callback export-save() -> [string] => { root.state }
            }
        "#;
    host.load(
        "preview-save.xr",
        source,
        BTreeMap::new(),
        Some("World".into()),
    )
    .unwrap();
    let activated = host
        .request(Request::Activate {
            scene_selection: None,
        })
        .unwrap()
        .0;
    assert!(activated.replay_files.is_none());
    let capabilities = activated.game_save_files.unwrap();
    assert!(capabilities.load && capabilities.save);
    assert!(host.request(Request::SaveReplay).is_err());
    let snapshot = vec!["world".into(), "基地".into()];
    let loaded = host
        .request(Request::LoadGameSave {
            tokens: snapshot.clone(),
        })
        .unwrap()
        .0;
    assert_eq!(loaded.game_save_loaded, Some(true));
    let invalid = host
        .request(Request::LoadGameSave {
            tokens: vec!["replay".into()],
        })
        .unwrap()
        .0;
    assert_eq!(invalid.game_save_loaded, Some(false));
    assert!(
        host.request(Request::LoadGameSave {
            tokens: vec!["\0".repeat(180_000)]
        })
        .is_err()
    );
    let saved = host.request(Request::SaveGameSave).unwrap().0;
    assert_eq!(saved.game_save_tokens, Some(snapshot));
}

#[test]
fn keep_game_imports_only_into_the_matching_staged_instance() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let source = r#"
            export component World inherits Window {
                out property <int> score;
                out property <int> imports;
                in-out property <[string]> log: ["base"];
                callback advance() => { root.score += 1; Model.append(root.log, "live"); }
                callback import-save(tokens: [string]) -> bool => {
                    root.score = Strings.to-int(Model.at(tokens, 0, ""), -1);
                    Model.append(root.log, "candidate");
                    root.imports += 1;
                    true
                }
                callback export-save() -> [string] => { [Strings.format("{}", root.score)] }
            }
            export component Other inherits Window {}
        "#;
    let load = |file: &str, component: &str, text: &str, keep: bool| {
        serde_json::from_value::<Request>(serde_json::json!({
                "type": "load", "filename": file, "component": component, "text": text, "keep_game": keep,
            })).unwrap()
    };
    let current = |host: &Host| host.active.as_ref().unwrap().instance.clone();
    let activate = || Request::Activate {
        scene_selection: None,
    };
    host.request(load("game.xr", "World", source, false))
        .unwrap();
    host.request(activate()).unwrap();
    current(&host).invoke("advance", &[]).unwrap();
    host.active.as_mut().unwrap().windows.set_paused(true);
    for rejected in [
        load("game.xr", "World", &source.replace("true", "false"), true),
        load(
            "game.xr",
            "World",
            &source.replace("import-save", "removed"),
            true,
        ),
        load("other.xr", "World", source, true),
        load("game.xr", "Other", source, true),
        load("game.xr", "World", "invalid", true),
    ] {
        assert!(host.request(rejected).is_err());
        assert!(host.pending.is_none());
        assert_eq!(current(&host).get("score").unwrap(), Value::Int(1));
        assert_eq!(current(&host).get("imports").unwrap(), Value::Int(0));
        assert_eq!(
            current(&host).get("log").unwrap(),
            Value::StringList(vec!["base".into(), "live".into()])
        );
    }
    let (reply, _) = host
        .request(load("game.xr", "World", source, true))
        .unwrap();
    assert!(reply.simulation.unwrap().paused);
    assert_eq!(current(&host).get("imports").unwrap(), Value::Int(0));
    host.request(activate()).unwrap();
    assert_eq!(current(&host).get("score").unwrap(), Value::Int(1));
    assert_eq!(current(&host).get("imports").unwrap(), Value::Int(1));
    assert_eq!(
        current(&host).get("log").unwrap(),
        Value::StringList(vec!["base".into(), "candidate".into()])
    );
    host.request(load("game.xr", "World", source, false))
        .unwrap();
    host.request(activate()).unwrap();
    assert_eq!(current(&host).get("score").unwrap(), Value::Int(0));
}

#[test]
fn keep_game_skips_an_empty_save_but_enforces_file_limits() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let source = r#"export component Game inherits Window {
            in-out property <[string]> state;
            callback export-save() -> [string] => { root.state }
            callback import-save(tokens: [string]) -> bool => { false }
        }"#;
    host.load("game.xr", source, BTreeMap::new(), None).unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    host.load_with_mode("game.xr", source, BTreeMap::new(), None, LoadMode::KeepGame)
        .unwrap();
    host.active
        .as_ref()
        .unwrap()
        .instance
        .set("state", Value::StringList(vec!["x".repeat(1_048_576)]))
        .unwrap();
    let failure = host
        .load_with_mode("game.xr", source, BTreeMap::new(), None, LoadMode::KeepGame)
        .unwrap_err();
    assert!(failure.message.contains("limit"));
    assert!(host.pending.is_none());
}

#[test]
fn stage_files_preserve_text_and_use_the_stage_hooks() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let source = r#"
            export component Workshop inherits Window {
                in-out property <string> stage: "";
                callback import-stage(contents: string) -> bool => {
                    let valid = Strings.contains(contents, "[markers]");
                    if valid { root.stage = contents; }
                    valid
                }
                callback reload-stage(contents: string) -> bool => {
                    let valid = Strings.contains(contents, "[markers]") && root.stage != "";
                    if valid { root.stage = contents; }
                    valid
                }
                callback export-stage() -> string => { root.stage }
            }
            export component WrongTypes inherits Window {
                callback import-stage(tokens: [string]) -> bool => { true }
                callback export-stage() -> [string] => { ["not stage text"] }
            }
        "#;
    host.load(
        "preview-stage.xr",
        source,
        BTreeMap::new(),
        Some("Workshop".into()),
    )
    .unwrap();
    assert!(host.request(Request::SaveStage).is_err());
    let active = host
        .request(Request::Activate {
            scene_selection: None,
        })
        .unwrap()
        .0;
    let capabilities = active.stage_files.unwrap();
    assert!(capabilities.load && capabilities.save);
    assert!(active.replay_files.is_none() && active.game_save_files.is_none());
    assert!(host.request(Request::SaveStage).is_err(), "empty stage");
    let stage = "S . G\r\n[markers]\r\npickup 电芯 1 0 battery\r\n";
    let loaded = host
        .request(Request::LoadStage {
            contents: stage.into(),
        })
        .unwrap()
        .0;
    assert_eq!(loaded.stage_loaded, Some(true));
    let rejected = host
        .request(Request::LoadStage {
            contents: "invalid stage".into(),
        })
        .unwrap()
        .0;
    assert_eq!(rejected.stage_loaded, Some(false));
    assert!(
        host.request(Request::LoadStage {
            contents: "a".repeat(1024 * 1024 + 1),
        })
        .is_err()
    );
    let saved = host.request(Request::SaveStage).unwrap().0;
    assert_eq!(saved.stage_contents.as_deref(), Some(stage));
    assert!(saved.game_save_tokens.is_none() && saved.replay_tokens.is_none());

    let draft = stage.replace("battery", "charge");
    let active = host.active.as_ref().unwrap().scope;
    let refreshed = host
        .request(Request::ReloadStage {
            contents: draft.clone(),
        })
        .unwrap()
        .0;
    assert_eq!(refreshed.stage_loaded, Some(true));
    assert_eq!(host.active.as_ref().unwrap().scope, active);
    assert!(host.pending.is_none());
    let rejected = host
        .request(Request::ReloadStage {
            contents: "invalid stage".into(),
        })
        .unwrap()
        .0;
    assert_eq!(rejected.stage_loaded, Some(false));
    assert_eq!(
        host.request(Request::SaveStage).unwrap().0.stage_contents,
        Some(draft)
    );

    host.load(
        "preview-stage.xr",
        source,
        BTreeMap::new(),
        Some("WrongTypes".into()),
    )
    .unwrap();
    let active = host
        .request(Request::Activate {
            scene_selection: None,
        })
        .unwrap()
        .0;
    assert!(active.stage_files.is_none());
    assert!(host.request(Request::SaveStage).is_err());
    assert!(
        host.request(Request::ReloadStage {
            contents: stage.into()
        })
        .is_err()
    );
}

#[test]
fn gamepad_protocol_orders_snapshots_and_neutralizes_held_input_on_reload() {
    let file = "/preview/gamepad.xr";
    let source = r#"
export component Probe inherits Window {
    in-out property <int> held: 0;
    in-out property <int> presses: 0;
    in-out property <int> releases: 0;
    in-out property <float> horizontal: 0;
    gamepad-changed(device, connected, left, right, buttons, lt, rt) => {
        if root.held == 0 && buttons == 1 { root.presses += 1; }
        if root.held == 1 && buttons == 0 { root.releases += 1; }
        root.held = buttons;
        root.horizontal = left.x;
    }
}
"#;
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let stage = |host: &mut Host| {
        assert!(
            host.load(file, source, BTreeMap::new(), None)
                .unwrap()
                .0
                .gamepad_enabled
        );
    };
    let activate = |host: &mut Host| {
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
    };
    let input = |host: &mut Host, reset, samples| {
        host.request(Request::Gamepad {
            input: serde_json::json!({ "reset": reset, "samples": samples }),
        })
    };
    let button = |buttons| {
        serde_json::json!({
            "device": 1, "connected": true, "left": [0.75, -0.4], "right": [0, 0],
            "triggers": [0, 0.5], "buttons": buttons
        })
    };
    let read = |host: &Host, name| host.active.as_ref().unwrap().instance.get(name).unwrap();

    stage(&mut host);
    activate(&mut host);
    input(&mut host, false, vec![button(1), button(1), button(0)]).unwrap();
    assert_eq!(read(&host, "presses"), xrack_interpreter::HostValue::Int(1));
    assert_eq!(
        read(&host, "releases"),
        xrack_interpreter::HostValue::Int(1)
    );
    input(&mut host, false, vec![button(1)]).unwrap();
    assert_eq!(
        read(&host, "horizontal"),
        xrack_interpreter::HostValue::Float(0.75)
    );

    let mut malformed = button(0);
    malformed["buttons"] = serde_json::json!(-1);
    assert!(input(&mut host, true, vec![malformed]).is_err());
    assert_eq!(read(&host, "held"), xrack_interpreter::HostValue::Int(1));

    stage(&mut host);
    assert_eq!(read(&host, "held"), xrack_interpreter::HostValue::Int(1));
    activate(&mut host);
    assert_eq!(read(&host, "held"), xrack_interpreter::HostValue::Int(0));
    assert_eq!(
        read(&host, "releases"),
        xrack_interpreter::HostValue::Int(2)
    );
    assert_eq!(
        read(&host, "horizontal"),
        xrack_interpreter::HostValue::Float(0.0)
    );

    input(&mut host, false, vec![button(1)]).unwrap();
    input(&mut host, true, Vec::new()).unwrap();
    assert_eq!(read(&host, "held"), xrack_interpreter::HostValue::Int(0));
    assert_eq!(read(&host, "presses"), xrack_interpreter::HostValue::Int(3));
    assert_eq!(
        read(&host, "releases"),
        xrack_interpreter::HostValue::Int(3)
    );
}

#[test]
fn debugger_steps_across_assignments_and_nested_callbacks() {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use xrack_interpreter::HostValue::Int;

    let filename = "/debug-source/stepper.xr";
    let source = r#"
export component Stepper inherits Window {
    out property <int> count: 0;
    Text { text <- "Count " + root.count; }
    callback add(int);
    add(delta) => {
        let amount = delta + 1;
        root.count += amount;
        root.count += 4;
    }
    callback run();
    run => {
        root.count += 1;
        root.add(2);
        root.count += 10;
    }
}
"#;
    let line = |text| source.lines().position(|line| line.contains(text)).unwrap() + 1;
    let stops = Rc::new(RefCell::new(Vec::new()));
    let actions = RefCell::new(VecDeque::from([
        DebugAction::Next,
        DebugAction::StepIn,
        DebugAction::Next,
        DebugAction::StepOut,
        DebugAction::Continue,
    ]));
    let debugger = Rc::new(Debugger::new({
        let stops = stops.clone();
        move |_, stop| {
            stops.borrow_mut().push(stop);
            actions
                .borrow_mut()
                .pop_front()
                .unwrap_or(DebugAction::Continue)
        }
    }));
    let mut host = Host {
        check: true,
        debugger: Some(debugger.clone()),
        ..Host::default()
    };
    let (reply, _) = host.load(filename, source, BTreeMap::new(), None).unwrap();
    assert!(reply.debug_locations.unwrap()[filename].contains(&line("count += 1;")));
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    host.request(Request::DebugBreakpoints {
        breakpoints: BTreeMap::from([(filename.to_owned(), vec![line("count += 1;")])]),
    })
    .unwrap();
    let instance = &host.active.as_ref().unwrap().instance;
    instance.invoke("run", &[]).unwrap();
    assert_eq!(instance.get("count").unwrap(), Int(18));

    let stops = stops.borrow();
    let current_line = |stop: &Stop| stop.frames[0].location.as_ref().unwrap().line;
    assert_eq!(
        stops.iter().map(current_line).collect::<Vec<_>>(),
        [
            line("count += 1;"),
            line("root.add(2)"),
            line("let amount"),
            line("count += amount"),
            line("count += 10"),
        ]
    );
    assert!(stops[0].breakpoint);
    assert_eq!(stops[0].properties, [("count".into(), "0".into())]);
    assert_eq!(stops[1].properties, [("count".into(), "1".into())]);
    assert_eq!(
        stops[3].locals,
        [("amount".into(), "3".into()), ("delta".into(), "2".into())]
    );
    assert_eq!(stops[3].frames.len(), 2);
    assert_eq!(
        stops[3].frames[1].location.as_ref().unwrap().line,
        line("root.add(2)")
    );
    assert_eq!(stops[4].frames.len(), 1);
}

#[test]
fn paused_properties_use_cached_public_state_without_forcing_bindings() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let text = r#"export component Probe inherits Window {
            out property <int> tick: 3;
            out property <string> stage: "Dock";
            private property <int> hidden: 12;
            out property <int> unused <- root.tick * 11;
            Text { text <- root.stage + " " + root.tick + " " + root.hidden; }
        }"#;
    host.load("clock.xr", text, BTreeMap::new(), None).unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let active = host.active.as_mut().unwrap();
    assert!(!active.windows.step());
    active.windows.set_paused(true);
    let values = active.instance.cached_preview_values(true);
    assert_eq!(values.len(), 2, "{values:?}");
    assert!(values.contains(&("tick".into(), "3".into())));
    assert!(values.contains(&("stage".into(), "\"Dock\"".into())));
    assert_eq!(
        active.instance.cached_preview_values(false),
        [("tick".into(), "3".into())]
    );
    assert!(active.windows.step());
    assert_eq!(active.windows.manual_steps(), 1);

    let (reply, _) = host.load("clock.xr", text, BTreeMap::new(), None).unwrap();
    let simulation = reply.simulation.unwrap();
    assert!(simulation.paused);
    assert_eq!(simulation.steps, 0);
    assert!(
        host.load("clock.xr", "invalid", BTreeMap::new(), None)
            .is_err()
    );
    assert!(host.active.as_ref().unwrap().windows.paused());
    let (reply, _) = host.load("other.xr", text, BTreeMap::new(), None).unwrap();
    assert!(!reply.simulation.unwrap().paused);
}

#[test]
fn paused_preview_tracks_cached_aliases_across_component_boundaries() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let source = r#"
            component Rig inherits Rectangle {
                in-out property <float> phase: 0.125;
                Text { text <- Strings.format("{}", root.phase); }
            }
            component Actor inherits Rectangle {
                rig := Rig {}
                in-out property <float> phase <-> rig.phase;
            }
            export component World inherits Window {
                actor := Actor {}
                in-out property <float> phase <-> actor.phase;
                out property <float> unused <- root.phase * 2;
            }
        "#;
    host.load("alias.xr", source, BTreeMap::new(), Some("World".into()))
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let instance = &host.active.as_ref().unwrap().instance;
    assert_eq!(
        instance.cached_preview_values(true),
        [("phase".into(), "0.125".into())]
    );
    instance.set("phase", Value::Float(0.75)).unwrap();
    assert_eq!(
        instance.cached_preview_values(true),
        [("phase".into(), "0.75".into())]
    );
}

#[test]
fn paused_preview_names_game_states_and_shows_affine_bases_without_payloads() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let text = r#"
            enum Phase { Idle, Ready(string) }
            struct Player { name: string }
            export component Probe inherits Window {
                out property <Phase> phase: Phase::Ready("private payload");
                out property <Player> player: Player { name: "private record" };
                out property <transform2d> hud: Transform2D.translation(8px, -2px);
                out property <transform3d> pose: Transform3D.from-basis(
                    Point3D.new(4, 5, 6), Vector3D.new(-1, 0, 0),
                    Vector3D.new(1, 2, 0), Vector3D.new(0, 0, 3));
            }
        "#;
    host.load("pose.xr", text, BTreeMap::new(), None).unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let active = host.active.as_ref().unwrap();
    let values = active.instance.cached_preview_values(false);
    assert_eq!(values.len(), 3, "{values:?}");
    assert!(
        values.contains(&("phase".into(), "Phase::Ready".into())),
        "{values:?}"
    );
    assert!(values.contains(&("hud".into(), "O(8px, -2px) X(1, 0) Y(0, 1)".into())));
    assert!(values.contains(&(
        "pose".into(),
        "O(4, 5, 6) X(-1, 0, 0) Y(1, 2, 0) Z(0, 0, 3)".into()
    )));
    assert_eq!(active.instance.cached_preview_values(true), values);
}

#[test]
fn inspection_reports_frame_geometry_and_omits_password_text() {
    struct Text;
    impl xrack_layout::TextMeasurer for Text {
        fn measure(&mut self, _: &str, _: f32, _: f32) -> xrack_layout::Size {
            xrack_layout::Size::new(40.0, 16.0)
        }
    }
    let mut scene = xrack_runtime::Node::new("Window", None);
    let mut field = xrack_runtime::Node::new("LineEdit", Some("secret"));
    field.write_input("input-type", xrack_runtime::InputType::Password);
    field.write_input("text", "sensitive".to_owned());
    scene.push_child(field);
    let size = xrack_layout::Size::new(200.0, 120.0);
    let layout = xrack_layout::layout(&scene, size, &mut Text);
    let inspection = inspect_nodes(&scene, &layout, Some(&[0]), &BTreeMap::new());
    assert!(!inspection.truncated);
    let field = inspection
        .elements
        .iter()
        .find(|item| item.id.as_deref() == Some("secret"))
        .unwrap();
    assert!(field.focused);
    assert!(field.bounds[2] > 0.0);
    assert!(field.label.is_none());
    assert!(contains_password(&scene));
}

#[test]
fn preview_uses_compiler_catalog_for_reactive_locale_and_fallback() {
    use xrack_runtime::{Component, ComponentExt, LocaleContext};

    let directory = std::env::var_os("TEST_TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!(
            "xrack-interpreter-localization-{}",
            std::process::id()
        ));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("app.xr");
    std::fs::write(
        directory.join("catalog.toml"),
        "default = 'en-US'\n[locales]\nen-US = 'en.ftl'\nzh-CN = 'zh.ftl'",
    )
    .unwrap();
    std::fs::write(
        directory.join("en.ftl"),
        "count = Count { $n }\nsubtitle = Shared fallback",
    )
    .unwrap();
    std::fs::write(directory.join("zh.ftl"), "count = 计数 { $n }").unwrap();
    let source = r#"
            translations "catalog.toml";
            component Caption inherits Label { text <- @tr("subtitle"); }
            export component App inherits Window {
                in-out property <int> count: 4;
                title <- @tr("count", n: root.count);
                Caption {}
            }
        "#;
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let (reply, _) = host
        .load(file.to_str().unwrap(), source, BTreeMap::new(), None)
        .unwrap();
    assert!(reply.inputs.iter().any(|input| input.ends_with("zh.ftl")));
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let ui = &host.active.as_ref().unwrap().instance;
    let locale = LocaleContext::default();
    ui.set_locale_context(locale.clone());
    let scene = ui.try_render().unwrap();
    assert!(scene.text("title").unwrap().starts_with("Count"));
    locale.set_locale("zh-CN").unwrap();
    assert!(ui.scene_dirty());
    let scene = ui.try_render().unwrap();
    assert!(scene.text("title").unwrap().starts_with("计数"));
    assert_eq!(scene.children[0].text("text"), Some("Shared fallback"));
    ui.set("count", xrack_interpreter::HostValue::Int(9))
        .unwrap();
    assert!(
        ui.try_render()
            .unwrap()
            .text("title")
            .unwrap()
            .contains('9')
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn failed_reload_keeps_previous_instance_and_pending_is_explicitly_activated() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let source = |count| {
        format!("export component App inherits Window {{ in-out property <int> count: {count}; }}")
    };
    host.load("preview.xr", &source(1), BTreeMap::new(), None)
        .unwrap();
    assert!(host.active.is_none());
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let value = |host: &Host| host.active.as_ref().unwrap().instance.get("count").unwrap();
    assert_eq!(value(&host), xrack_interpreter::HostValue::Int(1));

    host.load("preview.xr", &source(2), BTreeMap::new(), None)
        .unwrap();
    assert_eq!(value(&host), xrack_interpreter::HostValue::Int(1));
    assert!(
        host.load(
            "preview.xr",
            "export component App {",
            BTreeMap::new(),
            None
        )
        .is_err()
    );
    assert!(
        host.request(Request::Activate {
            scene_selection: None
        })
        .is_err()
    );
    assert_eq!(value(&host), xrack_interpreter::HostValue::Int(1));
    host.load("preview.xr", &source(3), BTreeMap::new(), None)
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    assert_eq!(value(&host), xrack_interpreter::HostValue::Int(3));
}

#[test]
fn startup_rejection_keeps_the_active_preview() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let source = |value, ready| {
        format!(
            "export component Stage inherits Window {{
                    out property <int> cells: 0;
                    callback initialize() -> bool => {{ root.cells = {value}; {ready} }}
                }}"
        )
    };
    let load = |host: &mut Host, value, ready| {
        host.load_with_mode(
            "stage-preview.xr",
            &source(value, ready),
            BTreeMap::new(),
            None,
            LoadMode::Startup("initialize"),
        )
    };
    load(&mut host, 48, true).unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let cells = |host: &Host| host.active.as_ref().unwrap().instance.get("cells").unwrap();
    assert_eq!(cells(&host), Value::Int(48));

    assert!(load(&mut host, 0, false).is_err());
    assert!(host.pending.is_none());
    assert_eq!(cells(&host), Value::Int(48));

    load(&mut host, 35, true).unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    assert_eq!(cells(&host), Value::Int(35));
}

#[test]
fn inspected_schedule_follows_activated_source_only() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let source = r#"export component Main inherits Window {
            in property <length> shift: 0px;
            in property <string> caption: "ready";
            width <- 200px + root.shift;
            Rectangle { Text { text <- root.caption; } }
        }"#;
    let load = |host: &mut Host, text: &str| {
        host.load("branches.xr", text, BTreeMap::new(), None)
            .unwrap()
    };
    let activate = |host: &mut Host| {
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap()
    };
    load(&mut host, source);
    activate(&mut host);
    let branch = |host: &Host| {
        let active = host.active.as_ref().unwrap();
        let root = active.instance.try_render().unwrap();
        let plan = root.children[0].render_plan().unwrap();
        active.schedule[&plan.declarations().start].inputs.clone()
    };
    assert_eq!(branch(&host), ["caption"]);
    load(&mut host, &source.replace("caption", "message"));
    assert_eq!(branch(&host), ["caption"]);
    activate(&mut host);
    assert_eq!(branch(&host), ["message"]);
}

#[test]
fn incremental_preview_observes_unsaved_imports_and_recovers_from_errors() {
    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let root = std::env::temp_dir().canonicalize().unwrap();
    let main = root.join("main.xr");
    let child = root.join("child.xr");
    let text = r#"import { Child } from "child.xr";
            export component Main inherits Window {
                in-out property <int> offset: 0;
                out property <int> result <- view.number + root.offset;
                view := Child {}
            }"#;
    let reload = |host: &mut Host, source: &str| {
        host.load(
            main.to_str().unwrap(),
            text,
            BTreeMap::from([(child.clone(), source.to_owned())]),
            Some("Main".into()),
        )?;
        host.request(Request::Activate {
            scene_selection: None,
        })
    };
    let active = |host: &Host| host.active.as_ref().unwrap().instance.clone();
    let version = r#"export component Child inherits Rectangle { out property <int> number: 1; }"#;
    reload(&mut host, version).unwrap();
    active(&host).set("offset", Value::Int(10)).unwrap();
    assert_eq!(active(&host).get("result").unwrap(), Value::Int(11));
    assert!(reload(&mut host, "export component Child {").is_err());
    assert!(host.pending.is_none());
    assert_eq!(active(&host).get("result").unwrap(), Value::Int(11));
    reload(&mut host, &version.replace(": 1;", ": 2;")).unwrap();
    assert_eq!(active(&host).get("result").unwrap(), Value::Int(12));
    reload(&mut host, version).unwrap();
    assert_eq!(active(&host).get("result").unwrap(), Value::Int(11));
}

#[test]
fn preview_reload_keeps_written_state_for_the_same_file_and_component() {
    use xrack_runtime::Value;

    let mut host = Host {
        check: true,
        ..Host::default()
    };
    let before = r#"
            export component Main inherits Window {
                in-out property <float> yaw: 24;
                in-out property <int> marker: 1;
                out property <color> lamp: #ff0000;
            }
        "#;
    let after = r#"
            export component Main inherits Window {
                in-out property <float> yaw: 24;
                in-out property <string> marker: "new type";
                out property <color> lamp: #00ff00;
            }
        "#;
    let active = |host: &Host| host.active.as_ref().unwrap().instance.clone();
    host.load("puzzle.xr", before, BTreeMap::new(), None)
        .unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    active(&host).set("yaw", Value::Float(65.0)).unwrap();
    active(&host).set("marker", Value::Int(8)).unwrap();

    host.load("puzzle.xr", after, BTreeMap::new(), None)
        .unwrap();
    assert_eq!(active(&host).get("marker").unwrap(), Value::Int(8));
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    let edited = active(&host);
    assert_eq!(edited.get("yaw").unwrap(), Value::Float(65.0));
    assert_eq!(
        edited.get("marker").unwrap(),
        Value::String("new type".into())
    );
    assert_eq!(
        edited.get("lamp").unwrap(),
        Value::Color(xrack_runtime::Color(0x00ff00ff))
    );

    host.load("other.xr", after, BTreeMap::new(), None).unwrap();
    host.request(Request::Activate {
        scene_selection: None,
    })
    .unwrap();
    assert_eq!(active(&host).get("yaw").unwrap(), Value::Float(24.0));
}
