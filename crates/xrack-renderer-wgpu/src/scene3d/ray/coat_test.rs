//! Exercise both the captured primary material and the sparse ray records.
use std::error::Error;
use xrack_runtime::{Color, Length, Node, RecordList, RecordValue, Value, scene3d::record_objects};

fn sphere(coat: f64, roughness: f64, yaw: f64, transmission: f64, map: &str) -> Node {
    use xrack_runtime::scene3d::{MeshImage, TextureAsset3D};
    let brushed = map.starts_with("brush");
    let mut fields = vec![
        ("base-color", Value::Color(Color(0x294e58ff))),
        ("metalness", Value::Float(if brushed { 0.85 } else { 0.1 })),
        ("roughness", Value::Float(if brushed { 0.36 } else { 0.85 })),
        ("transmission", Value::Float(transmission)),
        ("clearcoat", Value::Float(coat)),
        ("clearcoat-roughness", Value::Float(roughness)),
    ];
    if brushed {
        let strength = if map == "brush-off" { 0. } else { 0.87 };
        let degrees = if map == "brush-y" { 90. } else { 0. };
        fields.push(("anisotropy-strength", Value::Float(strength)));
        fields.push(("anisotropy-rotation", Value::Float(degrees)));
        if matches!(map, "brush-black" | "brush-green" | "brush-red") {
            fields.push(("anisotropy-map", Value::String("coat-map".into())));
        }
    } else if !map.is_empty() {
        let role = match map {
            "tilt" => "clearcoat-normal-map",
            "polish" => "clearcoat-roughness-map",
            _ => "clearcoat-map",
        };
        fields.push((role, Value::String("coat-map".into())));
        if map == "blue" {
            fields.push(("clearcoat-channel", Value::String("b".into())));
        }
    }
    let material = RecordValue::new(
        "Finish",
        fields.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    );
    let object = RecordValue::new(
        "Object",
        [
            ("id", Value::String("sample".into())),
            ("mesh", Value::String("primitive:sphere".into())),
            ("x", Value::Float(0.)),
            ("y", Value::Float(0.)),
            ("z", Value::Float(0.)),
            ("yaw", Value::Float(0.)),
            ("pitch", Value::Float(0.)),
            ("roll", Value::Float(0.)),
            ("scale-x", Value::Float(3.)),
            ("scale-y", Value::Float(3.)),
            ("scale-z", Value::Float(3.)),
            ("color", Value::Color(Color(0xffffffff))),
            ("material", Value::Record(material)),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v))
        .collect(),
    );
    let model = record_objects(
        &RecordList::new("Object", vec![object]),
        |_| None,
        |key| {
            if key != "coat-map" {
                return None;
            }
            let texel = match map {
                "tilt" => vec![192, 128, 237, 255],
                "brush-black" => vec![128, 255, 0, 255],
                "brush-red" => vec![255, 128, 255, 255],
                "brush-green" => vec![128, 255, 255, 255],
                _ => vec![0, 102, 255, 255],
            };
            MeshImage::new([1, 1], texel).map(|image| TextureAsset3D::Image(image.into()))
        },
    );
    let mut root = Node::new("Window", None);
    let mut view = Node::new("SceneView3D", None);
    for (k, v) in [
        ("width", Value::Length(Length(192.))),
        ("height", Value::Length(Length(128.))),
        ("ray-tracing", Value::Bool(true)),
        ("model", Value::SceneObjects(model)),
        ("light-yaw", Value::Float(yaw)),
        ("light-elevation", Value::Float(15.)),
        ("ambient-intensity", Value::Float(0.08)),
        ("scene-background", Value::Color(Color(0x000000ff))),
    ] {
        view.properties.insert(k, v);
    }
    root.children.push(view);
    root
}

