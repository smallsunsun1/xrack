use super::*;

#[test]
fn stage_grid_maps_source_cells_and_protects_anchors_and_markers() {
    let source = "S . G\n. . #\n[markers]\nspawn scout 1 1";
    let document = crate::stage::Document::new(4, source);
    let grid = document.grid();
    let layout = &grid["layout"];
    assert_eq!(grid["version"], 4);
    assert_eq!(layout["columns"], 3);
    assert_eq!(layout["rows"], 2);
    assert_eq!(layout["cells"][0]["paintable"], false);
    assert_eq!(layout["cells"][1]["paintable"], true);
    assert_eq!(layout["cells"][4]["markers"][0]["id"], "scout");
    assert_eq!(layout["cells"][4]["paintable"], false);
    assert_eq!(layout["cells"][5]["tile"], "#");
    assert_eq!(
        layout["cells"][5]["range"],
        json!({"start": {"line": 1, "character": 4}, "end": {"line": 1, "character": 5}})
    );
}

#[test]
fn stage_object_edits_preserve_comments_layers_and_unrelated_fields() {
    let source = "S . G\r\n. . #\r\n[markers]\r\n  spawn \t🧭\t1 1  \r\n// Keep this note\r\n[layer art above]\r\n. . .\r\n. . 0";
    let document = crate::stage::Document::new(9, source);
    let reply = document.edit_objects(&json!({"kind": "moveMarker", "marker": "🧭", "cell": 3}));
    let range = |line: usize, start: usize, end: usize| json!({"start": {"line": line, "character": start}, "end": {"line": line, "character": end}});
    assert_eq!(
        reply,
        json!({"version": 9, "edits": [
            {"range": range(3, 12, 13), "newText": "0"},
        ]})
    );
    let update = document.edit_objects(&json!({
        "kind": "updateMarker", "marker": "🧭", "markerKind": "pickup", "id": "battery", "tag": "spare",
    }));
    assert_eq!(
        update["edits"],
        json!([
            {"range": range(3, 2, 7), "newText": "pickup"},
            {"range": range(3, 9, 11), "newText": "battery"},
            {"range": range(3, 15, 15), "newText": " spare"},
        ])
    );
    let remove = document.edit_objects(&json!({"kind": "removeMarker", "marker": "🧭"}));
    assert_eq!(
        remove["edits"],
        json!([{"range": {
        "start": {"line": 3, "character": 0}, "end": {"line": 4, "character": 0},
    }, "newText": ""}])
    );
    let move_entry =
        document.edit_objects(&json!({"kind": "moveAnchor", "anchor": "S", "cell": 3}));
    assert_eq!(
        move_entry["edits"],
        json!([
            {"range": range(0, 0, 1), "newText": "."}, {"range": range(1, 0, 1), "newText": "S"},
        ])
    );
    for action in [
        json!({"kind": "moveAnchor", "anchor": "S", "cell": 2}),
        json!({"kind": "moveMarker", "marker": "🧭", "cell": 5}),
        json!({"kind": "addMarker", "markerKind": "trigger", "id": "🧭", "tag": "", "cell": 1}),
        json!({"kind": "addMarker", "markerKind": "trigger", "id": "ok", "tag": "bad\n[markers]", "cell": 1}),
    ] {
        let reply = document.edit_objects(&action);
        assert!(reply["message"].is_string() && reply["edits"].is_null());
    }
}

#[test]
fn stage_object_adds_marker_section_and_can_repair_turn_profile() {
    let source = "// xrack: turn-grid\nS . G\n. . .\n// Art stays below all roles.\n[layer art below]\n. . .\n. 0 0";
    let document = crate::stage::Document::new(3, source);
    assert_eq!(document.grid()["diagnosticCount"], 1);
    let reply = document.edit_objects(&json!({
        "kind": "addMarker", "cell": 3, "markerKind": "spawn", "id": "scout", "tag": "",
    }));
    assert_eq!(
        reply["edits"],
        json!([{
            "range": {"start": {"line": 2, "character": 5}, "end": {"line": 2, "character": 5}},
            "newText": "\n[markers]\nspawn scout 0 1"
        }])
    );
    let repaired = source.replace(". . .\n// Art", ". . .\n[markers]\nspawn scout 0 1\n// Art");
    let repaired = crate::stage::Document::new(4, &repaired);
    assert_eq!(repaired.grid()["diagnosticCount"], 0);
    assert_eq!(
        repaired.grid()["layout"]["cells"][3]["markers"][0]["id"],
        "scout"
    );
}

