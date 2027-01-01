//! Exercise both the captured primary material and the sparse ray records.
use std::error::Error;
use xrack_runtime::{Color, Length, Node, RecordList, RecordValue, Value, scene3d::record_objects};

// Each material test starts its own child process. Load the verified CI
// driver there before DXGI can select the runner's inbox WARP instead.
fn material_instance() -> Result<wgpu::Instance, Box<dyn Error>> {
    #[cfg(windows)]
    if let Some(path) = option_env!("XRACK_TEST_WARP_DLL") {
        crate::scene3d::windows_test::load_warp(path)?;
    }
    Ok(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
    ))
}

fn sphere(coat: f64, roughness: f64, yaw: f64, transmission: f64, map: &str) -> Node {
    use xrack_runtime::scene3d::{MeshImage, TextureAsset3D};
    let flat = map.starts_with("plane-");
    let film = map.starts_with("film");
    let cloth = map.starts_with("cloth") || map == "film-stack";
    let mip = map.starts_with("mip-");
    let profile = map.starts_with("profile-");
    let mirror = map.starts_with("cloth-mirror") || map == "film-mirror" || mip || profile;
    let brushed = map.starts_with("brush") || matches!(map, "cloth-stack" | "film-stack");
    let mut fields = vec![
        ("base-color", Value::Color(Color(0x294e58ff))),
        ("metalness", Value::Float(if brushed { 0.85 } else { 0.1 })),
        ("roughness", Value::Float(if brushed { 0.36 } else { 0.85 })),
        ("transmission", Value::Float(transmission)),
        ("clearcoat", Value::Float(coat)),
        ("clearcoat-roughness", Value::Float(roughness)),
    ];
    if profile {
        let vertical = if map == "profile-hair-x" { 0. } else { 1. };
        let strand = xrack_runtime::Vector3D::new(1. - vertical, vertical, 0.);
        fields = vec![
            ("base-color", Value::Color(Color(0xbc8574ff))),
            ("roughness", Value::Float(0.34)),
            (
                "metalness",
                Value::Float(if map.contains("metal") { 1. } else { 0. }),
            ),
            (
                "subsurface",
                Value::Float(if map.ends_with("skin") { 1. } else { 0. }),
            ),
            ("subsurface-radius", Value::Float(2.0)),
            (
                "hair-strength",
                Value::Float(if map.contains("hair") { 0.95 } else { 0. }),
            ),
            ("hair-tangent", Value::Vector3D(strand)),
        ];
    } else if mip {
        fields.push(("emissive-color", Value::Color(Color(0xffffffff))));
        fields.push(("emissive-map", Value::String("coat-map".into())));
    } else if brushed {
        let strength = if map == "brush-off" { 0. } else { 0.87 };
        let degrees = if map == "brush-y" { 90. } else { 0. };
        fields.push(("anisotropy-strength", Value::Float(strength)));
        fields.push(("anisotropy-rotation", Value::Float(degrees)));
        if matches!(map, "brush-black" | "brush-green" | "brush-red") {
            fields.push(("anisotropy-map", Value::String("coat-map".into())));
        }
    } else if flat {
        fields.push(("normal-map", Value::String("coat-map".into())));
    } else if !map.is_empty() && !cloth && !film {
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
    if cloth && !map.ends_with("-off") {
        let tint = match map {
            "cloth-blue" => 0x0000ffff,
            "cloth-black" | "cloth-map" | "cloth-mirror-map" => 0xffffffff,
            _ => 0xff0000ff,
        };
        fields.push(("sheen-color", Value::Color(Color(tint))));
        fields.push(("sheen-roughness", Value::Float(roughness)));
        if matches!(map, "cloth-black" | "cloth-map" | "cloth-mirror-map") {
            fields.push(("sheen-color-map", Value::String("coat-map".into())));
        }
        if matches!(map, "cloth-alpha" | "cloth-green") {
            fields.push(("sheen-roughness-map", Value::String("coat-map".into())));
            if map == "cloth-green" {
                fields.push(("sheen-roughness-channel", Value::String("g".into())));
            }
        }
    }
    if film {
        fields.extend([
            ("iridescence-factor", Value::Float(1.)),
            (
                "iridescence-index-of-refraction",
                Value::Float(if map == "film-low-ior" { 1.2 } else { 2.1 }),
            ),
            ("iridescence-thickness-minimum", Value::Float(100.)),
            (
                "iridescence-thickness-maximum",
                Value::Float(if map == "film-thin" { 100. } else { 380. }),
            ),
        ]);
        if matches!(
            map,
            "film-black" | "film-green" | "film-blue" | "film-mirror"
        ) {
            fields.push(("iridescence-map", Value::String("coat-map".into())));
            fields.push((
                "iridescence-thickness-map",
                Value::String("coat-map".into()),
            ));
        }
        if map == "film-blue" {
            fields.push(("iridescence-thickness-channel", Value::String("b".into())));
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
    let objects = if flat {
        let sheet = object
            .clone()
            .with_overrides(vec![("mesh", Value::String("primitive:rectangle".into()))]);
        if map == "plane-blocked" {
            // A thin slab outside the measured area cuts the path to a
            // grazing front light. The receiver has a deliberately tilted normal.
            let wall = object.with_overrides(vec![
                ("id", Value::String("wall".into())),
                ("mesh", Value::String("primitive:box".into())),
                ("x", Value::Float(2.)),
                ("scale-x", Value::Float(0.02)),
                ("scale-y", Value::Float(12.)),
                ("scale-z", Value::Float(12.)),
                (
                    "material",
                    Value::Record(RecordValue::new(
                        "Finish",
                        [
                            ("base-color".into(), Value::Color(Color(0x000000ff))),
                            ("metalness".into(), Value::Float(1.)),
                        ]
                        .into(),
                    )),
                ),
            ]);
            vec![sheet, wall]
        } else {
            vec![sheet]
        }
    } else if mirror {
        // The camera looks along -Z from z=6. The test sphere behind it
        // is visible only to rays reflected from the box's front surface.
        let silver = RecordValue::new(
            "Finish",
            [
                ("base-color".into(), Value::Color(Color(0xffffffff))),
                ("metalness".into(), Value::Float(1.)),
                ("roughness".into(), Value::Float(0.05)),
            ]
            .into(),
        );
        let panel = object.clone().with_overrides(vec![
            ("id", Value::String("reflector".into())),
            ("mesh", Value::String("primitive:box".into())),
            ("material", Value::Record(silver)),
            ("scale-x", Value::Float(10.)),
            ("scale-y", Value::Float(7.)),
            ("scale-z", Value::Float(0.1)),
        ]);
        vec![panel, object.with_overrides(vec![("z", Value::Float(11.))])]
    } else {
        vec![object]
    };
    let model = record_objects(
        &RecordList::new("Object", objects),
        |_| None,
        |key| {
            if key != "coat-map" {
                return None;
            }
            if mip {
                // The sphere lies behind the camera. A red base and a blue
                // authored tail distinguish a ray hit from raster sampling.
                let red = [255, 0, 0, 255];
                let blue = [0, 0, 255, 255];
                let mut pixels = if map == "mip-blue" { blue } else { red }.repeat(256 * 256);
                let levels = if map == "mip-red" { 1 } else { 9 };
                for lod in 1..levels {
                    pixels.extend(blue.repeat((256 >> lod) * (256 >> lod)));
                }
                return MeshImage::from_rgba_levels([256, 256], levels, pixels)
                    .map(|image| TextureAsset3D::Image(image.into()));
            }
            let texel = match map {
                "cloth-black" => vec![0, 0, 0, 255],
                "cloth-map" | "cloth-mirror-map" => vec![255, 0, 0, 0],
                "cloth-alpha" | "cloth-green" => vec![0, 255, 0, 64],
                "film-green" | "film-blue" | "film-mirror" => vec![255, 0, 255, 255],
                "film-black" => vec![0, 255, 255, 255],
                key if key.starts_with("plane-") => vec![236, 128, 194, 255],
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
    view.write_inputs([
        ("width", xrack_runtime::PropertyValue::Length(Length(192.))),
        ("height", xrack_runtime::PropertyValue::Length(Length(128.))),
        ("ray-tracing", xrack_runtime::PropertyValue::Bool(true)),
        ("model", xrack_runtime::PropertyValue::SceneObjects(model)),
        ("light-yaw", xrack_runtime::PropertyValue::Float(yaw)),
        ("light-elevation", xrack_runtime::PropertyValue::Float(15.)),
        (
            "ambient-intensity",
            xrack_runtime::PropertyValue::Float(0.08),
        ),
        (
            "scene-background",
            xrack_runtime::PropertyValue::Color(Color(0x000000ff)),
        ),
    ]);
    if flat {
        view.write_input("ambient-intensity", 0.);
        view.write_input("light-elevation", 0.);
    }
    if mirror || flat {
        view.write_input("camera-yaw", 0.);
        view.write_input("camera-pitch", 0.);
        view.write_input("camera-distance", 6.);
    }
    root.push_child(view);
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
    let mut gpu = pollster::block_on(crate::Renderer::new(material_instance()?, None))?;
    let mut snap = |name: &str, amount, rough, yaw, glass| -> Result<Vec<u8>, Box<dyn Error>> {
        eprintln!("Material frame {name}");
        let before = gpu.scene_draw_stats().path_frames;
        let map = match name {
            "red" | "blue" | "tilt" | "polish" | "plane-front" | "plane-back" | "plane-blocked" => {
                name
            }
            tag if tag.starts_with("brush")
                || tag.starts_with("profile-")
                || tag.starts_with("cloth")
                || tag.starts_with("film")
                || tag.starts_with("mip-") =>
            {
                name
            }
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
    let high = snap("mip-red", 0., 0.65, 113., 0.)?;
    let filtered = snap("mip-chain", 0., 0.65, 113., 0.)?;
    let low = snap("mip-blue", 0., 0.65, 113., 0.)?;
    let signal = delta(&high, &low);
    let remaining = delta(&filtered, &low);
    eprintln!("Reflected mip pixels {signal}, high-frequency leftovers {remaining}");
    assert!(signal > 30 && remaining * 3 < signal);

    // Only the mirror is directly visible. There is no captured skin or
    // strand information for the sphere on the far side of the camera.
    let mut profile = |name| snap(name, 0., 0.34, 128., 0.);
    let plain = profile("profile-plain")?;
    let skin = profile("profile-skin")?;
    let vertical = profile("profile-hair-y")?;
    let horizontal = profile("profile-hair-x")?;
    let metal = profile("profile-metal")?;
    let masked = profile("profile-metal-skin")?;
    let changed = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(x, y)| (0..3).any(|i| x[i].abs_diff(y[i]) > 2))
            .count()
    };
    let tissue = changed(&plain, &skin);
    let glints = changed(&vertical, &horizontal);
    let unwanted = changed(&metal, &masked);
    eprintln!("Offscreen profiles tissue {tissue} strand rotation {glints} metal {unwanted}");
    assert!(tissue > 16 && glints > 16 && unwanted == 0);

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

    let base = snap("cloth-off", 0., 0.8, 88., 0.)?;
    let red = snap("cloth-red", 0., 0.8, 88., 0.)?;
    let blue = snap("cloth-blue", 0., 0.8, 88., 0.)?;
    let black = snap("cloth-black", 0., 0.8, 88., 0.)?;
    let mapped = snap("cloth-map", 0., 0.8, 88., 0.)?;
    let low = snap("cloth-low", 0., 0.8 * 64. / 255., 88., 0.)?;
    let alpha = snap("cloth-alpha", 0., 0.8, 88., 0.)?;
    let green = snap("cloth-green", 0., 0.8, 88., 0.)?;
    let stacked = snap("cloth-stack", 1., 0.35, 0., 0.)?;
    let behind = snap("cloth-mirror-off", 0., 0.8, 113., 0.)?;
    let reflected = snap("cloth-mirror-map", 0., 0.8, 113., 0.)?;
    let fabric = delta(&base, &red);
    let tint = delta(&blue, &red);
    let rough = delta(&red, &low);
    let layered = delta(&coated, &stacked);
    let indirect = delta(&reflected, &behind);
    let matches = [
        delta(&base, &black),
        delta(&mapped, &red),
        delta(&alpha, &low),
        delta(&green, &red),
    ];
    eprintln!(
        "Fabric pixels base {fabric}, tint {tint}, roughness {rough}, stack {layered}, mirror {indirect}, map errors {matches:?}"
    );
    assert!(fabric > 80 && tint > 80 && rough > 40 && layered > 10 && indirect > 12);
    assert!(matches.iter().all(|&different| different < 15));

    let thin = snap("film-thin", 0., 0.27, 25., 0.)?;
    let thick = snap("film-thick", 0., 0.27, 25., 0.)?;
    let index = snap("film-low-ior", 0., 0.27, 25., 0.)?;
    let off = snap("film-black", 0., 0.27, 25., 0.)?;
    let green = snap("film-green", 0., 0.27, 25., 0.)?;
    let blue = snap("film-blue", 0., 0.27, 25., 0.)?;
    let coated = snap("film-stack", 1., 0.35, 0., 0.)?;
    let transmitted = snap("film-glass", 0., 0.27, 25., 0.85)?;
    let indirect = snap("film-mirror", 0., 0.8, 113., 0.)?;
    // A thickness change can shift the green/blue interference bands
    // while barely touching red. Compare all channels and also require
    // an actual chromatic change, independent of an overall brightness shift.
    let delta = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(x, y)| (0..3).any(|c| x[c].abs_diff(y[c]) > 8))
            .count()
    };
    let hue = thin
        .chunks_exact(4)
        .zip(thick.chunks_exact(4))
        .filter(|(x, y)| {
            let chroma = |rgb: &[u8]| i16::from(rgb[2]) - i16::from(rgb[0]);
            chroma(x).abs_diff(chroma(y)) > 8
        })
        .count();
    assert!(hue > 30, "only {hue} pixels changed hue");
    let response = delta(&thin, &matte);
    let thickness = delta(&thin, &thick);
    let ior = delta(&index, &thick);
    let layer = delta(&coated, &stacked);
    let refraction = delta(&transmitted, &glass);
    let reflection = delta(&indirect, &behind);
    let channels = [
        delta(&off, &matte),
        delta(&thin, &green),
        delta(&thick, &blue),
    ];
    eprintln!(
        "Film pixels base {response}, thickness {thickness}, ior {ior}, stack {layer}, glass {refraction}, mirror {reflection}, channel errors {channels:?}"
    );
    assert!(
        response > 30
            && thickness > 30
            && ior > 30
            && layer > 20
            && refraction > 10
            && reflection > 5
    );
    assert!(channels.iter().all(|&error| error < 15));

    // A normal map must never allow light in from behind the receiver,
    // or let a distant light shine through a thin intervening wall.
    let front = snap("plane-front", 0., 0.55, 76., 0.)?;
    let back = snap("plane-back", 0., 0.55, 104., 0.)?;
    let wall = snap("plane-blocked", 0., 0.55, 76., 0.)?;
    let energy = |rgba: &[u8]| {
        (55..73)
            .map(|y| {
                rgba[(y * 192 + 87) * 4..(y * 192 + 105) * 4]
                    .chunks_exact(4)
                    .map(|pixel| u64::from(pixel[2]))
                    .sum::<u64>()
            })
            .sum::<u64>()
    };
    let light = energy(&front);
    let leak = energy(&back);
    let blocked = energy(&wall);
    eprintln!("Normal-mapped plane front {light}, back {leak}, occluded {blocked}");
    assert!(light > 3000 && leak * 10 < light && blocked * 10 < light);
    // A single missed primary hit at a shared edge exposes a bright
    // raster pixel. A regional sum alone would miss this defect.
    for image in [&back, &wall] {
        let peak = (55..73)
            .flat_map(|row| image[(row * 192 + 87) * 4..(row * 192 + 105) * 4].chunks_exact(4))
            .flat_map(|pixel| pixel[..3].iter().copied())
            .max()
            .unwrap();
        assert!(peak <= 1, "isolated light leak on receiver: {peak}");
    }

    Ok(())
}

// Thin foreground strips cover different MSAA subsamples across a flat wall.
// Each camera ray has exactly one opaque hit, so the material decision at
// the pixel center must agree with a single-sampled reference.
fn sampled_ribbons(samples: i64) -> Node {
    let rectangle = |id: usize, x, z, width, tint| {
        let material = RecordValue::new(
            "Finish",
            [
                ("base-color".into(), Value::Color(Color(tint))),
                ("unlit".into(), Value::Bool(true)),
            ]
            .into(),
        );
        RecordValue::new(
            "Object",
            [
                ("id".into(), Value::String(format!("ribbon-{id}").into())),
                ("mesh".into(), Value::String("primitive:rectangle".into())),
                ("x".into(), Value::Float(x)),
                ("y".into(), Value::Float(0.)),
                ("z".into(), Value::Float(z)),
                ("yaw".into(), Value::Float(0.)),
                ("pitch".into(), Value::Float(0.)),
                ("roll".into(), Value::Float(0.)),
                ("scale-x".into(), Value::Float(width)),
                ("scale-y".into(), Value::Float(8.)),
                ("scale-z".into(), Value::Float(1.)),
                ("color".into(), Value::Color(Color(0xffffffff))),
                ("material".into(), Value::Record(material)),
            ]
            .into(),
        )
    };
    let mut objects = vec![rectangle(0, 0., -1., 12., 0xe0e0e0ff)];
    for i in 0..24 {
        let x = (i as f64 - 11.5) * 0.193;
        objects.push(rectangle(i + 1, x, 0.5, 0.041, 0x161616ff));
    }
    front_view(objects, samples)
}

fn front_view(objects: Vec<RecordValue>, samples: i64) -> Node {
    let model = record_objects(&RecordList::new("Object", objects), |_| None, |_| None);
    let mut view = Node::new("SceneView3D", None);
    view.write_inputs([
        ("width", xrack_runtime::PropertyValue::Length(Length(192.))),
        ("height", xrack_runtime::PropertyValue::Length(Length(128.))),
        ("model", xrack_runtime::PropertyValue::SceneObjects(model)),
        ("ray-tracing", xrack_runtime::PropertyValue::Bool(true)),
        (
            "multisample-count",
            xrack_runtime::PropertyValue::Int(samples),
        ),
        ("camera-yaw", xrack_runtime::PropertyValue::Float(0.)),
        ("camera-pitch", xrack_runtime::PropertyValue::Float(0.)),
        ("camera-distance", xrack_runtime::PropertyValue::Float(6.)),
        (
            "camera-orthographic-height",
            xrack_runtime::PropertyValue::Float(4.),
        ),
        (
            "scene-background",
            xrack_runtime::PropertyValue::Color(Color(0x101010ff)),
        ),
    ]);
    let mut root = Node::new("Window", None);
    root.push_child(view);
    root
}

#[test]
fn path_material_depth_tracks_centers_between_msaa_samples() -> Result<(), Box<dyn Error>> {
    if std::env::var_os("XRACK_RIBBON_CHILD").is_none() {
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "path_material_depth_tracks_centers_between_msaa_samples",
                "--nocapture",
            ])
            .env("XRACK_RIBBON_CHILD", "1")
            .env("XRACK_RAY_TRACING", "compute")
            .env("XRACK_RT_MODE", "path")
            .env("XRACK_RT_STRIDE", "1")
            .env("XRACK_RT_GBUFFER", "1")
            .env("XRACK_RT_DEBUG", "off")
            .env("XRACK_PT_BOUNCES", "1")
            .env("XRACK_PT_DENOISE", "0")
            .env("XRACK_RT_TEMPORAL", "0")
            .env("XRACK_UPSCALER", "native")
            .status()?;
        assert!(result.success());
        return Ok(());
    }
    let device = pollster::block_on(crate::RenderDevice::request(material_instance()?, None))?;
    let capture = |count| -> Result<_, Box<dyn Error>> {
        eprintln!("Material depth requested samples={count}");
        let mut renderer = crate::Renderer::with_device(device.clone())?;
        let frame =
            renderer.snapshot(&sampled_ribbons(count), 192, 128, 1., &Default::default())?;
        let stats = renderer.scene_draw_stats();
        assert_eq!(stats.path_frames, 1);
        assert_eq!(stats.custom_effect_surface_passes, 1);
        Ok((frame.rgba, stats.last_sample_count))
    };
    let (reference, one) = capture(1)?;
    let (filtered, actual) = capture(4)?;
    assert_eq!(one, 1);
    if actual == 1 {
        eprintln!("Adapter exposes single-sample color and depth only");
        return Ok(());
    }
    let row = |pixels: &[u8]| {
        pixels[64 * 192 * 4..65 * 192 * 4]
            .chunks_exact(4)
            .map(|v| v[0])
            .collect::<Vec<_>>()
    };
    let band = row(&reference);
    let transitions = band.windows(2).filter(|v| v[0].abs_diff(v[1]) > 70).count();
    let maximum = reference
        .iter()
        .zip(&filtered)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or_default();
    eprintln!("Material depth samples={actual} transitions={transitions} max_delta={maximum}");
    assert!(transitions >= 32, "missing high contrast ribbons");
    assert!(maximum <= 1, "MSAA changed the material at a path hit");
    Ok(())
}

// Two flat parallel panes enclose either air or a second dielectric.
// The thickness hint stays fixed. A closed solid must use its traced
// distance and resume the outer absorption after leaving a clear core.
fn glass_slabs(width: f64, core: f64, tint: u32) -> Node {
    let slab = |id: &str, z, size, index, color, unlit| {
        let material = RecordValue::new(
            "Finish",
            [
                ("base-color".into(), Value::Color(Color(0xffffffff))),
                ("roughness".into(), Value::Float(0.02)),
                ("metalness".into(), Value::Float(0.)),
                ("index-of-refraction".into(), Value::Float(index)),
                (
                    "transmission".into(),
                    Value::Float(if unlit { 0. } else { 1. }),
                ),
                ("attenuation-color".into(), Value::Color(Color(color))),
                ("attenuation-distance".into(), Value::Float(1.)),
                ("thickness".into(), Value::Float(0.08)),
                ("unlit".into(), Value::Bool(unlit)),
            ]
            .into(),
        );
        RecordValue::new(
            "Object",
            [
                ("id".into(), Value::String(id.into())),
                ("mesh".into(), Value::String("primitive:box".into())),
                ("x".into(), Value::Float(0.)),
                ("y".into(), Value::Float(0.)),
                ("z".into(), Value::Float(z)),
                ("yaw".into(), Value::Float(0.)),
                ("pitch".into(), Value::Float(0.)),
                ("roll".into(), Value::Float(0.)),
                ("scale-x".into(), Value::Float(5.)),
                ("scale-y".into(), Value::Float(4.)),
                ("scale-z".into(), Value::Float(size)),
                ("color".into(), Value::Color(Color(0xffffffff))),
                ("material".into(), Value::Record(material)),
            ]
            .into(),
        )
    };
    let mut objects = vec![
        slab("lamp", -2., 0.2, 1., 0xffffffff, true),
        slab("outer", 0., width, 1.5, tint, false),
    ];
    if core > 0. {
        objects.push(slab("core", 0., core, 1.33, 0xffffffff, false));
    }
    let mut root = front_view(objects, 1);
    root.children_mut()[0].write_input("light-intensity", 0.);
    root.children_mut()[0].write_input("ambient-intensity", 0.);
    root
}

#[test]
fn glass_path_uses_closed_distance_and_restores_the_outer_volume() -> Result<(), Box<dyn Error>> {
    if std::env::var_os("XRACK_GLASS_CHILD").is_none() {
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "glass_path_uses_closed_distance_and_restores_the_outer_volume",
                "--nocapture",
            ])
            .env("XRACK_GLASS_CHILD", "1")
            .env("XRACK_RAY_TRACING", "compute")
            .env("XRACK_RT_MODE", "path")
            .env("XRACK_PT_BOUNCES", "6")
            .env("XRACK_PT_DENOISE", "0")
            .env("XRACK_RT_TEMPORAL", "0")
            .env("XRACK_RT_DEBUG", "off")
            .env("XRACK_UPSCALER", "off")
            .status()?;
        assert!(result.success());
        return Ok(());
    }
    let mut gpu = pollster::block_on(crate::Renderer::new(material_instance()?, None))?;
    let mut sample = |width, core, tint| -> Result<f64, Box<dyn Error>> {
        eprintln!("Glass frame width={width} core={core} tint={tint:#x}");
        let before = gpu.scene_draw_stats().path_frames;
        let image = gpu.snapshot(
            &glass_slabs(width, core, tint),
            192,
            128,
            1.,
            &Default::default(),
        )?;
        assert_eq!(gpu.scene_draw_stats().path_frames, before + 1);
        let mut red = 0u64;
        let mut green = 0u64;
        for row in image.rgba.chunks_exact(192 * 4).skip(36).take(56) {
            for pixel in row[56 * 4..136 * 4].chunks_exact(4) {
                red += u64::from(pixel[0]);
                green += u64::from(pixel[1]);
            }
        }
        assert!(
            green > 56 * 80 * 25,
            "back panel must be visible, green sum {green}"
        );
        Ok(red as f64 / green as f64)
    };
    let clear = sample(2., 0., 0xffffffff)?;
    let thin = sample(0.5, 0., 0x80ffffff)?;
    let solid = sample(2., 0., 0x80ffffff)?;
    let nested = sample(2., 1.5, 0x80ffffff)?;
    eprintln!("volume ratios clear={clear} thin={thin} solid={solid} nested={nested}");
    assert!((clear - 1.).abs() < 0.05);
    assert!(clear > thin + 0.04 && thin > solid + 0.10);
    assert!(nested > solid + 0.10 && (nested - thin).abs() < 0.08);
    Ok(())
}
