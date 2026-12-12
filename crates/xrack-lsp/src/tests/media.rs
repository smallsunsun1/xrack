use super::*;

#[test]
fn media_player_completion_and_seek_signature() {
    let receiver = "component App inherits Window { movie := MediaPlayer {} Button { clicked => { movie.| } } }";
    let items = complete_at(receiver);
    for expected in [
        "seek",
        "pause",
        "play",
        "stop",
        "duration",
        "position",
        "ready",
        "status",
        "seekable",
        "live",
        "seek-start",
        "seek-end",
        "at-live-edge",
        "go-live",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}: {items:?}"
        );
    }
    let binding = complete_at("component App inherits Window { MediaPlayer { | } }");
    assert!(binding.iter().any(|item| item["label"] == "volume"));
    assert!(
        binding
            .iter()
            .any(|item| item["label"] == "network-bandwidth")
    );
    assert!(!binding.iter().any(|item| item["label"] == "duration"));
    assert!(!binding.iter().any(|item| item["label"] == "seek-start"));
    let line =
        "component App inherits Window { movie := MediaPlayer {} Button { clicked => { movie.seek(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "seek(position: float)");
    let line = line.replace("movie.seek(", "movie.go-live(");
    let signature = completion::signature_help(&line, (0, line.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "go-live()");
}

#[test]
fn sound_effect_completes_its_bindings_and_playback_signatures() {
    let root = complete_at("component App inherits Window { chime := Sou| }");
    assert!(root.iter().any(|item| item["label"] == "SoundEffect"));
    for invalid in [
        "component App inherits Sou|",
        "component App inherits Window { Sou| }",
        "component App inherits Window { VerticalLayout { chime := Sou| } }",
        "component App inherits Window { if true: chime := Sou| }",
    ] {
        assert!(
            !complete_at(invalid)
                .iter()
                .any(|item| item["label"] == "SoundEffect")
        );
    }
    let bindings = complete_at("component App inherits Window { chime := SoundEffect { | } }");
    for expected in [
        "source",
        "volume",
        "muted",
        "loops",
        "spatial",
        "spatial-mode",
        "position-2d",
        "listener-position-2d",
        "listener-right-2d",
        "emitter-forward-2d",
        "reference-distance-2d",
        "distance-cutoff-2d",
        "position",
        "listener-position",
        "listener-right",
        "emitter-forward",
        "reference-distance",
        "distance-cutoff",
        "distance-model",
        "manual-attenuation",
        "directivity",
        "directivity-order",
        "occlusion-attenuation",
        "low-pass-cutoff",
    ] {
        assert!(
            bindings.iter().any(|item| item["label"] == expected),
            "{expected}: {bindings:?}"
        );
    }
    for unavailable in [
        "ready",
        "status",
        "loops-remaining",
        "width",
        "autoplay",
        "Button",
    ] {
        assert!(!bindings.iter().any(|item| item["label"] == unavailable));
    }
    let modes = complete_at(
        r#"component App inherits Window { chime := SoundEffect { spatial-mode: "2|" } }"#,
    );
    assert!(modes.iter().any(|item| item["label"] == "2d"), "{modes:?}");
    let source = "component App inherits Window { chime := SoundEffect { listener-position-2d: Point3D.new(0, 0, 0); } }";
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("point2d"))
        }),
        "{diagnostics:?}"
    );
    let models = complete_at(
        r#"component App inherits Window { chime := SoundEffect { distance-model: "li|" } }"#,
    );
    assert!(
        models.iter().any(|item| item["label"] == "linear"),
        "{models:?}"
    );
    let source = "component App inherits Window { chime := SoundEffect { spatial: true; listener-position: 1; } }";
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("point3d"))
        }),
        "{diagnostics:?}"
    );
    let source =
        r#"component App inherits Window { chime := SoundEffect { low-pass-cutoff: "muffled"; } }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("float"))
        }),
        "{diagnostics:?}"
    );
    let items = complete_at(
        "component App inherits Window { chime := SoundEffect {} button := Button { clicked => { chime.| } } }",
    );
    for expected in [
        "play",
        "stop",
        "ready",
        "playing",
        "status",
        "error",
        "loops-remaining",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}: {items:?}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "seek"));
    let line = "component App inherits Window { chime := SoundEffect {} button := Button { clicked => { chime.play(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "play()");
    let line = line.replace("chime.play(", "chime.stop(");
    let signature = completion::signature_help(&line, (0, line.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "stop()");
}