#[test]
fn stage_portals_complete_and_resolve_targets_and_follow_grid_renames() {
    let source = "S . . . G\n. . . . .\n[markers]\nportal west 1 0 east\nportal east 3 1 west\nwaypoint ember 2 1\nwaypoint excluded 1 0";
    let uri = "file:///portals.xrstage";
    let document = crate::stage::Document::new(5, source);
    assert_eq!(document.diagnostics(uri)["diagnostics"], json!([]));
    let choices = document.completion(&json!({"line": 3, "character": 17}));
    let labels: Vec<_> = choices["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(labels, ["east", "ember"]);
    assert_eq!(
        document.definition(uri, &json!({"line": 3, "character": 18})),
        json!({
            "uri": uri, "range": {"start": {"line": 4, "character": 7}, "end": {"line": 4, "character": 11}}
        })
    );
    let renamed = document.edit_objects(&json!({
        "kind": "updateMarker", "marker": "east", "markerKind": "portal", "id": "landing", "tag": "west",
    }));
    assert_eq!(
        renamed["edits"],
        json!([
            {"range": {"start": {"line": 4, "character": 7}, "end": {"line": 4, "character": 11}}, "newText": "landing"},
            {"range": {"start": {"line": 3, "character": 16}, "end": {"line": 3, "character": 20}}, "newText": "landing"},
        ])
    );
    let invalid = source.replace("west 1 0 east", "west 1 0 absent") + "\nportal overlap 3 1 west";
    let document = crate::stage::Document::new(6, &invalid);
    let report = document.diagnostics(uri);
    let codes: Vec<_> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|diagnostic| diagnostic["code"].as_str())
        .collect();
    assert_eq!(codes, ["portal-destination", "portal-cell"]);
    assert_eq!(document.grid()["layout"]["editable"], true);
    let turn = crate::stage::Document::new(7, &format!("// xrack: turn-grid\n{source}"));
    let report = turn.diagnostics(uri);
    assert_eq!(report["diagnostics"][0]["code"], "turn-portal");
    assert!(
        !turn.grid()["layout"]["markerKinds"]
            .as_array()
            .unwrap()
            .contains(&json!("portal"))
    );
}

#[test]
fn authored_stage_route_checks_locked_doors_and_one_way_forks() {
    let uri = "file:///route.xrstage";
    let floor = ". S . # . . # . . . G\n[markers]\nportal left 0 0 unlock\nportal right 2 0 passage\nwaypoint unlock 4 0\nswitch latch 4 0 gate\nwaypoint passage 7 0\ndoor gate 9 0\nwaypoint home 1 0";
    let blocked = crate::stage::Document::new(1, floor);
    assert_eq!(
        blocked.diagnostics(uri)["diagnostics"][0]["code"],
        "stage-door-route"
    );
    assert_eq!(blocked.grid()["layout"]["editable"], true);
    let solved = format!("{floor}\nportal return 5 0 home");
    let route = crate::stage::Document::new(2, &solved);
    assert_eq!(route.diagnostics(uri)["diagnostics"], json!([]));

    let gate = "S . . . G\n[markers]\ndoor gate 2 0\nswitch plate 3 0 gate";
    let blocked = crate::stage::Document::new(3, gate);
    assert_eq!(
        blocked.diagnostics(uri)["diagnostics"][0]["code"],
        "stage-door-route"
    );
    let repaired = gate.replace("plate 3 0", "plate 1 0");
    assert_eq!(
        crate::stage::Document::new(4, &repaired).diagnostics(uri)["diagnostics"],
        json!([])
    );
}

#[test]
fn stage_switch_references_complete_and_stay_linked_when_a_door_is_renamed() {
    let source = "S . . G\n[markers]\nswitch plate 1 0 gate\ndoor gate 2 0";
    let uri = "file:///gates.xrstage";
    let stage = crate::stage::Document::new(1, source);
    assert_eq!(stage.diagnostics(uri)["diagnostics"], json!([]));
    let position = json!({"line": 2, "character": "switch plate 1 0 ga".len()});
    assert_eq!(stage.completion(&position)["items"][0]["label"], "gate");
    assert_eq!(
        stage.definition(uri, &position)["range"]["start"],
        json!({"line": 3, "character": 5})
    );
    let rename = stage.edit_objects(&json!({
        "kind": "updateMarker", "marker": "gate", "markerKind": "door", "id": "hatch", "tag": "",
    }));
    let edits = rename["edits"].as_array().unwrap();
    assert_eq!(edits.len(), 2);
    assert!(edits.iter().all(|edit| edit["newText"] == "hatch"));
    assert_eq!(
        edits[1]["range"]["start"],
        json!({"line": 2, "character": 17})
    );
    let missing = source.replace("plate 1 0 gate", "plate 1 0 missing");
    let report = crate::stage::Document::new(2, &missing).diagnostics(uri);
    assert_eq!(report["diagnostics"][0]["code"], "switch-door");
    let on_entry = source.replace("gate 2 0", "gate 0 0");
    let report = crate::stage::Document::new(3, &on_entry).diagnostics(uri);
    assert_eq!(report["diagnostics"][0]["code"], "door-cell");
    let turn = crate::stage::Document::new(4, &format!("// xrack: turn-grid\n{source}"));
    assert_eq!(turn.diagnostics(uri)["diagnostics"][0]["code"], "turn-door");
}

