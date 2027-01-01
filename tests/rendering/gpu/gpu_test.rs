#![cfg(test)]

mod cases;

use paint_fixtures::{long_styled_text_markdown, long_styled_text_scene};
use xrack_renderer_wgpu::{RenderDevice, Renderer};
mod gpu_control_states;
mod gpu_navigation;

mod gpu_paint_mesh;
mod gpu_text_scale;

// Avoid repeatedly unloading the native backend between unrelated pixel
// tests. Each renderer still has its own text context, atlases and scene.
// Device lifetime, cross-device isolation and custom fonts use fresh devices.
fn test_device() -> Result<RenderDevice, String> {
    static GPU: std::sync::OnceLock<Result<RenderDevice, String>> = std::sync::OnceLock::new();
    GPU.get_or_init(|| {
        pollster::block_on(RenderDevice::request(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    })
    .clone()
}

fn test_renderer() -> Result<Renderer, String> {
    Renderer::with_device(test_device()?)
}

use async_ui::AsyncDemo;
use bundled_ui::BundledFontsDemo;
use controls_ui::{
    CalendarAgendaDemo, CalendarDemo, CheckStateDemo, ColorDemo, ControlsDemo, DecimalSpinDemo,
    DelayDemo, FontPickerDemo, GroupBoxDemo, IndicatorsDemo, MonthGridDemo, SnapSlidersDemo,
    ThemeDemo, TimeDemo, TimerDemo, TumblerDemo,
};
use counter_ui::Counter;
use delegates_ui::{DelegatesDemo, SwipeDemo};
use dialog_ui::{DialogDemo, PopupDemo, StandardDialogDemo};
use form_ui::{BidiEditorDemo, DragDropDemo, FileDropDemo, FormDemo, PasswordDemo};
use layout_ui::{
    AnimationsDemo, FlexDemo, FlowDemo, FontsDemo, LabelsDemo, LayoutDemo, StatesDemo,
};
use list_ui::{DirectoryItem, GridDemo, ItemDelegatesDemo, ListDemo, StandardListDemo};
use media_ui::MediaDemo;
use menu_ui::{ActionGroupDemo, MenuDemo};
use navigation_ui::{NavigationDemo, PageDemo, StackDemo, StackGuardDemo, TabBarDemo};
use notes_ui::NotesDemo;
use painting_ui::Gallery;
use records_ui::RecordTableDemo;
use selection_ui::{EditableChoiceDemo, SelectionDemo};
use split_ui::SplitDemo;
use table_ui::{InventoryRow, StandardTableDemo, TableDemo, TableSortViewsDemo};
use tooltip_ui::TooltipDemo;
use tree_ui::{TreeBranchesDemo, TreeCommandsDemo, TreeDemo};
use ui_driver::UiDriver;
use xrack_layout::{
    ChoiceKey, DialGeometry, EditAction, EditSource, Interaction, MenuKey, NavigationKey, Point,
    RangeInput, Size, SliderGeometry, SliderKey, SpinGeometry, TextAreaMotion, TextEdit,
    TextMeasurer, TextPosition, font_size,
};
use xrack_runtime::ItemKind;
pub use xrack_testing as ui_driver;

fn interpret_example(file: &str) -> xrack_interpreter::Program {
    let source = std::fs::read_to_string(file).unwrap();
    let mut preview = xrack_compiler::prepare_preview(&source, file, Default::default()).unwrap();
    let translations = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        file,
        translations,
    )
    .unwrap();
    program
}

// Two different compositing paths may round at different RGBA8 boundaries.
use gpu_readback::{assert_recomposited, software_vulkan};

#[track_caller]
fn assert_composite(
    software: bool,
    actual: &[u8],
    expected: &[u8],
    limit: u8,
    context: impl std::fmt::Display,
) {
    assert_composite_stages(software, actual, expected, limit, 1, context);
}

// A reused tile with overlapping opacity incurs more than one independent
// round trip through an 8-bit texture. Account for them only on llvmpipe,
// and bound RMS error separately so a uniform shift still fails.
#[track_caller]
fn assert_composite_stages(
    software: bool,
    actual: &[u8],
    expected: &[u8],
    limit: u8,
    stages: u8,
    context: impl std::fmt::Display,
) {
    assert_eq!(actual.len(), expected.len());
    assert!(!actual.is_empty());
    let mut peak = 0;
    let mut at = 0;
    let mut squared = 0_u64;
    for (i, (&a, &b)) in actual.iter().zip(expected).enumerate() {
        let delta = a.abs_diff(b);
        squared += u64::from(delta).pow(2);
        if delta > peak {
            peak = delta;
            at = i;
        }
    }
    // A systematic shift must still fail. For formerly bit-identical draws
    // the RMS budget is half a code point, including transparent pixels.
    let budget = u64::from(if software { limit.min(1) } else { limit }).pow(2);
    assert!(
        peak <= limit + u8::from(software) * stages
            && squared * 4 <= (4 * budget).max(1) * actual.len() as u64,
        "{context}: peak={peak} at byte {at} ({} vs {}), mean squared error={}, software Vulkan={software}",
        actual[at],
        expected[at],
        squared as f64 / actual.len() as f64,
    );
}

#[track_caller]
fn assert_batched_fills(profile: &xrack_runtime::update_profile::UpdateSample, elements: usize) {
    let draws = profile.quad_batches + profile.draw_primitives;
    assert!(
        profile.quad_batches > 0 && draws < elements,
        "expected batched fills for {elements} elements, got {} batches and {} single draws",
        profile.quad_batches,
        profile.draw_primitives
    );
}

#[track_caller]
fn assert_same_pixels(
    actual: &xrack_renderer_wgpu::Snapshot,
    expected: &xrack_renderer_wgpu::Snapshot,
) {
    gpu_readback::assert_frame(actual, expected, "GPU snapshot");
}

// Pickers declare Cancel before Accept, but Tab follows the footer's
// platform reading order. Always exercise actual key navigation, including
// the intermediate button when the target comes second.
#[track_caller]
fn tab_to_picker_button(
    preview: &mut xrack_renderer_wgpu::preview::PreviewScene,
    renderer: &mut Renderer,
    popup: &str,
    role: DialogRole,
) {
    use xrack_runtime::KeyEvent;
    let (scene, _, _) = preview.inspect_frame().unwrap();
    let footer = scene.find(popup).unwrap().child_at(1).unwrap();
    assert_eq!(footer.kind, ItemKind::DialogButtonBox);
    let order: Vec<_> = xrack_layout::child_reading_order(footer)
        .filter(|&index| footer.children[index].boolean("enabled", true))
        .collect();
    let tab = KeyEvent {
        key: "Tab".into(),
        ..Default::default()
    };
    for index in order {
        assert!(preview.keyboard(renderer, &tab, true));
        preview.keyboard(renderer, &tab, false);
        preview.render_animated(renderer).unwrap();
        let (scene, layout, focused) = preview.inspect_frame().unwrap();
        let path = focused.expect("Tab must keep focus in the picker");
        let button = scene.at_path(path).unwrap();
        let footer = scene.find(popup).unwrap().child_at(1).unwrap();
        assert!(
            std::ptr::eq(button, &footer.children[index]),
            "{popup}: {path:?}"
        );
        assert!(layout.at_path(path).unwrap().enabled);
        assert_eq!(button.kind, ItemKind::DialogButton);
        if button.dialog_role() == role {
            return;
        }
    }
    panic!("no enabled {role:?} button in {popup}");
}

fn table_region(frame: &xrack_renderer_wgpu::Snapshot, bounds: xrack_layout::Rect) -> Vec<u8> {
    let mut bytes = Vec::new();
    for y in bounds.y as u32..(bounds.y + bounds.height) as u32 {
        for x in bounds.x as u32..(bounds.x + bounds.width) as u32 {
            if let Some(color) = frame.pixel(x, y) {
                bytes.extend_from_slice(&color);
            }
        }
    }
    bytes
}

fn changed_table_region(
    renderer: &Renderer,
    before: &xrack_renderer_wgpu::Snapshot,
    after: &xrack_renderer_wgpu::Snapshot,
    bounds: xrack_layout::Rect,
) -> bool {
    !gpu_readback::same_composite(
        software_vulkan(renderer),
        &table_region(before, bounds),
        &table_region(after, bounds),
    )
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn check_table_glyph_mask_formats(
    renderer: &mut Renderer,
    scene: &xrack_runtime::Node,
    viewport: Size,
    input: &Interaction,
) {
    let scale = 2.0;
    let layout = renderer.layout_with_input(scene, viewport, input);
    for format in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        wgpu::TextureFormat::Rgba8Unorm,
    ] {
        let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("table glyph mask format test"),
            size: wgpu::Extent3d {
                width: (viewport.width * scale) as u32,
                height: (viewport.height * scale) as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        renderer.set_display_batching_enabled(false);
        renderer
            .draw_with_layout(scene, &layout, &target, scale, input)
            .unwrap();
        let direct = gpu_readback::read_texture(renderer, &target).unwrap();

        renderer.set_display_batching_enabled(true);
        // Include both the first draw in this format and draws after prewarming.
        for frame in 0..4 {
            renderer
                .draw_with_layout(scene, &layout, &target, scale, input)
                .unwrap();
            let batched = gpu_readback::read_texture(renderer, &target).unwrap();
            let mismatch = direct.iter().zip(&batched).position(|(a, b)| a != b);
            assert!(
                mismatch.is_none(),
                "{format:?} frame {frame}: channel {mismatch:?}"
            );
        }
    }
}

use xrack_runtime::{
    Color, Component, ComponentExt, ControlAction, DialInputMode, DialogRole, Length, Node,
    Orientation, RangeAction, RowSelection, SceneTransition, SelectionTarget, SpinAction,
    TableSelectionAction, TextWrap, TreeAction, TreeSelectionAction, Value, VecModel,
};

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn compare_direct_opacity_pixels(actual: &[u8], expected: &[u8], width: u32, scale: f32) {
    assert_eq!(actual.len(), expected.len());
    for (index, (&a, &b)) in actual.iter().zip(expected).enumerate() {
        assert!(
            a.abs_diff(b) <= 1,
            "direct opacity at {scale}x, pixel ({}, {}), channel {}: {a} vs {b}",
            index / 4 % width as usize,
            index / 4 / width as usize,
            index % 4,
        );
    }
}

// Two 3×5 PNGs with distinct colors and alternating alpha levels.
const ALPHA_TEST_RED_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 3, 0, 0, 0, 5, 8, 6, 0,
    0, 0, 128, 113, 86, 162, 0, 0, 0, 31, 73, 68, 65, 84, 120, 156, 99, 120, 38, 233, 246, 31, 136,
    29, 128, 120, 21, 3, 140, 1, 18, 100, 128, 49, 64, 130, 12, 56, 149, 1, 0, 164, 164, 28, 153,
    64, 188, 218, 32, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];
const ALPHA_TEST_BLUE_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 3, 0, 0, 0, 5, 8, 6, 0,
    0, 0, 128, 113, 86, 162, 0, 0, 0, 31, 73, 68, 65, 84, 120, 156, 99, 144, 171, 61, 251, 31, 136,
    29, 128, 120, 21, 3, 140, 1, 18, 100, 128, 49, 64, 130, 12, 56, 149, 1, 0, 212, 176, 30, 166,
    15, 240, 97, 2, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn check_image_atlas_recycling([x_offset, y_offset]: [f64; 2]) {
    use xrack_runtime::{Color, Image, ImageFormat, Length, LoadedImage, Node};

    // Solid 64×64 grayscale PNGs. The atlas fits 15×15 tiles including gutters.
    const DARK: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 64, 0, 0, 0, 64, 8,
        0, 0, 0, 0, 143, 2, 46, 2, 0, 0, 0, 42, 73, 68, 65, 84, 120, 156, 237, 204, 65, 17, 0, 0,
        12, 2, 32, 131, 216, 63, 167, 33, 246, 219, 65, 0, 210, 163, 8, 4, 2, 129, 64, 32, 16, 8,
        4, 2, 129, 64, 32, 248, 30, 12, 229, 136, 192, 16, 151, 126, 19, 123, 0, 0, 0, 0, 73, 69,
        78, 68, 174, 66, 96, 130,
    ];
    const LIGHT: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 64, 0, 0, 0, 64, 8,
        0, 0, 0, 0, 143, 2, 46, 2, 0, 0, 0, 42, 73, 68, 65, 84, 120, 156, 237, 204, 65, 17, 0, 0,
        12, 2, 32, 251, 167, 52, 138, 33, 246, 219, 65, 0, 210, 163, 8, 4, 2, 129, 64, 32, 16, 8,
        4, 2, 129, 64, 32, 248, 30, 12, 186, 218, 0, 211, 0, 109, 180, 183, 0, 0, 0, 0, 73, 69, 78,
        68, 174, 66, 96, 130,
    ];
    const SIDE: usize = 15;
    const TILES: usize = SIDE * SIDE;
    let gpu = test_device().unwrap();
    let mut renderer = Renderer::with_device(gpu.clone()).unwrap();
    let mut direct = Renderer::with_device(gpu).unwrap();
    direct.set_display_batching_enabled(false);
    let asset =
        |bytes: &[u8]| Image::Loaded(LoadedImage::new(ImageFormat::Png, bytes.to_vec(), [64, 64]));
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xffff_ffff));
    for index in 0..TILES {
        let mut tile = Node::new("Image", None);
        tile.write_input("x", Length((index % SIDE * 6) as f64 + x_offset));
        tile.write_input("y", Length((index / SIDE * 6) as f64 + y_offset));
        tile.write_input("width", Length(4.0));
        tile.write_input("height", Length(4.0));
        tile.write_input("source", asset(DARK));
        scene.push_child(tile);
    }

    let input = Interaction::default();
    for frame in 0..3 {
        if frame > 0 {
            // Interleave new content with cached tiles so each later upload
            // happens while earlier atlas quads are still queued for drawing.
            let pixels = if frame == 1 { LIGHT } else { DARK };
            for tile in scene.children_mut().iter_mut().skip(frame % 2).step_by(2) {
                tile.write_input("source", asset(pixels));
            }
        }
        let before = renderer.display_batch_stats();
        let actual = renderer.snapshot(&scene, 180, 180, 2.0, &input).unwrap();
        let after = renderer.display_batch_stats();
        assert_eq!(
            after.image_batches - before.image_batches,
            1,
            "frame {frame}"
        );
        assert_eq!(after.images - before.images, TILES as u64, "frame {frame}");
        let expected = direct.snapshot(&scene, 180, 180, 2.0, &input).unwrap();
        if x_offset == 0.0 {
            assert_same_pixels(&actual, &expected);
        } else {
            for (actual, expected) in actual.rgba.iter().zip(&expected.rgba) {
                assert!(actual.abs_diff(*expected) <= 1, "frame {frame}");
            }
        }
    }
}

// Exercise both backends from the same cache history. Sharing the painter
// would compare a cold frame against an already cached rendering of it.
fn parity_renderers() -> (Renderer, Renderer) {
    let device = paint_fixtures::device().unwrap();
    (
        Renderer::with_device(device.clone()).unwrap(),
        Renderer::with_device(device).unwrap(),
    )
}