#[test]
fn clearcoat_changes_highlights_and_respects_material_edits() -> Result<(), Box<dyn Error>> {
    if std::env::var_os("XRACK_COAT_CHILD").is_none() {
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "clearcoat_changes_highlights_and_respects_material_edits",
                "--nocapture",
            ])
            .env("XRACK_COAT_CHILD", "1")
            .env("XRACK_RAY_TRACING", "compute")
            .env("XRACK_RT_MODE", "path")
            .env("XRACK_PT_BOUNCES", "2")
            .env("XRACK_PT_DENOISE", "0")
            .env("XRACK_RT_TEMPORAL", "0")
            .env("XRACK_RT_DEBUG", "off")
            .env("XRACK_UPSCALER", "off")
            .status()?;
        assert!(result.success());
        return Ok(());
    }
    let mut gpu = pollster::block_on(crate::Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut snap = |name: &str, amount, rough, yaw, glass| -> Result<Vec<u8>, Box<dyn Error>> {
        let before = gpu.scene_draw_stats().path_frames;
        let map = match name {
            "red" | "blue" | "tilt" | "polish" => name,
            tag if tag.starts_with("brush") => name,
            _ => "",
        };
        let image = gpu.snapshot(
            &sphere(amount, rough, yaw, glass, map),
            192,
            128,
            1.,
            &Default::default(),
        )?;
        assert_eq!(gpu.scene_draw_stats().path_frames, before + 1);
        if let Some(folder) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::PathBuf::from(folder).join(format!("coat-{name}.rgba")),
                &image.rgba,
            )?;
        }
        Ok(image.rgba)
    };
    let matte = snap("matte", 0., 0.27, 25., 0.)?;
    let sharp = snap("sharp", 1., 0.27, 25., 0.)?;
    let satin = snap("satin", 1., 0.68, 25., 0.)?;
    let reverse = snap("reverse", 1., 0.27, -35., 0.)?;
    let bare = snap("restored", 0., 0.27, 25., 0.)?;
    let glass = snap("glass", 0., 0.27, 25., 0.85)?;
    let sealed = snap("sealed", 1., 0.27, 25., 0.85)?;
    let masked = snap("red", 1., 0.27, 25., 0.)?;
    let blue = snap("blue", 1., 0.27, 25., 0.)?;
    let polished = snap("polish", 1., 0.68, 25., 0.)?;
    let tilted = snap("tilt", 1., 0.27, 25., 0.)?;
    let delta = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(x, y)| x[0].abs_diff(y[0]) > 8)
            .count()
    };
    let drift = delta(&matte, &bare);
    let highlight = delta(&matte, &sharp);
    let spread = delta(&sharp, &satin);
    let angle = delta(&sharp, &reverse);
    let over_glass = delta(&glass, &sealed);
    eprintln!(
        "Coat pixels matte/sharp {highlight}, roughness {spread}, rotation {angle}, glass {over_glass}, baseline {drift}"
    );
    assert!(highlight > drift + 15 && spread > 15 && angle > 15 && over_glass > 15);
    let off = delta(&masked, &matte);
    let on = delta(&blue, &sharp);
    let remapped = delta(&polished, &sharp);
    let normal = delta(&tilted, &sharp);
    eprintln!("Coat pixels masked {off}, swizzle {on}, polish {remapped}, tilted {normal}");
    assert!(off <= drift + 10 && on <= drift + 10 && normal > 30);
    assert!(remapped < spread / 2);

    // Direction changes shape, while a zero blue channel restores the
    // isotropic surface. Also exercise both extensions on a single section.
    let plain = snap("brush-off", 0., 0.35, 0., 0.)?;
    let x = snap("brush-x", 0., 0.35, 0., 0.)?;
    let y = snap("brush-y", 0., 0.35, 0., 0.)?;
    let red = snap("brush-red", 0., 0.35, 0., 0.)?;
    let green = snap("brush-green", 0., 0.35, 0., 0.)?;
    let black = snap("brush-black", 0., 0.35, 0., 0.)?;
    let coated = snap("brush-coat", 1., 0.35, 0., 0.)?;
    let direction = delta(&x, &y);
    let red_match = delta(&red, &x);
    let green_match = delta(&green, &y);
    let disabled = delta(&black, &plain);
    let layered = delta(&coated, &x);
    eprintln!(
        "Brushed pixels rotation {direction}, RG {red_match}/{green_match}, disabled {disabled}, coated {layered}"
    );
    assert!(direction > 100 && layered > 10);
    assert!(red_match + green_match < direction / 4);
    assert!(disabled < 15);

    Ok(())
}
