//! A 3×2 sheet with one texel per cell makes bleeding immediately visible.
use particle_grid_ui::ParticleGrid;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::{Image, ImageFormat, LoadedImage, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Clone, Copy)]
struct Frame {
    age: f64,
    mode: &'static str,
    tween: bool,
    ribbon: bool,
    weighted: bool,
    grid: [i64; 2],
    first: i64,
    frames: i64,
}

fn center(rgba: &[u8]) -> [u8; 3] {
    let i = 4 * (320 * 80 + 80);
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

#[test]
fn multirow_range_interpolation_and_wrapped_ribbons_keep_their_cells() -> TestResult {
    const FILE: &str = "examples/puzzle3d/particle_grid.xr";
    let fixture = xrack_compiler::prepare_preview(
        include_str!("particle_grid.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&fixture.module, FILE, None)?;
    let live = program.create("ParticleGrid")?;
    let mut scene = ParticleGrid::new();
    let mut png = Vec::new();
    xrack_assets::write_rgba_png(
        &mut png,
        [3, 2],
        &[
            255, 0, 0, 255, 255, 255, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 0, 255, 255,
            255, 255, 255, 255,
        ],
    )?;
    let image = Image::Loaded(LoadedImage::new(ImageFormat::Png, png, [3, 2]));
    scene.set_sheet(image.clone());
    live.set("sheet", Value::Image(image))?;
    let weak = scene.as_weak();
    let mut aot = PreviewScene::new(Box::new(scene));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(gpu.clone())?;
    let mut b = Renderer::with_device(gpu)?;
    let mut initial_uploads = None;
    let mut draw = |f: Frame| -> TestResult<Vec<u8>> {
        let mut scene = weak.upgrade().ok_or("detached UI")?;
        scene.set_age(f.age);
        scene.set_mode(f.mode.into());
        scene.set_tween(f.tween);
        scene.set_ribbon(f.ribbon);
        scene.set_weighted(f.weighted);
        scene.set_columns(f.grid[0]);
        scene.set_rows(f.grid[1]);
        scene.set_first(f.first);
        scene.set_frames(f.frames);
        for (key, val) in [
            ("age", Value::Float(f.age)),
            ("mode", Value::String(f.mode.into())),
            ("tween", f.tween.into()),
            ("ribbon", f.ribbon.into()),
            ("weighted", f.weighted.into()),
            ("columns", f.grid[0].into()),
            ("rows", f.grid[1].into()),
            ("first", f.first.into()),
            ("frames", f.frames.into()),
        ] {
            live.set(key, val)?;
        }
        let png = aot.render(&mut a)?;
        assert!(
            png == interpreted.render(&mut b)?,
            "interpreter differs at {f:?}"
        );
        let uploads = a.scene_draw_stats().particle_texture_uploads;
        assert!(uploads > 0);
        assert_eq!(uploads, b.scene_draw_stats().particle_texture_uploads);
        assert_eq!(
            uploads,
            *initial_uploads.get_or_insert(uploads),
            "re-upload at {f:?}"
        );
        let image = xrack_assets::decode_png(png)?;
        assert_eq!(image.rgba.len(), 320 * 160 * 4);
        for (row, line) in image.rgba.chunks_exact(320 * 4).enumerate() {
            let (record, node) = line.split_at(160 * 4);
            assert!(
                record == node,
                "record and scene node differ at row {row} in {f:?}"
            );
        }
        Ok(image.rgba.to_vec())
    };
    let base = Frame {
        age: 0.1,
        mode: "loop",
        tween: false,
        ribbon: false,
        weighted: false,
        grid: [3, 2],
        first: 2,
        frames: 3,
    };
    let green = [0, 255, 0];
    let blue = [0, 0, 255];
    let pink = [255, 0, 255];
    for (age, mode, expected) in [
        (0.1, "loop", green),
        (1.1, "loop", blue),
        (2.1, "loop", pink),
        (3.1, "loop", green),
        (0.1, "reverse", pink),
        (2.1, "reverse", green),
        (3.1, "once", pink),
        (2.4, "ping-pong", blue),
        (0.2, "ping-pong-reverse", pink),
    ] {
        let rgba = draw(Frame { age, mode, ..base })?;
        assert_eq!(center(&rgba), expected, "{age} {mode}");
        assert!(
            rgba.chunks_exact(4)
                .all(|p| p[..3] == expected || p[..3] == [0; 3]),
            "adjacent color at edge {age} {mode}"
        );
    }
    // An omitted physical column count preserves the original strip.
    let strip = Frame {
        first: 0,
        grid: [0, 1],
        ..base
    };
    assert!(
        draw(strip)?
            == draw(Frame {
                grid: [3, 1],
                ..strip
            })?
    );
    for weighted in [false, true] {
        let rgba = draw(Frame {
            age: 0.5,
            tween: true,
            weighted,
            ..base
        })?;
        let [r, g, b] = center(&rgba);
        assert!(
            r <= 1 && g.abs_diff(188) <= 2 && b.abs_diff(188) <= 2,
            "linear mix {r}/{g}/{b}"
        );
        // Last-to-first interpolation stays inside the three-frame subset.
        let wrap = draw(Frame {
            age: 2.5,
            tween: true,
            weighted,
            ..base
        })?;
        assert!(center(&wrap).iter().all(|value| value.abs_diff(188) <= 2));
        let trail = draw(Frame {
            age: 0.95,
            ribbon: true,
            weighted,
            ..base
        })?;
        let count = trail.chunks_exact(4).filter(|p| p[1] > 200).count();
        assert!(count > 300, "empty ribbon {count}");
        assert!(
            trail.chunks_exact(4).all(|p| p[0] < 2 && p[2] < 2),
            "ribbon crossed the end of a cell"
        );
    }
    assert_eq!(
        center(&draw(Frame {
            first: 3,
            frames: 1,
            ..base
        })?),
        blue
    );
    let wide = draw(Frame {
        grid: [1, 2],
        first: 0,
        frames: 2,
        ..base
    })?;
    let width = wide
        .chunks_exact(4)
        .skip(320 * 80)
        .take(160)
        .filter(|p| p[0] > 0 || p[1] > 0)
        .count();
    let height = wide
        .chunks_exact(4)
        .skip(80)
        .step_by(320)
        .filter(|p| p[0] > 0 || p[1] > 0)
        .count();
    assert!(
        width.abs_diff(3 * height) <= 3 && height > 10,
        "cell aspect {width}x{height}"
    );
    // As with invalid legacy strips, reject the texture and keep the white soft sprite.
    for f in [
        Frame { first: 4, ..base },
        Frame { first: -1, ..base },
        Frame {
            first: i64::from(u32::MAX),
            ..base
        },
        Frame {
            grid: [3, 0],
            ..base
        },
        Frame {
            grid: [3, 3],
            ..base
        },
        Frame {
            grid: [-1, 2],
            ..base
        },
        Frame {
            grid: [2, 2],
            ..base
        },
        Frame { frames: 0, ..base },
        Frame {
            frames: 257,
            ..base
        },
    ] {
        let rgba = draw(f)?;
        assert_eq!(center(&rgba), [255; 3], "{f:?}");
        assert!(
            rgba.chunks_exact(4)
                .any(|p| p[0] > 10 && p[0] < 240 && p[0] == p[1] && p[1] == p[2])
        );
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}
