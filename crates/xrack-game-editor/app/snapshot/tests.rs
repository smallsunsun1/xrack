use super::*;
use clap::Parser;
use xrack_game::map::WorldMap;

#[test]
fn sequence_limits_apply_before_render_or_publish() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let parse = |args: &[&str]| {
        let command = crate::Options::try_parse_from(
            [
                "studio",
                "snapshot",
                "--project",
                "world",
                "--output",
                "frames",
            ]
            .into_iter()
            .chain(args.iter().copied()),
        )
        .ok()?;
        let crate::Task::Snapshot(mut request) = command.task? else {
            return None;
        };
        request.output = dir.path().join(if request.frames.is_some() {
            "frames"
        } else {
            "frame.png"
        });
        request.last_tick().ok()
    };
    assert_eq!(parse(&["--frames", "36001"]), Some(36000));
    assert_eq!(
        parse(&["--frames", "3", "--stride", "2", "--audio"]),
        Some(6)
    );
    assert_eq!(
        parse(&["--frames", "3", "--stride", "10", "--ticks", "15"]),
        Some(35)
    );
    assert_eq!(
        parse(&["--view", "motion-regions", "--actor", "1"]),
        Some(0)
    );
    assert_eq!(parse(&["--view", "animation", "--actor", "3"]), Some(0));
    assert_eq!(parse(&["--view", "scene-files"]), Some(0));
    assert_eq!(
        parse(&["--view", "project-groups", "--actor", "2"]),
        Some(0)
    );
    assert!(parse(&["--view", "project-groups", "--ticks", "2"]).is_none());
    assert_eq!(
        parse(&["--view", "groups", "--actor", "2", "--ticks", "8"]),
        Some(8)
    );
    assert_eq!(
        parse(&["--view", "variables", "--actor", "1", "--ticks", "5"]),
        Some(5)
    );
    assert_eq!(
        parse(&[
            "--view",
            "motion-playback",
            "--motion-state",
            "2",
            "--ticks",
            "4"
        ]),
        Some(4)
    );
    assert_eq!(
        parse(&[
            "--view",
            "motion-transition",
            "--motion-state",
            "1",
            "--actor",
            "2"
        ]),
        Some(0)
    );
    assert!(parse(&["--view", "motion-transition", "--ticks", "1"]).is_none());
    assert!(parse(&["--view", "variables", "--motion-state", "4"]).is_none());
    assert!(parse(&["--view", "variables", "--frames", "2"]).is_none());
    for args in [
        &["--view", "scene-files", "--actor", "1"][..],
        &["--view", "motion-regions", "--frames", "3"],
        &["--frames", "0"][..],
        &["--stride", "2"],
        &["--audio"],
        &["--trace"],
        &["--frames", "3", "--audio", "--ticks", "0"],
        &["--frames", "3", "--stride", "36000"],
        &["--frames", "2", "--ticks", "36000"],
        &["--view", "scene", "--frames", "1"],
        &["--view", "replay", "--frames", "2"],
    ] {
        assert!(parse(args).is_none(), "{args:?}");
    }
    fs::create_dir(dir.path().join("frames"))?;
    assert!(parse(&["--frames", "2"]).is_none());
    Ok(())
}

