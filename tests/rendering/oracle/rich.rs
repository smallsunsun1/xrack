//! Each plate uses one AOT instance, one interpreter instance, and independent
//! renderer caches. Returning to the first state exercises invalidation twice.
use super::pixels::{self, Policy};
use frame_cases::Result;
use golden_scenes_ui::{CanvasPlate, FontPlate, SpatialPlate};
use xrack_interpreter::Program;
use xrack_layout::Interaction;
use xrack_renderer_wgpu::{RenderDevice, Renderer};
use xrack_runtime::Node;

const SIZE: [u32; 2] = [192, 112];
const SOURCE: &str = "tests/rendering/oracle/scenes.xr";

struct Plate {
    component: &'static str,
    policy: Policy,
    references: [&'static [u8]; 2],
}

const FONTS: Plate = Plate {
    component: "FontPlate",
    policy: Policy::Font,
    references: [
        include_bytes!("golden/font-initial.png"),
        include_bytes!("golden/font-updated.png"),
    ],
};
const CANVAS: Plate = Plate {
    component: "CanvasPlate",
    policy: Policy::Canvas,
    references: [
        include_bytes!("golden/canvas-initial.png"),
        include_bytes!("golden/canvas-updated.png"),
    ],
};
const SPATIAL: Plate = Plate {
    component: "SpatialPlate",
    policy: Policy::Spatial,
    references: [
        include_bytes!("golden/spatial-initial.png"),
        include_bytes!("golden/spatial-updated.png"),
    ],
};

fn fonts_match(native: &Node, dynamic: &Node) -> Result {
    let embedded = native
        .common
        .fonts
        .ok_or("AOT font assets missing")?
        .sources();
    let loaded = dynamic
        .common
        .loaded_fonts
        .as_ref()
        .ok_or("Interpreted font assets missing")?
        .sources();
    assert_eq!(embedded.len(), 2);
    assert_eq!(loaded.len(), embedded.len());
    for face in embedded {
        assert!(
            loaded.iter().any(|font| font.as_slice() == *face),
            "Interpreted font differs from AOT asset"
        );
    }
    Ok(())
}

fn pair(
    gpu: &RenderDevice,
    program: &Program,
    plate: &Plate,
    mut render: impl FnMut(bool) -> Node,
) -> Result {
    let component = plate.component;
    let live = program.create(component)?;
    let mut generated = Renderer::with_device(gpu.clone())?;
    let mut interpreted = Renderer::with_device(gpu.clone())?;
    let input = Interaction::default();
    let references = [
        pixels::decode(plate.references[0], SIZE)?,
        pixels::decode(plate.references[1], SIZE)?,
    ];
    let mut first: Option<Vec<u8>> = None;
    for (step, alternate) in [false, true, false].into_iter().enumerate() {
        let native = render(alternate);
        live.set("alternate", alternate.into())?;
        let dynamic = live.try_render()?;
        if component == FONTS.component {
            fonts_match(&native, &dynamic)?;
        }
        let a = generated.snapshot(&native, SIZE[0], SIZE[1], 1., &input)?;
        let b = interpreted.snapshot(&dynamic, SIZE[0], SIZE[1], 1., &input)?;
        let state = usize::from(alternate);
        let label = format!(
            "{component} step={step} alternate={alternate} {:?}",
            gpu.adapter_info().backend
        );
        pixels::compare(
            SIZE,
            component,
            &format!("{label} interpreter vs AOT"),
            &b.rgba,
            &a.rgba,
            Policy::Exact,
        )?;
        pixels::compare(
            SIZE,
            component,
            &format!("{label} vs golden"),
            &a.rgba,
            &references[state],
            plate.policy,
        )?;
        if step == 0 {
            first = Some(a.rgba);
        } else if step == 2 {
            pixels::compare(
                SIZE,
                component,
                &format!("{label} vs first render"),
                &a.rgba,
                first.as_deref().ok_or("initial frame missing")?,
                Policy::Exact,
            )?;
        }
    }
    Ok(())
}

fn compile_scene(source: &str) -> Result<Program> {
    let module = xrack_compiler::prepare_preview(source, SOURCE, Default::default())?;
    Ok(Program::from_module_with_file_resources(&module.module, SOURCE, None)?.0)
}

#[test]
fn font_canvas_and_spatial_frames_match_reviewed_pixels() -> Result {
    let program = compile_scene(include_str!("scenes.xr"))?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut font = FontPlate::new();
    pair(&gpu, &program, &FONTS, |alt| {
        font.set_alternate(alt);
        font.render()
    })?;
    let mut canvas = CanvasPlate::new();
    pair(&gpu, &program, &CANVAS, |alt| {
        canvas.set_alternate(alt);
        canvas.render()
    })?;
    let mut spatial = SpatialPlate::new();
    pair(&gpu, &program, &SPATIAL, |alt| {
        spatial.set_alternate(alt);
        spatial.render()
    })
}

#[test]
fn a_stale_frame_fails_each_plate_policy() -> Result {
    for plate in [FONTS, CANVAS, SPATIAL] {
        let before = pixels::decode(plate.references[0], SIZE)?;
        let after = pixels::decode(plate.references[1], SIZE)?;
        assert!(
            pixels::different(&before, &after, plate.policy),
            "{} cannot distinguish its update",
            plate.component
        );
    }
    Ok(())
}
/// Change the DSL in memory, compile it again and require a visible defect
/// in the affected region. A parse or render failure propagates as a test
/// error instead of counting as a successful rejection.
#[test]
fn visual_faults_are_detected_in_the_intended_layer() -> Result {
    let source = include_str!("scenes.xr");
    let baseline = compile_scene(source)?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let render = |program: &Program, name: &str| -> Result<Vec<u8>> {
        let actor = program.create(name)?;
        let mut renderer = Renderer::with_device(gpu.clone())?;
        Ok(renderer
            .snapshot(
                actor.try_render()?.as_ref(),
                SIZE[0],
                SIZE[1],
                1.,
                &Interaction::default(),
            )?
            .rgba)
    };
    for (plate, site, replacement, [left, top, right, bottom]) in [
        (
            &FONTS,
            "font-weight <- root.alternate ? 400 : 700;",
            "font-weight: 400;",
            [8, 35, 184, 68],
        ),
        (
            &CANVAS,
            "CanvasBlend::Clear",
            "CanvasBlend::SourceOver",
            [140, 28, 162, 51],
        ),
        (
            &SPATIAL,
            "Point3D.new(1.06, 0.91, -0.91)",
            "Point3D.new(1.06, 0.91, 1.1)",
            [84, 3, 168, 102],
        ),
    ] {
        assert_eq!(
            source.matches(site).count(),
            1,
            "missing or ambiguous scene mutation {site}"
        );
        let original = render(&baseline, plate.component)?;
        let expected = pixels::decode(plate.references[0], SIZE)?;
        pixels::compare(
            SIZE,
            plate.component,
            "unmodified scene control",
            &original,
            &expected,
            plate.policy,
        )?;
        let mutant = compile_scene(&source.replacen(site, replacement, 1))?;
        let changed = render(&mutant, plate.component)?;
        assert!(
            pixels::different(&changed, &expected, plate.policy),
            "undetected visual change: {site}"
        );
        let affected = original
            .chunks_exact(4)
            .zip(changed.chunks_exact(4))
            .enumerate()
            .filter(|(index, (a, b))| {
                let x = *index as u32 % SIZE[0];
                let y = *index as u32 / SIZE[0];
                (left..right).contains(&x)
                    && (top..bottom).contains(&y)
                    && (0..3).any(|c| a[c].abs_diff(b[c]) > 16)
            })
            .count();
        assert!(
            affected >= 32,
            "{site}: only {affected} changed pixels in the expected region"
        );
    }
    Ok(())
}