#[test]
fn stage_checkpoint_completes_edits_and_checks_occupancy() {
    let uri = "file:///checkpoint.xrstage";
    let prefix = crate::stage::Document::new(1, "S . G\n[markers]\ncheck");
    let list = prefix.completion(&json!({"line": 2, "character": 5}));
    assert_eq!(list["items"][0]["label"], "checkpoint");
    let stage = crate::stage::Document::new(2, "S . G\n. . .\n[markers]\npickup power 1 0 battery");
    let edit = stage.edit_objects(&json!({
        "kind": "addMarker", "markerKind": "checkpoint", "cell": 1, "id": "dock", "tag": "relay",
    }));
    assert_eq!(edit["edits"][0]["newText"], "\ncheckpoint dock 1 0 relay");
    let source = "S . G\n. . .\n[markers]\ncheckpoint dock 1 0 relay\npickup power 1 0 battery";
    let stage = crate::stage::Document::new(3, source);
    assert_eq!(stage.diagnostics(uri)["diagnostics"], json!([]));
    assert_eq!(
        stage.grid()["layout"]["cells"][1]["markers"][0]["kind"],
        "checkpoint"
    );
    let duplicate = crate::stage::Document::new(4, &format!("{source}\ncheckpoint overlap 1 0"));
    assert_eq!(
        duplicate.diagnostics(uri)["diagnostics"][0]["code"],
        "checkpoint-cell"
    );
    assert_eq!(duplicate.grid()["layout"]["editable"], true);
    let turn = crate::stage::Document::new(5, &format!("// xrack: turn-grid\n{source}"));
    assert_eq!(
        turn.diagnostics(uri)["diagnostics"][0]["code"],
        "turn-checkpoint"
    );
    assert!(
        !turn.grid()["layout"]["markerKinds"]
            .as_array()
            .unwrap()
            .contains(&json!("checkpoint"))
    );
}

#[test]
fn stage_diagnostics_accept_directed_routes_through_disconnected_rooms() {
    let source = "S . # . . G\n[markers]\nportal door 1 0 landing\nwaypoint landing 3 0";
    let uri = "file:///crossing.xrstage";
    let good = crate::stage::Document::new(1, source);
    assert_eq!(good.diagnostics(uri)["diagnostics"], json!([]));
    let backwards = source.replace("S . # . . G", "G . # . . S");
    let bad = crate::stage::Document::new(2, &backwards);
    let report = bad.diagnostics(uri);
    assert_eq!(report["diagnostics"][0]["code"], "stage-route");
    assert_eq!(bad.grid()["layout"]["editable"], true);
}

#[test]
fn stage_documents_check_ranges_and_list_markers_and_layers() {
    let source = "S . . G\n. # . .\n[markers]\nspawn 🧭 -1 1\nwaypoint lookout 1 0\n[layer art below]\n. . . .\n. 1@8 . .";
    let document = crate::stage::Document::new(4, source);
    let report = document.diagnostics("file:///test.xrstage");
    assert_eq!(report["version"], 4);
    let diagnostics = report["diagnostics"].as_array().unwrap();
    let column = diagnostics
        .iter()
        .find(|item| item["code"] == "marker-column")
        .unwrap();
    assert_eq!(
        column["range"],
        json!({"start": {"line": 3, "character": 9}, "end": {"line": 3, "character": 11}})
    );
    assert!(diagnostics.iter().any(|item| item["code"] == "layer-frame"));
    let symbols = document.symbols();
    assert_eq!(symbols[0]["name"], "lookout");
    assert_eq!(symbols[1]["name"], "art");
    let generic = crate::stage::Document::new(1, "S . G\n[markers]\ntrigger gate 1 0");
    assert_eq!(
        generic.diagnostics("file:///generic.xrstage")["diagnostics"],
        json!([])
    );
}

#[test]
fn turn_stage_profile_validates_cost_and_switch_reachability_and_completes_tags() {
    let trapped = "// xrack: turn-grid\nS . . G\n# # . #\n. . . .\n[markers]\nspawn scout 0 2\ntrigger gate 2 1\ntrigger switch 1 2\nwaypoint slow 2 2 cost=0";
    let report = crate::stage::Document::new(2, trapped).diagnostics("file:///trap.xrstage");
    let diagnostics = report["diagnostics"].as_array().unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|item| item["code"] == "turn-switch-route"),
        "{report}"
    );
    assert!(
        diagnostics.iter().any(|item| item["code"] == "turn-cost"),
        "{report}"
    );

    let source = "// xrack: turn-grid\nS . . G\n// Floor below the signal.\n. . . .\n[markers]\nspawn scout 0 1\ntrigger gate 2 1\ntrigger switch 1 1\nwaypoint shallow 3 1 cost=2";
    let document = crate::stage::Document::new(3, source);
    assert_eq!(
        document.diagnostics("file:///ok.xrstage")["diagnostics"],
        json!([])
    );
    let reply = document.completion(&json!({"line": 8, "character": 22}));
    let items = reply["items"].as_array().unwrap();
    assert!(
        items.iter().any(|item| item["label"] == "cost=2"),
        "{reply}"
    );
    let reply = document.completion(&json!({"line": 5, "character": 8}));
    assert_eq!(reply["items"][0]["label"], "scout");
}
