use super::*;
use serde_json::json;

#[cfg(feature = "bazel_ui")]
mod parity;

fn fixture(sequence: i64) -> Frame {
    let mut tasks = vec![
        json!({"id":92,"label":"Shadow","order":"PacketGroup","queue":"Primary","pipe":"Raster"}),
        json!({"id":7,"label":"Evaluate","order":"Movable","queue":"Compute","pipe":"Compute",
            "uses":[{"resource":18,"access":"Write","start":0,"end":1}]}),
        json!({"id":24,"label":"Soften","order":"EncoderBoundary","queue":"Primary","pipe":"Compute",
            "dependencies":[7,92],"causes":[{"cause":"RAW","resource":18,"source":7}],
            "waits":[7],"uses":[{"resource":18,"access":"Read","start":0,"end":1}]}),
    ];
    tasks.extend((300..310).map(|id| json!({"id":id,"label":"Light","queue":"Primary"})));
    if sequence % 2 == 0 {
        tasks.insert(0, json!({"id":100,"label":"Upload"}));
    }
    Frame::from_report(
        sequence,
        json!({
            "graphs":[
                {"scope":"planned submission","phase":"planned","plan":{"plan_key":"proposal","tasks":[]}},
                {"scope":"worker/submission","phase":"submitted","plan":{"plan_key":"actual",
                    "tasks":tasks,"metrics":{"aliases":1},
                    "resources":[
                        {"id":18,"label":"AO","first":1,"last":2,"slot":3,"bytes":512,"residency":"Transient"},
                        {"id":1,"label":"Bloom","first":3,"last":5,"slot":3,"bytes":512,"residency":"Transient"},
                        {"id":9,"label":"Lighting","first":6,"last":7,"slot":4,"bytes":256,"residency":"Transient"},
                    {"id":16,"label":"Last","first":0,"last":tasks.len(),"exported":true,"slot":null,"bytes":12,"residency":"History"}
                    ]}}
            ],
            "events":[
                {"type":"scene_submission","submitted_key":"actual","plan_key":"proposal"},
                {"type":"scene_queue","plan_key":"unrelated","tasks":[24],"reason":"wrong scope"},
                {"type":"scene_queue","plan_key":"proposal","tasks":[24],"reason":"branch limit"},
                {"type":"scene_queue","plan_key":"proposal","compute":[7],"preferred":"Serial"},
                {"type":"scene_memory","plan_key":"proposal","memory":{"total_bytes":2048,"transfer_bytes":640}},
                {"type":"heap","plan_key":"actual","backend":"Vulkan","total":1024,
                    "slots":[{"heap":2,"offset":0,"slot":3}],"switches":[{"from":3,"to":4}]}
            ]
        }),
    )
}

#[test]
fn trace_waits_storage_and_queue_decisions_across_projection() {
    let mut ui = Inspector {
        open: true,
        ..Default::default()
    };
    ui.push(fixture(1));
    let report = ui.model();
    assert_eq!(report.phase, "submitted");
    assert_eq!(report.name, "Shadow");
    assert_eq!(report.order, "PacketGroup");
    assert_eq!(report.memory, "2.0 KiB");
    assert_eq!(report.transfer, "640 B");
    assert_eq!(report.native, "1.0 KiB");
    assert_eq!((report.waits, report.aliases), (1, 1));
    assert!(ui.action("rdg-pick", 24));
    let report = ui.model();
    assert_eq!(report.reason, "branch limit");
    let links = report.links.snapshot();
    assert_eq!(links.len(), 3);
    assert_eq!(links[0].relation, "Wait");
    assert!(links[0].detail.contains("RAW AO"));
    assert_eq!(links[1].relation, "Dependency");
    assert!(ui.action("rdg-task", links[0].key as usize));
    assert_eq!(ui.model().policy, "Serial");
    assert_eq!(ui.model().placement, "Compute");
    assert!(ui.action("rdg-resource", links[2].key as usize));
    let report = ui.model();
    assert_eq!((report.first, report.last, report.slot), (2, 3, 3));
    assert!((report.rows.snapshot()[0].span - 2. / 13.).abs() < 1e-6);
    assert_eq!(
        report
            .links
            .snapshot()
            .iter()
            .map(|v| v.relation.as_str())
            .collect::<Vec<_>>(),
        ["Reuse", "Handoff", "Write", "Read"]
    );
    assert!(ui.action("rdg-resource", 16));
    assert_eq!(ui.model().placement, "History");
    assert_eq!(ui.model().slot, -1);
    assert_eq!((ui.model().first, ui.model().last), (1, 13));
    assert_eq!(ui.model().rows.snapshot()[3].span, 1.);
    assert!(!ui.action("rdg-pick", 999));
}

#[test]
fn live_follow_preserves_duplicate_selection_and_drops_old_frames() {
    let mut ui = Inspector::default();
    assert!(!ui.action("rdg-poll", 0));
    assert!(ui.action("rdg-capture", 0));
    assert!(!ui.action("rdg-capture", 0));
    assert!(ui.action("rdg-live", 0));
    assert!(ui.model().pending);
    ui.push(fixture(1));
    assert!(ui.action("rdg-down", 0));
    assert_eq!(ui.model().page, 2);
    assert!(ui.action("rdg-pick", 309));
    for i in 2..=10 {
        ui.push(fixture(i));
        assert!(
            ui.model()
                .rows
                .snapshot()
                .iter()
                .any(|r| r.key == 309 && r.chosen)
        );
    }
    assert_eq!(ui.frames.len(), HISTORY);
    assert!(ui.action("rdg-older", 0));
    let report = ui.model();
    assert_eq!(report.frame, 9);
    assert!(report.newer && report.older && !report.live && !report.pending);
    assert!(ui.action("rdg-newer", 0));
    assert!(ui.action("rdg-next", 0));
    assert_eq!(ui.model().phase, "planned");
    assert_eq!(ui.model().pages, 0);
    assert!(ui.action("rdg-prev", 0));
    ui.push(Frame::from_report(11, json!({"graphs":[],"events":[]})));
    assert_eq!(ui.model().graphs, 0);
    assert!(!ui.action("rdg-task", 0));
    assert!(ui.action("rdg-capture", 0));
    ui.pending.as_mut().unwrap().0 -= TIMEOUT;
    assert!(ui.action("rdg-poll", 0));
    assert!(ui.model().timeout && !ui.model().pending);
}