#[test]
fn sequence_uses_real_intervening_ticks_and_failed_replays_publish_nothing()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("world");
    let profile = studio::GameProfile::new()?;
    profile.create_project(&root, "empty")?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let id = map.place("spawn", [17 * 16, 12 * 16])?;
    map.set_components(
        id,
        [
            ("TopDownController".to_owned(), Default::default()),
            ("InputActions".to_owned(), Default::default()),
        ]
        .into(),
    )?;
    let mut catalog = xrack_game::scenes::SceneCatalog::default();
    catalog.add("second")?;
    fs::write(
        root.join("scenes.json"),
        serde_json::to_vec_pretty(&catalog)?,
    )?;
    fs::write(root.join("second.xrscene"), map.to_scene()?)?;
    let input = dir.path().join("events.json");
    fs::write(
        &input,
        r#"[{"steps":6,"events":[{"type":"action","name":"right","down":true}]}]"#,
    )?;
    let replay = dir.path().join("input.xrreplay");
    studio::record_input_replay(&root, &replay, &input, 6, Some("second"), &profile)?;
    let out = dir.path().join("frames");
    let mut request = Options {
        project: root,
        output: out.clone(),
        view: View::Play,
        scene: None,
        actor: None,
        motion_state: None,
        collisions: false,
        ticks: None,
        audio: true,
        trace: true,
        profile: true,
        frames: Some(3),
        stride: 2,
        replay: Some(replay.clone()),
        scale: 1,
        locale: "en-US".into(),
    };
    request.capture(profile.clone())?;
    let read = |name: &str| fs::read(out.join(name));
    let manifest: serde_json::Value = serde_json::from_slice(&read("manifest.json")?)?;
    assert_eq!(manifest["scene"], "second");
    assert_eq!(manifest["first_tick"], 2);
    assert_eq!(manifest["last_tick"], 6);
    assert_eq!(manifest["audio"]["frames"], 5760);
    assert_eq!(manifest["trace"]["steps"], 6);
    assert_eq!(manifest["profile"]["frames"], 3);
    let samples = String::from_utf8(read("profile.jsonl")?)
        .unwrap()
        .lines()
        .map(serde_json::from_str::<serde_json::Value>)
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(samples.len(), 3);
    assert_eq!(samples[0]["tick"], 2);
    assert_eq!(samples[2]["tick"], 6);
    assert!(samples[1]["ecs_bytes"].as_u64().unwrap() > 0);
    assert!(samples[1]["upload_bytes"].is_u64());
    assert!(
        String::from_utf8(read("profile.html")?)
            .unwrap()
            .contains("frame-")
    );
    assert_eq!(read("audio.wav")?.len(), 44 + 5760 * 4);
    let rows = String::from_utf8(read("trace.jsonl")?)?
        .lines()
        .map(serde_json::from_str::<serde_json::Value>)
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0]["actors"][0]["input"]["pressed"][0], "right");
    assert_eq!(rows[5]["actors"][0]["input"]["held"][0], "right");
    assert_eq!(rows[2]["tick"], 3);
    assert_ne!(
        rows[0]["actors"][0]["position"],
        rows[2]["actors"][0]["position"]
    );
    assert_eq!(manifest["fixed_hz"], 50);
    assert_eq!(manifest["frames"], 3);
    let first = read("frame-000000.png")?;
    let last = read("frame-000002.png")?;
    assert_eq!(validate(&first)?, [1200, 740]);
    assert_ne!(first, last);
    assert!(request.capture(profile.clone()).is_err());
    request.output = dir.path().join("bad");
    request.ticks = Some(3);
    assert!(request.capture(profile.clone()).is_err());
    assert!(!request.output.exists());
    request.ticks = None;
    let mut tape: serde_json::Value = serde_json::from_slice(&fs::read(&replay)?)?;
    tape["checks"][2] = serde_json::Value::from(tape["checks"][2].as_u64().unwrap() ^ 1);
    fs::write(&replay, serde_json::to_vec(&tape)?)?;
    let error = request.capture(profile).unwrap_err();
    assert!(error.to_string().contains("frame 3"), "{error}");
    assert!(!request.output.exists());
    assert_eq!(read("frame-000000.png")?, first);
    assert!(fs::read_dir(dir.path())?.all(|e| {
        !e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".xrack-frames-")
    }));
    Ok(())
}

#[test]
fn offline_density_is_exact_and_does_not_raise_live_or_asset_limits()
-> Result<(), Box<dyn std::error::Error>> {
    assert!(validate_pixels([1, 1], &[0; 4]).is_err());
    assert!(validate_pixels([1, 1], &[0; 3]).is_err());
    assert!(validate_pixels([2, 1], &[255; 4]).is_err());
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("game");
    let profile = studio::GameProfile::new()?;
    profile.create_project(&root, "empty")?;
    let (ui, _scope, _) = studio::open_project_for_capture(&root, profile, false)?;
    let mut scene = PreviewScene::new(Box::new(ui));
    let mut gpu = renderer()?;
    let viewport = validate(scene.render_scaled(&mut gpu, 4.)?)?;
    assert!(u64::from(viewport[0]) * u64::from(viewport[1]) < 3840 * 2160 + 4096 * 2);
    assert_eq!(scene.logical_size(), [1200, 740]);
    assert!(scene.snapshot_at_scale(&mut gpu, 0).is_err());
    assert!(scene.snapshot_at_scale(&mut gpu, u8::MAX).is_err());
    let mut png = Vec::new();
    assert_eq!(
        export_frame(&mut scene, &mut gpu, 4, &mut png)?,
        [4800, 2960]
    );
    assert_eq!(u32::from_be_bytes(png[16..20].try_into()?), 4800);
    assert_eq!(u32::from_be_bytes(png[20..24].try_into()?), 2960);
    assert!(xrack_assets::decode_png(&png).is_err());
    assert_eq!(scene.logical_size(), [1200, 740]);
    assert_eq!(validate(scene.render_scaled(&mut gpu, 4.)?)?, viewport);
    Ok(())
}
