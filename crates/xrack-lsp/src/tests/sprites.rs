use super::*;

#[test]
fn sprite_playback_values_complete_in_emitter_records() {
    let source = r#"struct Emitter {
            position: point3d, size: float, lifetime: float, color: color, sprite-playback: string,
        }
        component App inherits Window {
            property <[Emitter]> emitters <- [
                Emitter {
                    position: Point3D.new(0, 0, 0), size: 1, color: #fff, lifetime: 2,
                    sprite-playback: "ping-|",
                },
            ];
            SceneView3D { particle-emitters <- root.emitters; }
        }"#;
    let items = complete_at(source);
    assert!(items.iter().any(|item| item["label"] == "ping-pong"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "ping-pong-reverse")
    );
}

#[test]
fn sprite_offsets_complete_and_require_local_size_fractions() {
    for field in ["sprite-offset-x", "sprite-offset-y"] {
        let source = format!(
            r#"struct Emitter {{ {field}: float }}
        component App inherits Window {{ property <Emitter> row: Emitter {{ sprite-off| }}; }}"#
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == field && item["detail"] == "float")
        );
    }
    let invalid = r#"struct Emitter {
        position: point3d, color: color, size: float, lifetime: float, sprite-offset-x: length,
    }
    component App inherits Window {
        property <[Emitter]> rows: [];
        SceneView3D { particle-emitters: root.rows; }
    }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("sprite-offset-x") && message.contains("float"))
    }));
}

#[test]
fn sprite_atlas_completes_its_frame_properties() {
    for (source, label, detail) in [
        (
            "component App inherits Window { ship := Spri|",
            "Sprite2D",
            None,
        ),
        (
            "component App inherits Window { Sprite2D { frame-co|",
            "frame-columns",
            Some("int"),
        ),
        (
            "component App inherits Window { Sprite2D { flip-|",
            "flip-x",
            Some("bool"),
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == label
                && detail.is_none_or(|detail| item["detail"] == detail)),
            "{items:?}"
        );
    }
    let source = r#"export component App inherits Window {
        in-out property <int> frame: 0;
        ship := Sprite2D {
            width: 32px; height: 32px;
            frame-columns: 2; frame-rows: 1;
            frame-spacing-x: 1;
            frame-index <- root.frame;
            flip-x: true;
        }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for malformed in [
        source.replace("frame-columns: 2", "frame-columns: true"),
        source.replace("frame-spacing-x: 1", "frame-spacing-x: 1px"),
        source.replace("Sprite2D", "Image"),
    ] {
        assert!(
            !analysis::analyze(URI, &malformed, None)
                .diagnostics
                .is_empty(),
            "{malformed}"
        );
    }
}
