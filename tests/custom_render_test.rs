mod gpu_readback;

use custom_render_ui::CustomRenderProbe;
use std::{
    cell::{Cell, OnceCell},
    rc::Rc,
};
use xrack_interpreter::Program;
use xrack_layout::{Interaction, Rect};
use xrack_renderer_wgpu::{Geometry, Renderer, Snapshot, register_geometry, register_gpu};
use xrack_runtime::{Color, Component};

fn color_pipelines(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> [wgpu::RenderPipeline; 2] {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("XRack custom node test shader"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
            @vertex fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
                let positions = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
                return vec4(positions[index], 0.0, 1.0);
            }
            @fragment fn warm() -> @location(0) vec4<f32> {
                return vec4(1.0, 0.0, 0.0, 1.0);
            }
            @fragment fn cool() -> @location(0) vec4<f32> {
                return vec4(1.0, 1.0, 0.0, 1.0);
            }
        "#
            .into(),
        ),
    });
    ["warm", "cool"].map(|entry| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        })
    })
}

fn pixel(frame: &Snapshot, x: usize, y: usize) -> &[u8] {
    let offset = (y * frame.width as usize + x) * 4;
    &frame.rgba[offset..offset + 4]
}

#[test]
fn retained_visual_group_reuses_translated_image_and_text_and_repaints_edits()
-> Result<(), Box<dyn std::error::Error>> {
    use custom_render_ui::RetainedSceneProbe;
    use xrack_runtime::{Image, ImageFormat, Length, LoadedImage, Value};

    let gpu = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut retained = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    retained.set_retained_geometry_enabled(true);
    let mut aot = RetainedSceneProbe::new();
    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let instance = Program::from_module(&preview.module)?.create("RetainedSceneProbe")?;
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="red"/></svg>"#;
    let picture = Image::Loaded(LoadedImage::new(ImageFormat::Svg, svg.to_vec(), [8, 8]));
    aot.set_picture(picture.clone());
    instance.set("picture", Value::Image(picture))?;
    let input = Interaction::default();
    for _ in 0..3 {
        retained.snapshot(&aot.render_shared(), 128, 64, 1.0, &input)?;
    }
    assert!(retained.opacity_layer_stats().rasterized >= 1);
    let before = retained.opacity_layer_stats();
    aot.set_offset(Length(16.0));
    instance.set("offset", Value::Length(Length(16.0)))?;
    let moved = retained.snapshot(&aot.render_shared(), 128, 64, 1.0, &input)?;
    let expected = direct.snapshot(&instance.render_shared(), 128, 64, 1.0, &input)?;
    assert_eq!(moved.rgba, expected.rgba);
    assert_eq!(retained.opacity_layer_stats().reused, before.reused + 1);
    aot.set_caption("Edited".into());
    instance.set("caption", Value::String("Edited".into()))?;
    let edited = retained.snapshot(&aot.render_shared(), 128, 64, 1.0, &input)?;
    let expected = direct.snapshot(&instance.render_shared(), 128, 64, 1.0, &input)?;
    assert_eq!(edited.rgba, expected.rgba);
    assert_ne!(edited.rgba, moved.rgba);
    Ok(())
}

#[test]
fn custom_pass_and_shader_effect_share_the_aot_and_interpreter_frame()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_renderer_wgpu::{register_gpu_pass, register_shader_effect};

    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let aot = CustomRenderProbe::new();
    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let dynamic = Program::from_module(&preview.module)?.create("CustomRenderProbe")?;
    let inline = Rc::new(Cell::new(0));
    let offscreen = Rc::new(Cell::new(0));
    let pass = register_gpu_pass("custom-render-test/gpu", {
        let inline = inline.clone();
        let offscreen = offscreen.clone();
        let pipelines = OnceCell::new();
        move |ctx| {
            let calls = if ctx.inline { &inline } else { &offscreen };
            calls.set(calls.get() + 1);
            let pipeline = &pipelines.get_or_init(|| color_pipelines(ctx.device, ctx.format))[0];
            ctx.pass.set_pipeline(pipeline);
            ctx.pass.draw(0..3, 0..1);
            Ok(())
        }
    })?;
    let draw = |renderer: &mut Renderer, component: &dyn Component| {
        renderer.snapshot(&component.render_shared(), 128, 96, 2.0, &input)
    };
    let compiled = draw(&mut renderer, &aot)?;
    let interpreted = draw(&mut renderer, &dynamic)?;
    assert_eq!(compiled.rgba, interpreted.rgba);
    assert_eq!(pixel(&compiled, 26, 26), [255, 0, 0, 255]);
    assert_eq!(pixel(&compiled, 40, 40), [0, 0, 255, 255]);
    assert_eq!(pixel(&compiled, 2, 2), [17, 34, 51, 255]);
    assert_eq!(inline.get(), 2);
    assert_eq!(offscreen.get(), 2);
    assert!(renderer.transient_target_reuses() >= 1);
    drop(pass);

    let _shader = register_shader_effect(
        "custom-render-test/gpu",
        r#"
        fn shade(uv: vec2<f32>, frame: vec4<f32>) -> vec4<f32> {
            return vec4(0.0, select(0.0, 1.0, frame.x > 0.0), 0.0, 1.0);
        }
    "#,
    )?;
    let compiled = draw(&mut renderer, &aot)?;
    let interpreted = draw(&mut renderer, &dynamic)?;
    assert_eq!(compiled.rgba, interpreted.rgba);
    assert_eq!(pixel(&compiled, 26, 26), [0, 255, 0, 255]);
    assert_eq!(pixel(&compiled, 40, 40), [0, 0, 255, 255]);
    Ok(())
}

#[test]
fn native_scene_extensions_share_depth_order_and_retention_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use custom_render_ui::SceneExtensionProbe;
    use std::cell::RefCell;
    use xrack_renderer_wgpu::{
        RenderDevice, SceneExtensionPrepare, SceneExtensionRender, SceneRenderExtension,
        register_scene_extension,
    };
    use xrack_runtime::Value;

    #[derive(Clone)]
    struct Extension {
        name: &'static str,
        calls: Rc<RefCell<Vec<(&'static str, &'static str)>>>,
        draws: bool,
    }

    impl SceneRenderExtension for Extension {
        fn needs_depth(&self) -> bool {
            self.draws
        }

        fn prepare(&self, ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
            assert_eq!(ctx.frame.viewport_id, Some("view"));
            assert_eq!(ctx.frame.size, [96, 80]);
            self.calls.borrow_mut().push((self.name, "prepare"));
            Ok(())
        }

        fn render(&self, mut ctx: SceneExtensionRender<'_>) -> Result<(), String> {
            self.calls.borrow_mut().push((self.name, "render"));
            if !self.draws {
                assert!(ctx.depth.is_none());
                return Ok(());
            }
            let depth = ctx.depth.ok_or("expected main scene depth")?;
            let multisampled = depth.sample_count > 1;
            let far = ctx.frame.camera.depth_clear();
            let declaration = if multisampled {
                "@group(0) @binding(0) var scene_depth: texture_depth_multisampled_2d;"
            } else {
                ""
            };
            let depth_test = if multisampled {
                "if textureLoad(scene_depth, vec2<i32>(position.xy), 0) != position.z { discard; }"
            } else {
                ""
            };
            let green = u8::from(ctx.frame.revision > 0);
            let source = format!(
                r#"
                {declaration}
                @vertex fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {{
                    let points = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
                    return vec4(points[index], {far:.1}, 1.0);
                }}
                @fragment fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {{
                    {depth_test}
                    return vec4(1.0, {green}.0, 0.0, 1.0);
                }}
            "#
            );
            let shader = ctx
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("scene extension test shader"),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                });
            let pipeline = ctx
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("scene extension test pipeline"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vertex"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: (!multisampled).then(|| wgpu::DepthStencilState {
                        format: depth.format,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::Equal),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fragment"),
                        compilation_options: Default::default(),
                        targets: &[Some(ctx.color_format.into())],
                    }),
                    multiview_mask: None,
                    cache: None,
                });
            let binding = multisampled.then(|| {
                ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("scene extension test depth"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(depth.view),
                    }],
                })
            });
            let mut pass = ctx.begin_color_pass();
            pass.set_pipeline(&pipeline);
            if let Some(binding) = &binding {
                pass.set_bind_group(0, binding, &[]);
            }
            pass.draw(0..3, 0..1);
            Ok(())
        }
    }

    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut generated_renderer = Renderer::with_device(gpu.clone())?;
    let mut interpreted_renderer = Renderer::with_device(gpu)?;
    generated_renderer.set_viewport_statistics_enabled(true);
    interpreted_renderer.set_viewport_statistics_enabled(true);
    let mut app = SceneExtensionProbe::new();
    let program = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let instance = Program::from_module(&program.module)?.create("SceneExtensionProbe")?;
    let calls = Rc::new(RefCell::new(Vec::new()));
    let first = Extension {
        name: "first",
        calls: calls.clone(),
        draws: true,
    };
    let registration = register_scene_extension("custom-render-test/scene", first.clone())?;
    let observer = register_scene_extension(
        "custom-render-test/observer",
        Extension {
            name: "second",
            calls: calls.clone(),
            draws: false,
        },
    )?;
    assert!(register_scene_extension("custom-render-test/scene", first).is_err());
    let input = Interaction::default();
    let mut compare = |app: &SceneExtensionProbe| -> Result<Snapshot, Box<dyn std::error::Error>> {
        let before = calls.borrow().len();
        let compiled = generated_renderer.snapshot(&app.render_shared(), 96, 80, 1.0, &input)?;
        let after_compiled = calls.borrow().len();
        let interpreted =
            interpreted_renderer.snapshot(&instance.render_shared(), 96, 80, 1.0, &input)?;
        assert_eq!(compiled.rgba, interpreted.rgba);
        for (renderer, complete) in [
            (&generated_renderer, before == after_compiled),
            (
                &interpreted_renderer,
                after_compiled == calls.borrow().len(),
            ),
        ] {
            let report = renderer
                .viewport_statistics()
                .ok_or("missing command statistics")?;
            let view = report
                .views
                .iter()
                .find(|view| view.id.as_deref() == Some("view"))
                .ok_or("missing extension viewport statistics")?;
            assert_eq!(view.commands.complete, complete);
            if !complete {
                let group = view
                    .command_passes
                    .iter()
                    .find(|pass| pass.name == "XRack 3D render extension")
                    .ok_or("missing native extension pass")?;
                assert_eq!(group.count(), 1);
                assert!(!group.commands.complete);
            } else {
                assert!(
                    view.command_passes
                        .iter()
                        .all(|pass| pass.commands.complete)
                );
            }
        }
        Ok(compiled)
    };
    let initial = compare(&app)?;
    let order = [
        ("first", "prepare"),
        ("second", "prepare"),
        ("first", "render"),
        ("second", "render"),
    ];
    assert_eq!(calls.borrow().as_slice(), order.repeat(2));
    assert_eq!(pixel(&initial, 4, 4), [255, 0, 0, 255]);
    assert_ne!(pixel(&initial, 48, 40), pixel(&initial, 4, 4));
    calls.borrow_mut().clear();
    assert_eq!(compare(&app)?.rgba, initial.rgba);
    assert!(
        calls.borrow().is_empty(),
        "retained viewport invoked its extensions"
    );

    app.set_extension_revision(1);
    instance.set("extension-revision", Value::Int(1))?;
    let edited = compare(&app)?;
    assert_eq!(pixel(&edited, 4, 4), [255, 255, 0, 255]);
    assert_eq!(calls.borrow().as_slice(), order.repeat(2));

    app.set_msaa(true);
    instance.set("msaa", Value::Bool(true))?;
    let msaa = compare(&app)?;
    assert_eq!(pixel(&msaa, 4, 4), [255, 255, 0, 255]);
    assert_ne!(pixel(&msaa, 48, 40), pixel(&msaa, 4, 4));

    app.set_actor(false);
    instance.set("actor", Value::Bool(false))?;
    let empty = compare(&app)?;
    assert_eq!(pixel(&empty, 48, 40), [255, 255, 0, 255]);
    drop(registration);
    drop(observer);
    calls.borrow_mut().clear();
    let unregistered = compare(&app)?;
    assert_eq!(pixel(&unregistered, 48, 40), [17, 34, 51, 255]);
    assert!(calls.borrow().is_empty());

    struct ViewIdentity(Rc<RefCell<Vec<String>>>);
    impl SceneRenderExtension for ViewIdentity {
        fn render(&self, ctx: SceneExtensionRender<'_>) -> Result<(), String> {
            let name = ctx.frame.viewport_id.ok_or("expected a named viewport")?;
            self.0.borrow_mut().push(name.to_string());
            Ok(())
        }
    }
    let identities = Rc::new(RefCell::new(Vec::new()));
    let _identity = register_scene_extension(
        "custom-render-test/identity",
        ViewIdentity(identities.clone()),
    )?;
    app.set_extensions(vec!["custom-render-test/identity".into()]);
    let view = app.render_shared();
    generated_renderer.snapshot(&view, 96, 80, 1.0, &input)?;
    let mut renamed = (*view).clone();
    renamed.children[0].set_static_id(Some("renamed"));
    generated_renderer.snapshot(&renamed, 96, 80, 1.0, &input)?;
    assert_eq!(identities.borrow().as_slice(), ["view", "renamed"]);
    Ok(())
}

#[test]
fn pre_color_extensions_share_native_depth_and_samples_with_builtin_geometry()
-> Result<(), Box<dyn std::error::Error>> {
    use custom_render_ui::SceneExtensionProbe;
    use std::cell::RefCell;
    use xrack_renderer_wgpu::{
        RenderDevice, SceneExtensionPreColor, SceneExtensionPrepare, SceneExtensionRender,
        SceneExtensionStage, SceneRenderExtension, register_scene_extension,
    };
    use xrack_runtime::Value;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Call {
        Prepare(SceneExtensionStage),
        PreColor { samples: u32, targets: usize },
        PostColor,
    }

    struct Extension {
        stage: SceneExtensionStage,
        calls: Rc<RefCell<Vec<Call>>>,
    }

    impl SceneRenderExtension for Extension {
        fn stage(&self) -> SceneExtensionStage {
            self.stage
        }

        fn prepare(&self, ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
            assert_eq!(ctx.frame.viewport_id, Some("view"));
            self.calls.borrow_mut().push(Call::Prepare(self.stage));
            Ok(())
        }

        fn render(&self, _ctx: SceneExtensionRender<'_>) -> Result<(), String> {
            assert_eq!(self.stage, SceneExtensionStage::PostColor);
            self.calls.borrow_mut().push(Call::PostColor);
            Ok(())
        }

        fn render_pre_color(&self, ctx: SceneExtensionPreColor<'_, '_>) -> Result<(), String> {
            assert_eq!(self.stage, SceneExtensionStage::PreColor);
            assert_eq!(ctx.frame.scissor, [0, 0, 96, 80]);
            self.calls.borrow_mut().push(Call::PreColor {
                samples: ctx.sample_count,
                targets: ctx.color_formats.len(),
            });
            let far = ctx.frame.camera.depth_clear();
            let near = 1.0 - far;
            let shader = ctx.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack pre-color test shader"),
                source: wgpu::ShaderSource::Wgsl(
                    format!(
                        r#"
                        struct Output {{
                            @location(0) color: vec4<f32>,
                            @builtin(frag_depth) depth: f32,
                        }}
                        @vertex fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {{
                            let positions = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
                            return vec4(positions[index], 0.5, 1.0);
                        }}
                        @fragment fn fragment(@builtin(position) point: vec4<f32>) -> Output {{
                            if point.x < 48.0 {{
                                return Output(vec4(1.0, 0.0, 0.0, 1.0), {near:.1});
                            }}
                            return Output(vec4(0.0, 1.0, 0.0, 1.0), {far:.1});
                        }}
                        "#
                    )
                    .into(),
                ),
            });
            let targets: Vec<_> = ctx
                .color_formats
                .iter()
                .enumerate()
                .map(|(index, &format)| {
                    Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: if index == 0 {
                            wgpu::ColorWrites::ALL
                        } else {
                            wgpu::ColorWrites::empty()
                        },
                    })
                })
                .collect();
            let pipeline = ctx
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("XRack pre-color test pipeline"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vertex"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: ctx.depth_format,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(if far == 1.0 {
                            wgpu::CompareFunction::LessEqual
                        } else {
                            wgpu::CompareFunction::GreaterEqual
                        }),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: ctx.sample_count,
                        ..Default::default()
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fragment"),
                        compilation_options: Default::default(),
                        targets: &targets,
                    }),
                    multiview_mask: None,
                    cache: None,
                });
            ctx.pass.set_pipeline(&pipeline);
            ctx.pass.draw(0..3, 0..1);
            // The built-in renderer must restore both raster states.
            ctx.pass.set_viewport(0., 0., 1., 1., 0., 1.);
            ctx.pass.set_scissor_rect(0, 0, 1, 1);
            Ok(())
        }
    }

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    let mut app = SceneExtensionProbe::new();
    let program = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let instance = Program::from_module(&program.module)?.create("SceneExtensionProbe")?;
    let calls = Rc::new(RefCell::new(Vec::new()));
    let pre_name = "custom-render-test/pre-color";
    let post_name = "custom-render-test/post-color";
    let pre = register_scene_extension(
        pre_name,
        Extension {
            stage: SceneExtensionStage::PreColor,
            calls: calls.clone(),
        },
    )?;
    let _post = register_scene_extension(
        post_name,
        Extension {
            stage: SceneExtensionStage::PostColor,
            calls: calls.clone(),
        },
    )?;
    let names = [post_name, pre_name, pre_name];
    app.set_extensions(names.map(|name| name.to_owned()).to_vec());
    instance.set(
        "extensions",
        Value::StringList(names.map(|name| name.to_owned()).to_vec()),
    )?;
    let input = Interaction::default();
    let mut compare = |app: &SceneExtensionProbe,
                       expected: &[Call]|
     -> Result<Snapshot, Box<dyn std::error::Error>> {
        calls.borrow_mut().clear();
        let compiled = aot.snapshot(&app.render_shared(), 96, 80, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 96, 80, 1.0, &input)?;
        assert_eq!(compiled.rgba, dynamic.rgba);
        assert_eq!(calls.borrow().as_slice(), expected.repeat(2));
        Ok(compiled)
    };
    let order = |samples, targets| {
        [
            Call::Prepare(SceneExtensionStage::PostColor),
            Call::Prepare(SceneExtensionStage::PreColor),
            Call::PreColor { samples, targets },
            Call::PostColor,
        ]
    };
    let asserts_depth = |scene: &Snapshot| {
        assert_eq!(
            pixel(scene, 43, 40),
            [255, 0, 0, 255],
            "extension depth occludes the cube"
        );
        assert_eq!(pixel(scene, 88, 40), [0, 255, 0, 255]);
        assert_ne!(
            pixel(scene, 53, 40),
            [0, 255, 0, 255],
            "cube occludes the far extension"
        );
    };

    let initial = compare(&app, &order(1, 1))?;
    asserts_depth(&initial);
    assert_eq!(compare(&app, &[])?.rgba, initial.rgba);

    app.set_msaa(true);
    instance.set("msaa", Value::Bool(true))?;
    asserts_depth(&compare(&app, &order(4, 1))?);

    app.set_prepass(true);
    instance.set("prepass", Value::Bool(true))?;
    asserts_depth(&compare(&app, &order(4, 1))?);

    app.set_indirect(true);
    instance.set("indirect", Value::Bool(true))?;
    asserts_depth(&compare(&app, &order(4, 4))?);

    app.set_actor(false);
    instance.set("actor", Value::Bool(false))?;
    let empty = compare(&app, &order(4, 1))?;
    assert_eq!(pixel(&empty, 53, 40), [0, 255, 0, 255]);

    drop(pre);
    let unregistered = compare(
        &app,
        &[
            Call::Prepare(SceneExtensionStage::PostColor),
            Call::PostColor,
        ],
    )?;
    assert_eq!(pixel(&unregistered, 53, 40), [17, 34, 51, 255]);
    Ok(())
}

#[test]
fn native_extension_redraws_continue_only_the_requesting_viewports()
-> Result<(), Box<dyn std::error::Error>> {
    use custom_render_ui::SceneExtensionAnimationProbe;
    use std::cell::RefCell;
    use xrack_layout::{Size, StackTransitions};
    use xrack_renderer_wgpu::{
        RenderDevice, SceneExtensionPrepare, SceneExtensionRender, SceneRenderExtension,
        WindowDamage, register_scene_extension,
    };
    use xrack_runtime::Value;

    const COLORS: [[u8; 4]; 3] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    const STILL: [u8; 4] = [255, 255, 0, 255];
    struct Animation {
        step: Rc<Cell<usize>>,
        views: Rc<RefCell<Vec<String>>>,
    }

    impl SceneRenderExtension for Animation {
        fn prepare(&self, ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
            if ctx.frame.viewport_id == Some("moving") && self.step.get() < 2 {
                ctx.frame.request_redraw();
            }
            Ok(())
        }

        fn render(&self, ctx: SceneExtensionRender<'_>) -> Result<(), String> {
            let id = ctx.frame.viewport_id.ok_or("expected a named viewport")?;
            self.views.borrow_mut().push(id.to_string());
            let step = self.step.get();
            let [r, g, b, a] = if id == "still" { STILL } else { COLORS[step] };
            let unit = |value: u8| f64::from(value) / 255.0;
            drop(ctx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("XRack native extension animation color"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: ctx.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: unit(r),
                            g: unit(g),
                            b: unit(b),
                            a: unit(a),
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            }));
            if id == "exported" && step < 2 {
                ctx.frame.request_redraw();
            }
            Ok(())
        }
    }

    let step = Rc::new(Cell::new(0));
    let views = Rc::new(RefCell::new(Vec::new()));
    let registration = register_scene_extension(
        "custom-render-test/animation",
        Animation {
            step: step.clone(),
            views: views.clone(),
        },
    )?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device.clone())?;
    aot.set_retained_geometry_enabled(true);
    interpreted.set_retained_geometry_enabled(true);
    aot.set_cached_layer_compositing_enabled(false);
    interpreted.set_cached_layer_compositing_enabled(false);
    let mut app = SceneExtensionAnimationProbe::new();
    let program = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let instance = Program::from_module(&program.module)?.create("SceneExtensionAnimationProbe")?;
    let scene = app.render_shared();
    let dynamic_scene = instance.render_shared();
    let input = Interaction::default();
    let mut previous = None;
    for frame in 0_usize..4 {
        step.set(frame.min(2));
        views.borrow_mut().clear();
        let generated = aot.snapshot(&scene, 144, 48, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&dynamic_scene, 144, 48, 1.0, &input)?;
        assert_eq!(generated.rgba, dynamic.rgba);
        assert_eq!(aot.needs_redraw(), frame < 2);
        assert_eq!(interpreted.needs_redraw(), frame < 2);
        assert_eq!(pixel(&generated, 72, 24), STILL);
        assert_eq!(pixel(&generated, 120, 24), COLORS[step.get()]);
        let mut called = views.borrow_mut();
        called.sort_unstable();
        let expected: &[&str] = match frame {
            0 => &["exported", "exported", "moving", "moving", "still", "still"],
            1 | 2 => &["exported", "exported", "moving", "moving"],
            _ => &[],
        };
        assert_eq!(called.as_slice(), expected);
        let moving = pixel(&generated, 24, 24);
        assert!(
            (180..255).contains(&moving[step.get()]),
            "translucent view: {moving:?}"
        );
        if let Some(previous) = &previous {
            assert_eq!(moving == pixel(previous, 24, 24), frame == 3);
        }
        previous = Some(generated);
    }
    assert!(
        aot.opacity_layer_stats().rasterized > 0,
        "the exported texture was drawn into a retained layer"
    );

    // Remove the visible 3D views so a window containing only a 2D image
    // would otherwise reuse its backing without visiting the offscreen producer.
    app.set_show_direct(false);
    instance.set("show-direct", Value::Bool(false))?;
    let scene = app.render_shared();
    let dynamic_scene = instance.render_shared();
    let mut window = Renderer::with_device(device.clone())?;
    let mut reference = Renderer::with_device(device)?;
    window.set_window_damage_forced(true);
    let layout = Rc::new(window.layout_with_input(&scene, Size::new(144., 48.), &input));
    let target = window.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("XRack extension animation window"),
        size: wgpu::Extent3d {
            width: 144,
            height: 48,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for frame in 0_usize..4 {
        step.set(frame.min(2));
        views.borrow_mut().clear();
        let damage = window.draw_window_prepared(
            &scene,
            &layout,
            &target,
            1.0,
            &input,
            &StackTransitions::default(),
        )?;
        let full = reference.snapshot(&dynamic_scene, 144, 48, 1.0, &input)?;
        assert_eq!(gpu_readback::read_texture(&window, &target)?, full.rgba);
        assert_eq!(pixel(&full, 120, 24), COLORS[step.get()]);
        assert_eq!(window.needs_redraw(), frame < 2);
        assert_eq!(
            views.borrow().as_slice(),
            if frame < 3 {
                &["exported", "exported"][..]
            } else {
                &[]
            }
        );
        if frame < 3 {
            assert_ne!(damage, WindowDamage::Unchanged);
        }
    }
    // Do not accumulate new extension colors against earlier animation frames.
    app.set_progressive(true);
    instance.set("progressive", Value::Bool(true))?;
    let scene = app.render_shared();
    let dynamic_scene = instance.render_shared();
    for sample in 0_usize..5 {
        step.set(sample.min(2));
        let rendered = window.snapshot(&scene, 144, 48, 1.0, &input)?;
        let dynamic = reference.snapshot(&dynamic_scene, 144, 48, 1.0, &input)?;
        assert_eq!(rendered.rgba, dynamic.rgba);
        assert_eq!(pixel(&rendered, 120, 24), COLORS[step.get()]);
        assert_eq!(window.needs_redraw(), sample < 4);
    }
    drop(registration);
    Ok(())
}

#[test]
fn invalidating_one_extension_wakes_its_consumer_and_keeps_other_views_cached()
-> Result<(), Box<dyn std::error::Error>> {
    use custom_render_ui::SceneExtensionInvalidationProbe;
    use std::sync::mpsc;
    use xrack_layout::{Size, StackTransitions};
    use xrack_renderer_wgpu::{
        RenderDevice, SceneExtensionRender, SceneRenderExtension, WindowDamage,
        register_scene_extension,
    };
    use xrack_runtime::{EventLoopError, EventLoopRegistration, Value};

    struct Swatch {
        color: Rc<Cell<Color>>,
        calls: Rc<Cell<u32>>,
    }

    impl SceneRenderExtension for Swatch {
        fn render(&self, ctx: SceneExtensionRender<'_>) -> Result<(), String> {
            self.calls.set(self.calls.get() + 1);
            let [r, g, b, a] = self
                .color
                .get()
                .0
                .to_be_bytes()
                .map(|v| f64::from(v) / 255.0);
            drop(ctx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("XRack extension invalidation color"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: ctx.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            }));
            Ok(())
        }
    }

    let left_color = Rc::new(Cell::new(Color(0xff0000ff)));
    let left_calls = Rc::new(Cell::new(0));
    let right_calls = Rc::new(Cell::new(0));
    let left = register_scene_extension(
        "custom-render-test/invalidate-left",
        Swatch {
            color: left_color.clone(),
            calls: left_calls.clone(),
        },
    )?;
    let _right = register_scene_extension(
        "custom-render-test/invalidate-right",
        Swatch {
            color: Rc::new(Cell::new(Color(0x0000ffff))),
            calls: right_calls.clone(),
        },
    )?;
    type Wake = Box<dyn FnOnce() + Send>;
    let (send, wakes) = mpsc::channel::<Wake>();
    let _event_loop = EventLoopRegistration::new(move |callback| {
        send.send(callback).map_err(|_| EventLoopError::NotRunning)
    })?;
    let wake_once = || -> Result<(), Box<dyn std::error::Error>> {
        wakes.try_recv()?();
        assert!(matches!(wakes.try_recv(), Err(mpsc::TryRecvError::Empty)));
        Ok(())
    };

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device.clone())?;
    let mut other_window = Renderer::with_device(device)?;
    let mut app = SceneExtensionInvalidationProbe::new();
    let program = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let instance =
        Program::from_module(&program.module)?.create("SceneExtensionInvalidationProbe")?;
    let scene = app.render_shared();
    let dynamic_scene = instance.render_shared();
    let input = Interaction::default();
    let compare = |aot: &mut Renderer,
                   interpreted: &mut Renderer,
                   color: [u8; 4]|
     -> Result<(), Box<dyn std::error::Error>> {
        let a = aot.snapshot(&scene, 96, 48, 1.0, &input)?;
        let i = interpreted.snapshot(&dynamic_scene, 96, 48, 1.0, &input)?;
        assert_eq!(a.rgba, i.rgba);
        assert_eq!(pixel(&a, 24, 24), color);
        assert_eq!(pixel(&a, 72, 24), [0, 0, 255, 255]);
        assert!(!aot.needs_redraw() && !interpreted.needs_redraw());
        Ok(())
    };
    compare(&mut aot, &mut interpreted, [255, 0, 0, 255])?;
    compare(&mut aot, &mut interpreted, [255, 0, 0, 255])?;
    assert_eq!((left_calls.get(), right_calls.get()), (2, 2));

    let mut other_scene = (*scene).clone();
    other_scene
        .children
        .retain(|node| node.element_id() == Some("right"));
    left_color.set(Color(0x00ff00ff));
    left.invalidate();
    left.invalidate();
    wake_once()?;
    assert!(aot.sync_scene_render_extensions(&scene));
    assert!(interpreted.sync_scene_render_extensions(&dynamic_scene));
    assert!(!other_window.sync_scene_render_extensions(&other_scene));
    assert!(!aot.sync_scene_render_extensions(&scene));
    compare(&mut aot, &mut interpreted, [0, 255, 0, 255])?;
    compare(&mut aot, &mut interpreted, [0, 255, 0, 255])?;
    assert_eq!((left_calls.get(), right_calls.get()), (4, 2));

    // Now the producer is consumed only by a 2D image and the window is idle.
    app.set_show_direct(false);
    instance.set("show-direct", Value::Bool(false))?;
    let scene = app.render_shared();
    let dynamic_scene = instance.render_shared();
    aot.set_window_damage_forced(true);
    let layout = Rc::new(aot.layout_with_input(&scene, Size::new(96., 48.), &input));
    let target = aot.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("XRack idle extension window"),
        size: wgpu::Extent3d {
            width: 96,
            height: 48,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let present = |renderer: &mut Renderer| {
        renderer.draw_window_prepared(
            &scene,
            &layout,
            &target,
            1.0,
            &input,
            &StackTransitions::default(),
        )
    };
    present(&mut aot)?;
    assert_eq!(present(&mut aot)?, WindowDamage::Unchanged);

    left_color.set(Color(0xffff00ff));
    left.invalidate();
    wake_once()?;
    // The native host synchronizes before the actual window drawing.
    assert!(aot.sync_scene_render_extensions(&scene));
    assert_ne!(present(&mut aot)?, WindowDamage::Unchanged);
    let expected = interpreted.snapshot(&dynamic_scene, 96, 48, 1.0, &input)?;
    assert_eq!(pixel(&expected, 24, 24), [255, 255, 0, 255]);
    assert_eq!(gpu_readback::read_texture(&aot, &target)?, expected.rgba);

    drop(left);
    wake_once()?;
    assert_ne!(present(&mut aot)?, WindowDamage::Unchanged);
    let fallback = interpreted.snapshot(&dynamic_scene, 96, 48, 1.0, &input)?;
    assert_eq!(pixel(&fallback, 24, 24), [17, 34, 51, 255]);
    assert_eq!(gpu_readback::read_texture(&aot, &target)?, fallback.rgba);

    left_color.set(Color(0x00ffffff));
    let _replacement = register_scene_extension(
        "custom-render-test/invalidate-left",
        Swatch {
            color: left_color,
            calls: left_calls,
        },
    )?;
    wake_once()?;
    assert_ne!(present(&mut aot)?, WindowDamage::Unchanged);
    let replacement = interpreted.snapshot(&dynamic_scene, 96, 48, 1.0, &input)?;
    assert_eq!(pixel(&replacement, 24, 24), [0, 255, 255, 255]);
    assert_eq!(gpu_readback::read_texture(&aot, &target)?, replacement.rgba);
    assert_eq!(right_calls.get(), 2);
    Ok(())
}

#[test]
fn native_texture_providers_feed_two_dimensional_and_scene_consumers_on_demand()
-> Result<(), Box<dyn std::error::Error>> {
    use custom_render_ui::NativeTextureProbe;
    use xrack_renderer_wgpu::{
        RenderDevice, SceneTextureContext, SceneTextureDescriptor, SceneTextureFormat,
        SceneTextureProvider, register_scene_texture,
    };
    use xrack_runtime::Value;

    #[derive(Clone)]
    struct Feed {
        state: Rc<Cell<u8>>,
        records: Rc<Cell<u32>>,
    }

    impl SceneTextureProvider for Feed {
        fn descriptor(&self) -> SceneTextureDescriptor {
            let compute = self.state.get() == 2;
            SceneTextureDescriptor {
                size: if compute { [32, 16] } else { [16, 16] },
                format: if compute {
                    SceneTextureFormat::Linear16Float
                } else {
                    SceneTextureFormat::Srgb8
                },
                mipmaps: true,
                storage: compute,
            }
        }

        fn record(&self, ctx: SceneTextureContext<'_>) -> Result<(), String> {
            self.records.set(self.records.get() + 1);
            if self.state.get() == 2 {
                assert_eq!(ctx.size, [32, 16]);
                let shader = ctx
                    .device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("native texture test compute"),
                        source: wgpu::ShaderSource::Wgsl(
                            r#"
                        @group(0) @binding(0) var output: texture_storage_2d<rgba16float, write>;
                        @compute @workgroup_size(8, 8)
                        fn update(@builtin(global_invocation_id) id: vec3<u32>) {
                            textureStore(output, vec2<i32>(id.xy), vec4(0.0, 0.0, 1.0, 1.0));
                        }
                    "#
                            .into(),
                        ),
                    });
                let pipeline =
                    ctx.device
                        .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                            label: Some("native texture test compute"),
                            layout: None,
                            module: &shader,
                            entry_point: Some("update"),
                            compilation_options: Default::default(),
                            cache: None,
                        });
                let output = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(ctx.target),
                    }],
                });
                let mut pass = ctx.encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &output, &[]);
                pass.dispatch_workgroups(4, 2, 1);
            } else {
                let clear = if self.state.get() == 0 {
                    wgpu::Color::RED
                } else {
                    wgpu::Color::GREEN
                };
                drop(ctx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("native texture test clear"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: ctx.target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(clear),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                }));
            }
            Ok(())
        }
    }

    let feed = Feed {
        state: Rc::new(Cell::new(0)),
        records: Rc::new(Cell::new(0)),
    };
    let registration = register_scene_texture("custom-render-test/feed", feed.clone())?;
    let _unused = register_scene_texture("custom-render-test/unused", feed.clone())?;
    assert!(register_scene_texture("custom-render-test/feed", feed.clone()).is_err());
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut generated = Renderer::with_device(gpu.clone())?;
    let mut interpreted = Renderer::with_device(gpu)?;
    let mut app = NativeTextureProbe::new();
    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let instance = Program::from_module(&preview.module)?.create("NativeTextureProbe")?;
    let input = Interaction::default();
    let compare = |generated: &mut Renderer,
                   interpreted: &mut Renderer,
                   app: &NativeTextureProbe|
     -> Result<Snapshot, Box<dyn std::error::Error>> {
        let frame = generated.snapshot(&app.render_shared(), 112, 64, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 112, 64, 1.0, &input)?;
        assert_eq!(frame.rgba, dynamic.rgba);
        Ok(frame)
    };
    compare(&mut generated, &mut interpreted, &app)?;
    assert_eq!(feed.records.get(), 0);

    app.set_active(true);
    instance.set("active", Value::Bool(true))?;
    let red = compare(&mut generated, &mut interpreted, &app)?;
    assert_eq!(pixel(&red, 24, 24), [255, 0, 0, 255]);
    assert_eq!(pixel(&red, 84, 28), [255, 0, 0, 255]);
    assert_eq!(
        feed.records.get(),
        2,
        "one run per renderer, shared across consumers"
    );
    let stats = generated.scene_draw_stats();
    assert!(stats.item_texture_mip_passes > 0);
    assert_eq!(
        compare(&mut generated, &mut interpreted, &app)?.rgba,
        red.rgba
    );
    assert_eq!(feed.records.get(), 2);

    feed.state.set(1);
    registration.invalidate();
    let green = compare(&mut generated, &mut interpreted, &app)?;
    assert_eq!(pixel(&green, 24, 24), [0, 255, 0, 255]);
    assert_eq!(pixel(&green, 84, 28), [0, 255, 0, 255]);
    assert_eq!(feed.records.get(), 4);
    assert_eq!(
        generated.scene_draw_stats().item_texture_allocations,
        stats.item_texture_allocations
    );

    feed.state.set(2);
    registration.invalidate();
    let blue = compare(&mut generated, &mut interpreted, &app)?;
    assert_eq!(pixel(&blue, 24, 24), [0, 0, 255, 255]);
    assert_eq!(pixel(&blue, 84, 28), [0, 0, 255, 255]);
    assert_eq!(feed.records.get(), 6);
    assert_eq!(
        generated.scene_draw_stats().item_texture_allocations,
        stats.item_texture_allocations + 1
    );

    app.set_relay(true);
    instance.set("relay", Value::Bool(true))?;
    let relay = compare(&mut generated, &mut interpreted, &app)?;
    assert_eq!(pixel(&relay, 24, 24), [0, 0, 255, 255]);
    assert_eq!(
        feed.records.get(),
        6,
        "the consumer graph reuses an unchanged producer"
    );
    drop(registration);
    let missing = compare(&mut generated, &mut interpreted, &app)?;
    assert_eq!(pixel(&missing, 24, 24), [17, 34, 51, 255]);
    assert_eq!(feed.records.get(), 6);
    Ok(())
}

#[test]
fn published_capture_attachments_share_a_pass_and_keep_the_source_camera()
-> Result<(), Box<dyn std::error::Error>> {
    use published_capture_ui::PublishedCaptureProbe;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Value;

    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(gpu.clone())?;
    let mut interpreted = Renderer::with_device(gpu)?;
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("PublishedCaptureProbe")?;
    let mut app = PublishedCaptureProbe::new();
    let input = Interaction::default();
    let compare = |aot: &mut Renderer,
                   interpreted: &mut Renderer,
                   app: &PublishedCaptureProbe|
     -> Result<Snapshot, Box<dyn std::error::Error>> {
        let generated = aot.snapshot(&app.render_shared(), 128, 72, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 128, 72, 1.0, &input)?;
        assert_eq!(generated.rgba, dynamic.rgba);
        Ok(generated)
    };
    compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(aot.scene_draw_stats().scene_capture_passes, 0);
    app.set_show_outputs(true);
    instance.set("show-outputs", Value::Bool(true))?;
    let images = compare(&mut aot, &mut interpreted, &app)?;
    let first = aot.scene_draw_stats();
    assert_eq!(
        first.scene_capture_passes, 1,
        "requested attachments must share the producer pass"
    );
    assert_eq!(first.scene_capture_mrt_passes, 1);
    assert_eq!(
        first.viewport_renders, 2,
        "the capture-only producer must skip its viewport color pass"
    );
    assert_eq!(pixel(&images, 16, 16), [255, 0, 0, 255]);
    assert_eq!(pixel(&images, 112, 16), [255, 0, 0, 255]);
    assert_eq!(pixel(&images, 80, 16), [128, 128, 255, 255]);
    let depth = pixel(&images, 48, 16);
    assert_eq!(depth, [depth[0], depth[0], depth[0], 255]);
    assert_ne!(depth, pixel(&images, 33, 1));
    assert_eq!(
        pixel(&images, 16, 56),
        [0, 255, 0, 255],
        "raw depth must retain the producer's inverse projection"
    );
    assert_eq!(compare(&mut aot, &mut interpreted, &app)?.rgba, images.rgba);
    assert_eq!(
        aot.scene_draw_stats().scene_capture_passes,
        first.scene_capture_passes
    );

    app.set_show_producer(true);
    instance.set("show-producer", Value::Bool(true))?;
    let visible_producer = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(pixel(&visible_producer, 112, 56), [255, 0, 0, 255]);
    assert_eq!(
        aot.scene_draw_stats().scene_capture_passes,
        first.scene_capture_passes
    );

    app.set_tone(Color(0x00ff00ff));
    instance.set("tone", Value::Color(Color(0x00ff00ff)))?;
    let edited = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(pixel(&edited, 16, 16), [0, 255, 0, 255]);
    assert_eq!(pixel(&edited, 112, 16), [0, 255, 0, 255]);
    assert_eq!(
        aot.scene_draw_stats().scene_capture_passes,
        first.scene_capture_passes + 1
    );

    app.set_capture_enabled(false);
    instance.set("capture-enabled", Value::Bool(false))?;
    let missing = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(pixel(&missing, 16, 16), [17, 34, 51, 255]);
    assert_eq!(pixel(&missing, 48, 16), [17, 34, 51, 255]);
    assert_eq!(pixel(&missing, 16, 56), [0, 0, 0, 255]);
    assert_eq!(
        aot.scene_draw_stats().scene_capture_passes,
        first.scene_capture_passes + 1
    );
    Ok(())
}

#[test]
fn shared_capture_depth_occludes_separate_and_combined_attachments()
-> Result<(), Box<dyn std::error::Error>> {
    use published_capture_ui::CaptureDepthChainProbe;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Value;

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("CaptureDepthChainProbe")?;
    let mut app = CaptureDepthChainProbe::new();
    let input = Interaction::default();
    let compare = |aot: &mut Renderer,
                   interpreted: &mut Renderer,
                   app: &CaptureDepthChainProbe|
     -> Result<Snapshot, Box<dyn std::error::Error>> {
        let generated = aot.snapshot(&app.render_shared(), 240, 96, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 240, 96, 1.0, &input)?;
        assert_eq!(generated.rgba, dynamic.rgba);
        assert_eq!(
            aot.scene_draw_stats().scene_capture_passes,
            interpreted.scene_draw_stats().scene_capture_passes
        );
        Ok(generated)
    };
    let assert_occluded = |frame: &Snapshot| {
        assert_eq!(pixel(frame, 24, 24), [0, 0, 0, 255]);
        assert_eq!(pixel(frame, 16, 24), [255, 0, 0, 255]);
        assert_eq!(pixel(frame, 72, 24), [128, 128, 128, 255]);
        assert_eq!(pixel(frame, 64, 24), [128, 128, 255, 255]);
        assert_eq!(pixel(frame, 216, 24), [0, 0, 0, 255]);
        assert_eq!(pixel(frame, 208, 24), [0, 255, 0, 255]);
        assert_eq!(
            pixel(frame, 168, 24),
            pixel(frame, 120, 24),
            "retained upstream depth at the blocker"
        );
        assert_ne!(
            pixel(frame, 160, 24),
            pixel(frame, 112, 24),
            "new depth outside the blocker"
        );
        assert_eq!(
            pixel(frame, 24, 72),
            pixel(frame, 120, 24),
            "depth-only relay used the source"
        );
        assert_eq!(
            pixel(frame, 1, 49),
            pixel(frame, 97, 1),
            "relay preserves the clear pixel"
        );
        assert_eq!(pixel(frame, 72, 72), [0, 255, 0, 255]);
        assert_eq!(
            pixel(frame, 49, 49),
            [0, 0, 0, 255],
            "the relayed clear marker must still be invalid for unprojection"
        );
    };

    let separate = compare(&mut aot, &mut interpreted, &app)?;
    assert_occluded(&separate);
    let first = aot.scene_draw_stats();
    assert_eq!(first.scene_capture_passes, 5);
    assert_eq!(first.scene_capture_composite_draws, 4);
    assert_eq!(first.scene_capture_mrt_passes, 0);
    assert_eq!(
        compare(&mut aot, &mut interpreted, &app)?.rgba,
        separate.rgba
    );
    assert_eq!(
        aot.scene_draw_stats().scene_capture_passes,
        first.scene_capture_passes
    );

    app.set_combined(true);
    instance.set("combined", Value::Bool(true))?;
    let combined = compare(&mut aot, &mut interpreted, &app)?;
    assert!(
        combined.rgba == separate.rgba,
        "merged and separate captures differ"
    );
    let combined_stats = aot.scene_draw_stats();
    assert!(combined_stats.scene_capture_mrt_passes > first.scene_capture_mrt_passes);
    assert!(
        combined_stats.scene_capture_passes - first.scene_capture_passes < 3,
        "color and geometry with the same input depth should share a pass"
    );

    app.set_shared_depth(false);
    instance.set("shared-depth", Value::Bool(false))?;
    let independent = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(pixel(&independent, 24, 24), [255, 0, 0, 255]);
    assert_eq!(pixel(&independent, 72, 24), [128, 128, 255, 255]);
    assert_eq!(pixel(&independent, 216, 24), [0, 255, 0, 255]);
    assert_ne!(pixel(&independent, 168, 24), pixel(&independent, 120, 24));

    app.set_shared_depth(true);
    instance.set("shared-depth", Value::Bool(true))?;
    app.set_mismatched(true);
    instance.set("mismatched", Value::Bool(true))?;
    let mismatched = compare(&mut aot, &mut interpreted, &app)?;
    for x in [24, 72, 168, 216] {
        assert_eq!(pixel(&mismatched, x, 24), pixel(&independent, x, 24));
    }

    app.set_mismatched(false);
    instance.set("mismatched", Value::Bool(false))?;
    app.set_reverse_depth(true);
    instance.set("reverse-depth", Value::Bool(true))?;
    assert_occluded(&compare(&mut aot, &mut interpreted, &app)?);
    Ok(())
}

#[test]
fn published_color_and_depth_seed_a_viewport_and_a_forward_capture()
-> Result<(), Box<dyn std::error::Error>> {
    use published_capture_ui::CrossViewCompositeProbe;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Value;

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("CrossViewCompositeProbe")?;
    let mut app = CrossViewCompositeProbe::new();
    let input = Interaction::default();
    let compare = |aot: &mut Renderer,
                   interpreted: &mut Renderer,
                   app: &CrossViewCompositeProbe|
     -> Result<Snapshot, Box<dyn std::error::Error>> {
        let generated = aot.snapshot(&app.render_shared(), 192, 48, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 192, 48, 1.0, &input)?;
        assert!(
            generated.rgba == dynamic.rgba,
            "cross-viewport composition differs between backends"
        );
        assert_eq!(
            aot.scene_draw_stats().scene_capture_passes,
            interpreted.scene_draw_stats().scene_capture_passes
        );
        Ok(generated)
    };
    let seeded = compare(&mut aot, &mut interpreted, &app)?;
    for x in [24, 72, 120] {
        assert_eq!(pixel(&seeded, x, 24), [0, 0, 255, 255]);
    }
    for x in [16, 64] {
        assert_eq!(pixel(&seeded, x, 24), [255, 0, 0, 255]);
    }
    assert_eq!(pixel(&seeded, 168, 24), [128, 128, 128, 255]);
    let first = aot.scene_draw_stats();
    assert_eq!(first.scene_capture_passes, 2, "one pass per named producer");
    assert_eq!(first.scene_capture_mrt_passes, 2);
    assert_eq!(
        first.scene_capture_sample_resolves, 0,
        "composition can load the raw depth directly"
    );
    assert_eq!(compare(&mut aot, &mut interpreted, &app)?.rgba, seeded.rgba);
    assert_eq!(
        aot.scene_draw_stats().scene_capture_passes,
        first.scene_capture_passes
    );
    assert_eq!(
        aot.scene_draw_stats().viewport_renders,
        first.viewport_renders
    );

    app.set_cycle(true);
    instance.set("cycle", Value::Bool(true))?;
    let cyclic = compare(&mut aot, &mut interpreted, &app)?;
    assert!(
        cyclic.rgba == seeded.rgba,
        "a back edge must not use a previous-frame attachment"
    );
    app.set_cycle(false);
    instance.set("cycle", Value::Bool(false))?;

    app.set_blocker_color(Color(0x00ff00ff));
    instance.set("blocker-color", Value::Color(Color(0x00ff00ff)))?;
    let reloaded = compare(&mut aot, &mut interpreted, &app)?;
    for x in [24, 72, 120] {
        assert_eq!(
            pixel(&reloaded, x, 24),
            [0, 255, 0, 255],
            "updated color at {x}"
        );
    }
    assert_eq!(
        aot.scene_draw_stats().scene_capture_passes,
        first.scene_capture_passes + 2
    );

    app.set_shared_depth(false);
    instance.set("shared-depth", Value::Bool(false))?;
    let color_only = compare(&mut aot, &mut interpreted, &app)?;
    for x in [24, 72] {
        assert_eq!(pixel(&color_only, x, 24), [255, 0, 0, 255]);
    }
    assert_eq!(pixel(&color_only, 168, 24), [128, 128, 255, 255]);
    assert_eq!(pixel(&color_only, 120, 24), [0, 255, 0, 255]);

    app.set_shared_depth(true);
    instance.set("shared-depth", Value::Bool(true))?;
    app.set_mismatched(true);
    instance.set("mismatched", Value::Bool(true))?;
    let mismatched = compare(&mut aot, &mut interpreted, &app)?;
    for x in [24, 72, 120, 168] {
        assert_eq!(pixel(&mismatched, x, 24), pixel(&color_only, x, 24));
    }
    app.set_mismatched(false);
    instance.set("mismatched", Value::Bool(false))?;
    app.set_producer_enabled(false);
    instance.set("producer-enabled", Value::Bool(false))?;
    let missing = compare(&mut aot, &mut interpreted, &app)?;
    for x in [24, 72] {
        assert_eq!(pixel(&missing, x, 24), [255, 0, 0, 255]);
    }
    assert_eq!(pixel(&missing, 120, 24), [17, 34, 51, 255]);
    Ok(())
}

#[test]
fn named_depth_stencil_routes_local_and_published_inputs() -> Result<(), Box<dyn std::error::Error>>
{
    use published_capture_ui::NamedDepthStencilProbe;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Value;

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("NamedDepthStencilProbe")?;
    let mut app = NamedDepthStencilProbe::new();
    let input = Interaction::default();
    let counts = |renderer: &Renderer| {
        let stats = renderer.scene_draw_stats();
        [
            stats.scene_capture_passes,
            stats.scene_capture_stencil_reuses,
            stats.scene_capture_stencil_copies,
        ]
    };
    let mut compare = |app: &NamedDepthStencilProbe| -> Result<_, Box<dyn std::error::Error>> {
        let generated = aot.snapshot(&app.render_shared(), 384, 90, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 384, 90, 1.0, &input)?;
        assert_eq!(generated.rgba, dynamic.rgba);
        assert_eq!(counts(&aot), counts(&interpreted));
        Ok((generated, counts(&aot)))
    };

    let background = [17, 34, 51, 255];
    let black = [0, 0, 0, 255];
    let paint = [255, 204, 0, 255];
    let (initial, work) = compare(&app)?;
    let gray = pixel(&initial, 24, 24);
    assert!(
        gray[0] > 0 && gray[0] < 255 && gray[0] == gray[1] && gray[1] == gray[2],
        "{gray:?}"
    );
    for x in [72, 120] {
        assert_eq!(pixel(&initial, x, 24), [0, 255, 0, 255]);
    }
    for x in [168, 216] {
        assert_eq!(pixel(&initial, x, 24), paint);
        assert_eq!(pixel(&initial, x + 14, 24), black);
    }
    for x in [264, 312] {
        assert_eq!(pixel(&initial, x, 24), black);
        assert_eq!(pixel(&initial, x + 14, 24), paint);
    }
    assert_eq!(pixel(&initial, 360, 24), background);
    assert_eq!(work[1..], [2, 0]);
    let (retained, retained_work) = compare(&app)?;
    assert_eq!(retained.rgba, initial.rgba);
    assert_eq!(retained_work, work);

    app.set_rename_depth(true);
    instance.set("rename-depth", Value::Bool(true))?;
    let (missing_depth, _) = compare(&app)?;
    assert_eq!(pixel(&missing_depth, 24, 24), background);
    for x in [72, 120] {
        assert_eq!(pixel(&missing_depth, x, 24), black);
    }
    for x in [168, 216, 264, 312] {
        assert_eq!(pixel(&missing_depth, x, 24), paint);
    }

    app.set_rename_stencil(true);
    instance.set("rename-stencil", Value::Bool(true))?;
    let (missing_stencil, _) = compare(&app)?;
    for x in [168, 216] {
        assert_eq!(pixel(&missing_stencil, x, 24), black);
    }
    assert_eq!(pixel(&missing_stencil, 360, 24), background);
    app.set_rename_depth(false);
    app.set_rename_stencil(false);
    instance.set("rename-depth", Value::Bool(false))?;
    instance.set("rename-stencil", Value::Bool(false))?;
    assert_eq!(compare(&app)?.0.rgba, initial.rgba);
    Ok(())
}

#[test]
fn published_stencil_is_reused_for_reads_and_copied_for_writes()
-> Result<(), Box<dyn std::error::Error>> {
    use published_capture_ui::CrossViewStencilProbe;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Value;

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("CrossViewStencilProbe")?;
    let mut app = CrossViewStencilProbe::new();
    let input = Interaction::default();
    let counts = |renderer: &Renderer| {
        let stats = renderer.scene_draw_stats();
        [
            stats.scene_capture_passes,
            stats.scene_capture_stencil_reuses,
            stats.scene_capture_stencil_copies,
        ]
    };
    let compare = |aot: &mut Renderer,
                   interpreted: &mut Renderer,
                   app: &CrossViewStencilProbe|
     -> Result<Snapshot, Box<dyn std::error::Error>> {
        let generated = aot.snapshot(&app.render_shared(), 192, 48, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 192, 48, 1.0, &input)?;
        assert!(
            generated.rgba == dynamic.rgba,
            "published stencil differs between backends"
        );
        assert_eq!(counts(aot), counts(interpreted));
        Ok(generated)
    };

    let masked = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(pixel(&masked, 24, 24), [255, 0, 0, 255]);
    assert_eq!(pixel(&masked, 72, 24), [255, 0, 0, 255]);
    assert_eq!(pixel(&masked, 16, 24), [0, 0, 0, 255]);
    assert_eq!(pixel(&masked, 64, 24), [16, 24, 32, 255]);
    assert_eq!(pixel(&masked, 120, 24), [17, 34, 51, 255]);
    assert_eq!(pixel(&masked, 168, 24), [0, 255, 0, 255]);
    assert_eq!(
        counts(&aot),
        [3, 2, 0],
        "read-only consumers use the same stencil"
    );
    assert_eq!(compare(&mut aot, &mut interpreted, &app)?.rgba, masked.rgba);
    assert_eq!(counts(&aot), [3, 2, 0]);

    app.set_mutate(true);
    instance.set("mutate", Value::Bool(true))?;
    let modified = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(pixel(&modified, 24, 24), [255, 0, 0, 255]);
    assert_eq!(
        pixel(&modified, 72, 24),
        [255, 0, 0, 255],
        "the writable pass must not erase the source mask"
    );
    assert_eq!(pixel(&modified, 64, 24), [34, 51, 68, 255]);
    assert_eq!(counts(&aot), [5, 3, 1]);

    app.set_mask_x(0.8);
    instance.set("mask-x", Value::Float(0.8))?;
    let moved = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(pixel(&moved, 24, 24), [0, 0, 0, 255]);
    assert_eq!(pixel(&moved, 72, 24), [34, 51, 68, 255]);
    assert_eq!(pixel(&moved, 34, 24), [255, 0, 0, 255]);
    assert_eq!(pixel(&moved, 82, 24), [255, 0, 0, 255]);
    assert_eq!(counts(&aot), [8, 4, 2]);

    app.set_mask_scale(0.5);
    instance.set("mask-scale", Value::Float(0.5))?;
    let mismatched = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(pixel(&mismatched, 34, 24), [0, 0, 0, 255]);
    assert_eq!(pixel(&mismatched, 82, 24), [34, 51, 68, 255]);
    assert_eq!(
        counts(&aot),
        [11, 4, 2],
        "a different-sized stencil falls back to the local clear"
    );

    app.set_use_mask(false);
    instance.set("use-mask", Value::Bool(false))?;
    app.set_mask_x(-0.8);
    instance.set("mask-x", Value::Float(-0.8))?;
    assert_eq!(
        compare(&mut aot, &mut interpreted, &app)?.rgba,
        mismatched.rgba
    );
    assert_eq!(
        counts(&aot),
        [11, 4, 2],
        "sampled inputs cannot schedule a stencil-only attachment"
    );
    Ok(())
}

#[test]
fn named_capture_effects_chain_dependencies_and_write_the_terminal_target()
-> Result<(), Box<dyn std::error::Error>> {
    use published_capture_ui::NamedCaptureEffectsProbe;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Value;

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("NamedCaptureEffectsProbe")?;
    let mut app = NamedCaptureEffectsProbe::new();
    let input = Interaction::default();
    let counts = |renderer: &Renderer| {
        let stats = renderer.scene_draw_stats();
        [
            stats.scene_capture_passes,
            stats.scene_capture_mrt_passes,
            stats.scene_capture_effect_passes,
            stats.scene_capture_effect_resolves,
            stats.custom_effect_target_allocations,
        ]
    };
    let compare = |aot: &mut Renderer,
                   interpreted: &mut Renderer,
                   app: &NamedCaptureEffectsProbe|
     -> Result<Snapshot, Box<dyn std::error::Error>> {
        let generated = aot.snapshot(&app.render_shared(), 144, 48, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 144, 48, 1.0, &input)?;
        assert!(
            generated.rgba == dynamic.rgba,
            "named effects differ between backends"
        );
        assert_eq!(counts(aot), counts(interpreted));
        Ok(generated)
    };

    let initial = compare(&mut aot, &mut interpreted, &app)?;
    for x in [24, 72] {
        assert_eq!(pixel(&initial, x, 24), [0, 255, 0, 255]);
    }
    assert_eq!(
        pixel(&initial, 2, 2),
        [17, 34, 51, 255],
        "named depth buffers preserve their source projection"
    );
    assert_eq!(
        counts(&aot),
        [3, 1, 2, 0, 1],
        "the terminal pass writes directly and the unused effect is not scheduled"
    );
    assert_eq!(
        compare(&mut aot, &mut interpreted, &app)?.rgba,
        initial.rgba
    );
    assert_eq!(counts(&aot), [3, 1, 2, 0, 1]);

    app.set_tone(Color(0x0000ffff));
    instance.set("tone", Value::Color(Color(0x0000ffff)))?;
    let changed = compare(&mut aot, &mut interpreted, &app)?;
    for x in [24, 72] {
        assert_eq!(pixel(&changed, x, 24), [255, 0, 0, 255]);
    }
    assert_eq!(counts(&aot), [5, 2, 4, 0, 1]);

    app.set_half_output(true);
    instance.set("half-output", Value::Bool(true))?;
    let scaled = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(pixel(&scaled, 24, 24), [255, 0, 0, 255]);
    assert_eq!(counts(&aot), [6, 2, 6, 1, 2]);

    app.set_geometry_effect(true);
    instance.set("geometry-effect", Value::Bool(true))?;
    let geometry = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(
        pixel(&geometry, 120, 24),
        [0, 255, 0, 255],
        "an effect can also read geometry rendered by the capture"
    );
    assert_eq!(counts(&aot), [7, 2, 7, 1, 2]);
    Ok(())
}

#[test]
fn named_color_captures_run_native_stages_before_effects_and_keep_independent_caches()
-> Result<(), Box<dyn std::error::Error>> {
    use published_capture_ui::NativeCaptureExtensionProbe;
    use std::cell::RefCell;
    use xrack_renderer_wgpu::{
        RenderDevice, SceneExtensionPreColor, SceneExtensionRender, SceneExtensionStage,
        SceneRenderExtension, register_scene_extension,
    };
    use xrack_runtime::Value;

    struct Pre(Rc<Cell<usize>>);
    impl SceneRenderExtension for Pre {
        fn stage(&self) -> SceneExtensionStage {
            SceneExtensionStage::PreColor
        }

        fn render_pre_color(&self, ctx: SceneExtensionPreColor<'_, '_>) -> Result<(), String> {
            assert_eq!(ctx.frame.size, [32, 32]);
            assert_eq!(ctx.color_formats.len(), 1);
            assert_eq!(ctx.sample_count, 1);
            let [r, g, b] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]][self.0.get()];
            let shader = ctx.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack native capture color test"),
                source: wgpu::ShaderSource::Wgsl(
                    format!(
                        r#"
                        @vertex fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {{
                            let points = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
                            return vec4(points[index], 0.5, 1.0);
                        }}
                        @fragment fn fragment() -> @location(0) vec4<f32> {{
                            return vec4({r:.1}, {g:.1}, {b:.1}, 1.0);
                        }}
                        "#
                    ).into(),
                ),
            });
            let pipeline = ctx
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("XRack native capture color pipeline"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vertex"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: ctx.depth_format,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::Always),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fragment"),
                        compilation_options: Default::default(),
                        targets: &[Some(ctx.color_formats[0].into())],
                    }),
                    multiview_mask: None,
                    cache: None,
                });
            ctx.pass.set_pipeline(&pipeline);
            ctx.pass.draw(0..3, 0..1);
            Ok(())
        }
    }

    type Calls = Rc<RefCell<Vec<(String, i64)>>>;
    struct Post {
        step: Rc<Cell<usize>>,
        calls: Calls,
    }
    impl SceneRenderExtension for Post {
        fn needs_depth(&self) -> bool {
            true
        }

        fn render(&self, ctx: SceneExtensionRender<'_>) -> Result<(), String> {
            let name = ctx.frame.capture_name.ok_or("expected a named capture")?;
            let expected_view = match name {
                "native" => "source",
                "local" => "local",
                _ => panic!("undemanded extension ran in {name}"),
            };
            assert_eq!(ctx.frame.viewport_id, Some(expected_view));
            assert_eq!(
                ctx.depth
                    .ok_or("named capture depth was not retained")?
                    .sample_count,
                1
            );
            self.calls
                .borrow_mut()
                .push((name.into(), ctx.frame.revision));
            if self.step.get() == 0 || (name == "native" && self.step.get() == 1) {
                ctx.frame.request_redraw();
            }
            Ok(())
        }
    }

    let step = Rc::new(Cell::new(0));
    let calls = Calls::default();
    let pre = register_scene_extension("custom-render-test/capture-pre", Pre(step.clone()))?;
    let _post = register_scene_extension(
        "custom-render-test/capture-post",
        Post {
            step: step.clone(),
            calls: calls.clone(),
        },
    )?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    let mut app = NativeCaptureExtensionProbe::new();
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("NativeCaptureExtensionProbe")?;
    let input = Interaction::default();
    let mut compare = |app: &NativeCaptureExtensionProbe,
                       expected: &[(&str, i64)],
                       colors: [[u8; 4]; 2],
                       animated: bool,
                       viewport_draws: u64|
     -> Result<(), Box<dyn std::error::Error>> {
        calls.borrow_mut().clear();
        let before = aot.scene_draw_stats().viewport_renders;
        let compiled = aot.snapshot(&app.render_shared(), 128, 32, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 128, 32, 1.0, &input)?;
        assert_eq!(
            aot.scene_draw_stats().viewport_renders - before,
            viewport_draws
        );
        assert_eq!(
            aot.scene_draw_stats().viewport_renders,
            interpreted.scene_draw_stats().viewport_renders
        );
        assert_eq!(compiled.rgba, dynamic.rgba);
        assert_eq!(aot.needs_redraw(), animated);
        assert_eq!(interpreted.needs_redraw(), animated);
        assert_eq!(pixel(&compiled, 16, 16), colors[0]);
        assert_eq!(pixel(&compiled, 48, 16), colors[1]);
        assert_eq!(pixel(&compiled, 80, 16), [34, 68, 85, 255]);
        assert_eq!(pixel(&compiled, 112, 16), [51, 85, 119, 255]);
        assert_eq!(
            calls
                .borrow()
                .iter()
                .map(|(name, revision)| (name.as_str(), *revision))
                .collect::<Vec<_>>(),
            expected.repeat(2)
        );
        Ok(())
    };
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let blue = [0, 0, 255, 255];
    let both = [("native", 0), ("local", 0)];
    compare(&app, &both, [blue, red], true, 2)?;
    step.set(1);
    compare(&app, &both, [red, green], true, 1)?;
    step.set(2);
    compare(&app, &[("native", 0)], [green, green], false, 0)?;
    compare(&app, &[], [green, green], false, 0)?;
    pre.invalidate();
    compare(&app, &both, [green, blue], false, 1)?;
    app.set_revision(4);
    instance.set("revision", Value::Int(4))?;
    compare(&app, &[("native", 4)], [green, blue], false, 1)?;
    Ok(())
}

#[test]
fn native_extensions_sample_named_attachments_with_transitive_invalidation()
-> Result<(), Box<dyn std::error::Error>> {
    use published_capture_ui::NativeCaptureInputProbe;
    use xrack_layout::{Size, StackTransitions};
    use xrack_renderer_wgpu::{
        RenderDevice, SceneExtensionAttachment as Attachment, SceneExtensionCaptureInput as Input,
        SceneExtensionPrepare, SceneExtensionRender, SceneRenderExtension,
        register_scene_extension,
    };
    use xrack_runtime::Value;

    const TINT: Input = Input {
        name: "tint",
        attachment: Attachment::Color,
    };
    const DERIVED: Input = Input {
        name: "derived",
        attachment: Attachment::Color,
    };
    const NORMAL: Input = Input {
        name: "capture:native-input-mask/geometry/normal-roughness",
        attachment: Attachment::NormalRoughness,
    };
    const DEPTH: Input = Input {
        name: "capture:native-input-mask/geometry/depth",
        attachment: Attachment::Depth,
    };

    struct Sample {
        capture: bool,
        prepared: Rc<Cell<u32>>,
    }
    impl SceneRenderExtension for Sample {
        fn capture_inputs(&self) -> &'static [Input] {
            if self.capture {
                &[TINT, NORMAL, DERIVED]
            } else {
                &[DERIVED, DEPTH]
            }
        }

        fn prepare(&self, ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
            let frame = ctx.frame;
            assert_eq!(frame.viewport_id, Some("consumer"));
            if self.capture {
                assert_eq!(frame.capture_name, Some("derived"));
                assert!(frame.capture(TINT).is_some());
                assert!(
                    frame.capture(DERIVED).is_none(),
                    "self-read is a feedback edge"
                );
            } else {
                assert_eq!(frame.capture_name, None);
                assert!(frame.capture(DERIVED).is_some());
                assert!(
                    frame.capture(TINT).is_none(),
                    "input was declared by a different extension"
                );
                if let Some(depth) = frame.capture(DEPTH) {
                    assert_eq!(depth.view.texture().size().width, 32);
                    assert!(depth.inverse_view_projection.is_some());
                }
            }
            self.prepared.set(self.prepared.get() + 1);
            Ok(())
        }

        fn render(&self, mut ctx: SceneExtensionRender<'_>) -> Result<(), String> {
            let source = ctx
                .frame
                .capture(if self.capture { TINT } else { DERIVED })
                .ok_or("upstream color attachment was not prepared")?;
            let auxiliary = ctx.frame.capture(if self.capture { NORMAL } else { DEPTH });
            let green = if self.capture && auxiliary.is_some() {
                "extra.z"
            } else {
                "base.g"
            };
            let blue = if !self.capture && auxiliary.is_some() {
                "max(base.b, select(0.0, 1.0, extra.r < 0.99))"
            } else {
                "base.b"
            };
            let shader = ctx.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("named scene input test"),
                source: wgpu::ShaderSource::Wgsl(format!(r#"
                    @group(0) @binding(0) var source: texture_2d<f32>;
                    @group(0) @binding(1) var auxiliary: texture_2d<f32>;
                    @vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {{
                        let positions = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
                        return vec4(positions[i], 0.0, 1.0);
                    }}
                    @fragment fn fragment() -> @location(0) vec4<f32> {{
                        let base = textureLoad(source, vec2<i32>(textureDimensions(source) / 2u), 0);
                        let extra = textureLoad(auxiliary, vec2<i32>(textureDimensions(auxiliary) / 2u), 0);
                        return vec4(base.r, {green}, {blue}, 1.0);
                    }}
                "#).into()),
            });
            let layout = ctx
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: None,
                    entries: &[0, 1].map(|binding| wgpu::BindGroupLayoutEntry {
                        binding,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    }),
                });
            let pipeline_layout =
                ctx.device
                    .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: None,
                        bind_group_layouts: &[Some(&layout)],
                        immediate_size: 0,
                    });
            let pipeline = ctx
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: None,
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vertex"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fragment"),
                        compilation_options: Default::default(),
                        targets: &[Some(ctx.color_format.into())],
                    }),
                    multiview_mask: None,
                    cache: None,
                });
            let bindings = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(
                            auxiliary.map_or(source.view, |input| input.view),
                        ),
                    },
                ],
            });
            let mut pass = ctx.begin_color_pass();
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.draw(0..3, 0..1);
            Ok(())
        }
    }

    let prepared = Rc::new(Cell::new(0));
    let _derived = register_scene_extension(
        "custom-render-test/produce-attachment",
        Sample {
            capture: true,
            prepared: prepared.clone(),
        },
    )?;
    let main = register_scene_extension(
        "custom-render-test/read-attachments",
        Sample {
            capture: false,
            prepared: prepared.clone(),
        },
    )?;
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("NativeCaptureInputProbe")?;
    let mut app = NativeCaptureInputProbe::new();
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    aot.set_window_damage_forced(true);
    let surface = aot.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("XRack native attachment consumer window"),
        size: wgpu::Extent3d {
            width: 96,
            height: 32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let input = Interaction::default();
    let mut check = |app: &NativeCaptureInputProbe,
                     expected: [u8; 4],
                     calls: u32|
     -> Result<(), Box<dyn std::error::Error>> {
        let before = prepared.get();
        let scene = app.render_shared();
        let layout = Rc::new(aot.layout_with_input(&scene, Size::new(96., 32.), &input));
        aot.draw_window_prepared(
            &scene,
            &layout,
            &surface,
            1.0,
            &input,
            &StackTransitions::default(),
        )?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 96, 32, 1.0, &input)?;
        assert_eq!(gpu_readback::read_texture(&aot, &surface)?, dynamic.rgba);
        assert_eq!(pixel(&dynamic, 16, 16), expected);
        assert_eq!(pixel(&dynamic, 80, 16), [51, 85, 119, 255]);
        assert_eq!(aot.scene_draw_stats().scene_capture_sample_resolves, 0);
        assert_eq!(prepared.get() - before, 2 * calls);
        Ok(())
    };

    check(&app, [255, 255, 255, 255], 2)?;
    check(&app, [255, 255, 255, 255], 0)?;
    app.set_mask_enabled(false);
    instance.set("mask-enabled", Value::Bool(false))?;
    check(&app, [255, 0, 0, 255], 2)?;
    app.set_tint(Color(0x0000ffff));
    instance.set("tint", Value::Color(Color(0x0000ffff)))?;
    check(&app, [0, 0, 255, 255], 2)?;
    check(&app, [0, 0, 255, 255], 0)?;
    drop(main);
    check(&app, [17, 34, 51, 255], 0)?;
    Ok(())
}

#[test]
fn native_model_takeover_commits_with_compatible_captures_and_restores_on_failure()
-> Result<(), Box<dyn std::error::Error>> {
    use capture_model_outline_ui::ViewportModelRoutingDemo;
    use xrack_renderer_wgpu::{
        RenderDevice, SceneExtensionAttachment as Attachment, SceneExtensionCaptureInput as Input,
        SceneExtensionPrepare, SceneRenderExtension, register_scene_extension,
    };
    use xrack_runtime::Value;

    const COLOR: Input = Input {
        name: "replacement",
        attachment: Attachment::Color,
    };
    const DEPTH: Input = Input {
        name: "replacement",
        attachment: Attachment::Depth,
    };
    #[derive(Clone, Copy)]
    enum Mode {
        Replace,
        FailAfterRequest,
        TakeOnly,
    }
    struct Router {
        mode: Rc<Cell<Mode>>,
        prepared: Rc<Cell<usize>>,
    }
    impl SceneRenderExtension for Router {
        fn capture_inputs(&self) -> &'static [Input] {
            &[COLOR, DEPTH]
        }

        fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
            let scene = ctx.frame.model.ok_or("missing source scene")?;
            let selected = scene.node_reference(1);
            assert!(!selected.is_empty());
            self.prepared.set(self.prepared.get() + 1);
            match self.mode.get() {
                Mode::TakeOnly => ctx.take_models(vec![selected], true),
                Mode::Replace | Mode::FailAfterRequest => {
                    let depth = (ctx.frame.revision & 1 != 0).then_some(DEPTH);
                    ctx.replace_models_with_capture(vec![selected], true, COLOR, depth)?;
                    if matches!(self.mode.get(), Mode::FailAfterRequest) {
                        return Err("deliberate test prepare failure".into());
                    }
                    Ok(())
                }
            }
        }
    }

    const SOURCE: &str = "examples/puzzle3d/capture_model_outline.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../examples/puzzle3d/capture_model_outline.xr"),
        SOURCE,
        Default::default(),
    )?;
    let instance = Program::from_module(&preview.module)?.create("ViewportModelRoutingDemo")?;
    let mut app = ViewportModelRoutingDemo::new();
    app.set_native_routing(true);
    app.set_show_replacement(true);
    instance.set("native-routing", Value::Bool(true))?;
    instance.set("show-replacement", Value::Bool(true))?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    let input = Interaction::default();
    let mut frame = |app: &ViewportModelRoutingDemo| -> Result<_, Box<dyn std::error::Error>> {
        let native = aot.snapshot(&app.render_shared(), 180, 140, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 180, 140, 1.0, &input)?;
        assert_eq!(native.rgba, dynamic.rgba);
        let colors = [15, 57, 70, 88, 114]
            .map(|x| <[u8; 4]>::try_from(pixel(&native, x, 50)).expect("RGBA pixel"));
        let stats = aot.scene_draw_stats();
        assert_eq!(
            stats.scene_capture_passes,
            interpreted.scene_draw_stats().scene_capture_passes
        );
        Ok((colors, stats))
    };

    let (original, first) = frame(&app)?;
    assert_eq!(first.scene_capture_passes, 0);
    assert_eq!(original[1], original[3]);
    let mode = Rc::new(Cell::new(Mode::Replace));
    let prepared = Rc::new(Cell::new(0));
    let registered = register_scene_extension(
        "xrack/demo-model-router",
        Router {
            mode: mode.clone(),
            prepared: prepared.clone(),
        },
    )?;
    let (replacement, captured) = frame(&app)?;
    assert_eq!(replacement[1], original[0]);
    assert_eq!(replacement[3], replacement[2]);
    assert_ne!(replacement[3], original[3]);
    assert_eq!(replacement[4], original[4]);
    assert!(captured.scene_capture_composite_draws > first.scene_capture_composite_draws);
    assert_eq!(prepared.get(), 2);
    assert_eq!(frame(&app)?.1.viewport_renders, captured.viewport_renders);
    assert_eq!(
        prepared.get(),
        2,
        "the clean viewport reuses the committed result"
    );

    mode.set(Mode::FailAfterRequest);
    registered.invalidate();
    let (failed, reused) = frame(&app)?;
    assert_eq!(failed, original);
    assert_eq!(reused.scene_capture_passes, captured.scene_capture_passes);
    assert_eq!(
        reused.scene_capture_composite_draws,
        captured.scene_capture_composite_draws
    );

    mode.set(Mode::Replace);
    registered.invalidate();
    app.set_show_replacement(false);
    instance.set("show-replacement", Value::Bool(false))?;
    assert_eq!(
        frame(&app)?.0,
        original,
        "missing captures keep the built-in draw"
    );
    app.set_show_replacement(true);
    instance.set("show-replacement", Value::Bool(true))?;
    app.set_foreign_capture_camera(true);
    instance.set("foreign-capture-camera", Value::Bool(true))?;
    assert_eq!(
        frame(&app)?.0,
        original,
        "a foreign depth projection cannot take over"
    );
    app.set_foreign_capture_camera(false);
    instance.set("foreign-capture-camera", Value::Bool(false))?;
    assert_eq!(frame(&app)?.0, replacement);

    mode.set(Mode::TakeOnly);
    registered.invalidate();
    assert_eq!(
        frame(&app)?.0,
        [
            original[0],
            original[0],
            original[0],
            original[4],
            original[4]
        ]
    );
    drop(registered);
    assert_eq!(frame(&app)?.0, original);
    Ok(())
}

#[test]
fn native_mesh_redraw_shares_geometry_and_depth_without_a_capture()
-> Result<(), Box<dyn std::error::Error>> {
    use capture_model_outline_ui::ViewportModelRoutingDemo;
    use xrack_renderer_wgpu::{
        RenderDevice, SceneExtensionPrepare, SceneRenderExtension, register_scene_extension,
    };
    use xrack_runtime::{Value, scene_effect::CapturePipelineState};

    struct Redraw(Rc<Cell<bool>>);
    impl SceneRenderExtension for Redraw {
        fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
            let model = ctx.frame.model.ok_or("missing source model")?;
            let names = vec![model.node_reference(1)];
            let state = CapturePipelineState {
                depth_write: Some(ctx.frame.revision & 1 != 0),
                color_write_mask: 0b1110,
                ..Default::default()
            };
            ctx.draw_opaque_models(names.clone(), true, state)?;
            ctx.take_models(names, true)?;
            if self.0.get() {
                return Err("deliberate redraw rejection".into());
            }
            Ok(())
        }
    }

    const SOURCE: &str = "examples/puzzle3d/capture_model_outline.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../examples/puzzle3d/capture_model_outline.xr"),
        SOURCE,
        Default::default(),
    )?;
    let instance = Program::from_module(&preview.module)?.create("ViewportModelRoutingDemo")?;
    let mut app = ViewportModelRoutingDemo::new();
    app.set_native_routing(true);
    instance.set("native-routing", Value::Bool(true))?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    let input = Interaction::default();
    let mut frame = |app: &ViewportModelRoutingDemo| -> Result<_, Box<dyn std::error::Error>> {
        let native = aot.snapshot(&app.render_shared(), 180, 140, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 180, 140, 1.0, &input)?;
        assert_eq!(native.rgba, dynamic.rgba);
        let colors = [15, 57, 70, 88, 114]
            .map(|x| <[u8; 4]>::try_from(pixel(&native, x, 50)).expect("RGBA pixel"));
        let stats = aot.scene_draw_stats();
        assert_eq!(
            stats.scene_capture_passes, 0,
            "redraw stays in the main pass"
        );
        assert_eq!(stats.scene_capture_bytes_allocated, 0);
        Ok((
            colors,
            [
                aot.scene_mesh_uploads(),
                aot.scene_instance_uploads(),
                stats.color_compaction_uploads,
            ],
            stats.viewport_renders,
        ))
    };

    let (original, uploads, _) = frame(&app)?;
    let failed = Rc::new(Cell::new(false));
    let registration = register_scene_extension("xrack/demo-model-router", Redraw(failed.clone()))?;
    let (redrawn, after, frames) = frame(&app)?;
    let [_, green, blue, alpha] = original[1];
    let expected = [original[0][0], green, blue, alpha];
    assert_eq!(
        redrawn,
        [original[0], expected, expected, expected, original[4]]
    );
    assert_eq!(after, uploads);
    assert_eq!(frame(&app)?.2, frames);

    app.set_share_depth(false);
    instance.set("share-depth", Value::Bool(false))?;
    let (without_depth, after, _) = frame(&app)?;
    assert_eq!(
        without_depth,
        [original[0], expected, expected, original[4], original[4]]
    );
    assert_eq!(after, uploads);

    failed.set(true);
    registration.invalidate();
    assert_eq!(frame(&app)?.0, original);
    drop(registration);
    assert_eq!(frame(&app)?.0, original);
    Ok(())
}

#[test]
fn native_material_redraw_rebinds_shading_without_rebuilding_geometry()
-> Result<(), Box<dyn std::error::Error>> {
    use capture_model_outline_ui::ViewportModelRoutingDemo;
    use std::sync::Arc;
    use xrack_renderer_wgpu::{
        RenderDevice, SceneExtensionAttachment as Attachment, SceneExtensionCaptureInput as Input,
        SceneExtensionMaterial, SceneExtensionPrepare, SceneRenderExtension,
        register_scene_extension,
    };
    use xrack_runtime::{
        Value,
        material_shader::MaterialHooks,
        scene_effect::{BufferInputDefinition, BufferSampling},
        scene3d::SceneMaterial,
    };

    const FEED: Input = Input {
        name: "replacement",
        attachment: Attachment::Color,
    };
    struct Repaint {
        solid: Arc<SceneExtensionMaterial>,
        sampled: Arc<SceneExtensionMaterial>,
        sample: Rc<Cell<bool>>,
    }
    impl SceneRenderExtension for Repaint {
        fn capture_inputs(&self) -> &'static [Input] {
            &[FEED]
        }

        fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
            let model = ctx.frame.model.ok_or("missing source model")?;
            let names = vec![model.node_reference(1)];
            let material = if self.sample.get() {
                &self.sampled
            } else {
                &self.solid
            };
            ctx.draw_opaque_models_with_material(
                names.clone(),
                true,
                Default::default(),
                material.clone(),
            )?;
            ctx.take_models(names, true)
        }
    }

    const SOURCE: &str = "examples/puzzle3d/capture_model_outline.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../examples/puzzle3d/capture_model_outline.xr"),
        SOURCE,
        Default::default(),
    )?;
    let instance = Program::from_module(&preview.module)?.create("ViewportModelRoutingDemo")?;
    let mut app = ViewportModelRoutingDemo::new();
    app.set_native_routing(true);
    instance.set("native-routing", Value::Bool(true))?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    let input = Interaction::default();
    let mut frame = |app: &ViewportModelRoutingDemo| -> Result<_, Box<dyn std::error::Error>> {
        let native = aot.snapshot(&app.render_shared(), 180, 140, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 180, 140, 1.0, &input)?;
        assert_eq!(native.rgba, dynamic.rgba);
        let colors =
            [70, 88, 114].map(|x| <[u8; 4]>::try_from(pixel(&native, x, 50)).expect("RGBA pixel"));
        Ok((
            colors,
            [aot.scene_mesh_uploads(), aot.scene_instance_uploads()],
            aot.scene_draw_stats(),
        ))
    };

    let (original, uploads, _) = frame(&app)?;
    let solid = SceneExtensionMaterial::new(SceneMaterial {
        base_color: Some(Color(0xf4c45aff)),
        unlit: Some(true),
        ..Default::default()
    });
    let capture_input = BufferInputDefinition {
        name: "feed".into(),
        previous_frame: false,
        texture: "",
        data: None,
        item: "",
        capture: FEED.name,
        attachment: FEED.attachment,
        color_space: "linear",
        enabled: true,
        sampling: BufferSampling::DEFAULT,
    }
    .prepare(|_| None);
    let program = MaterialHooks { surface: true, ..Default::default() }.prepare(r#"
            fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {
                var result = surface;
                result.base_color = material_texture(0u, vec2(0.5, 0.5)).rgb;
                return result;
            }
        "#);
    let sampled = SceneExtensionMaterial::new(SceneMaterial {
        unlit: Some(true),
        material_shader: Some(Some(Arc::from(program))),
        shader_textures: Some(Arc::from([capture_input])),
        ..Default::default()
    });
    let sample = Rc::new(Cell::new(false));
    let registration = register_scene_extension(
        "xrack/demo-model-router",
        Repaint {
            solid,
            sampled,
            sample: sample.clone(),
        },
    )?;
    let (recolored, after, direct) = frame(&app)?;
    assert_eq!(
        recolored,
        [[244, 196, 90, 255], [244, 196, 90, 255], original[2]]
    );
    assert_eq!(uploads, after);
    assert_eq!(direct.scene_capture_passes, 0);

    sample.set(true);
    registration.invalidate();
    assert_eq!(
        frame(&app)?.0,
        original,
        "a missing declared shader capture restores the original"
    );
    app.set_show_replacement(true);
    instance.set("show-replacement", Value::Bool(true))?;
    let (first, _, capture) = frame(&app)?;
    assert_eq!(
        first,
        [[90, 141, 244, 255], [90, 141, 244, 255], original[2]]
    );
    assert!(capture.scene_capture_passes > 0);
    assert!(capture.scene_capture_material_bindings > 0);

    app.set_replacement_tint(Color(0xfbe859ff));
    instance.set("replacement-tint", Value::Color(Color(0xfbe859ff)))?;
    let (second, _, updated) = frame(&app)?;
    assert_eq!(
        second,
        [[251, 232, 89, 255], [251, 232, 89, 255], original[2]]
    );
    assert_eq!(
        updated.scene_capture_bytes_allocated,
        capture.scene_capture_bytes_allocated
    );
    assert_eq!(
        updated.scene_capture_material_bindings,
        capture.scene_capture_material_bindings
    );
    assert_eq!(frame(&app)?.2.viewport_renders, updated.viewport_renders);
    drop(registration);
    assert_eq!(frame(&app)?.0, original);
    Ok(())
}

#[test]
fn native_capture_draws_share_geometry_and_alternate_camera_across_outputs()
-> Result<(), Box<dyn std::error::Error>> {
    use native_capture_replay_ui::NativeCaptureReplayDemo;
    use std::sync::Arc;
    use xrack_renderer_wgpu::{
        RenderDevice, SceneExtensionMaterial, SceneExtensionPrepare, SceneExtensionRender,
        SceneRenderExtension, register_scene_extension,
    };
    use xrack_runtime::{Value, scene_effect::CapturePipelineState, scene3d::SceneMaterial};

    struct Replay {
        material: Arc<SceneExtensionMaterial>,
        original_material: Rc<Cell<bool>>,
        calls: Rc<Cell<u32>>,
        fail: Rc<Cell<bool>>,
    }
    impl SceneRenderExtension for Replay {
        fn draws_capture_models(&self) -> bool {
            true
        }

        fn supports_capture_mrt(&self) -> bool {
            true
        }

        fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
            assert_eq!(ctx.frame.capture_name, Some("inspection"));
            assert_eq!(ctx.frame.camera.layer_mask(), 2);
            assert!(ctx.frame.model.is_some());
            let names = vec!["actors".into()];
            self.calls.set(self.calls.get() + 1);
            ctx.take_models(names.clone(), true)?;
            let state = CapturePipelineState {
                depth_write: self.fail.get().then_some(false),
                ..Default::default()
            };
            if self.original_material.get() {
                ctx.draw_opaque_models(names, true, state)
            } else {
                ctx.draw_opaque_models_with_material(names, true, state, self.material.clone())
            }
        }
    }

    struct ColorHook(Rc<Cell<u32>>);
    impl SceneRenderExtension for ColorHook {
        fn render(&self, context: SceneExtensionRender<'_>) -> Result<(), String> {
            assert_eq!(context.frame.capture_name, Some("inspection"));
            self.0.set(self.0.get() + 1);
            Ok(())
        }
    }

    const SOURCE: &str = "examples/puzzle3d/native_capture_replay.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../examples/puzzle3d/native_capture_replay.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("NativeCaptureReplayDemo")?;
    let mut app = NativeCaptureReplayDemo::new();
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    let input = Interaction::default();
    let mut frame = |app: &NativeCaptureReplayDemo| -> Result<_, Box<dyn std::error::Error>> {
        let native = aot.snapshot(&app.render_shared(), 200, 132, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 200, 132, 1.0, &input)?;
        assert_eq!(native.rgba, dynamic.rgba);
        let samples = [11, 50, 80, 111, 150, 180]
            .map(|x| <[u8; 4]>::try_from(pixel(&native, x, 48)).expect("RGBA pixel"));
        Ok((
            samples,
            [aot.scene_mesh_uploads(), aot.scene_instance_uploads()],
            aot.scene_draw_stats(),
            native.rgba[..200 * 96 * 4].to_vec(),
        ))
    };
    let actor = [237, 84, 58, 255];
    let gold = [244, 196, 90, 255];
    let (original, _uploads, initial, _) = frame(&app)?;
    assert_eq!(original[1], actor);
    assert_eq!(original[4], actor);

    let calls = Rc::new(Cell::new(0));
    let fail = Rc::new(Cell::new(false));
    let original_material = Rc::new(Cell::new(false));
    let registration = register_scene_extension(
        "xrack/demo-capture-replay",
        Replay {
            calls: calls.clone(),
            fail: fail.clone(),
            original_material: original_material.clone(),
            material: SceneExtensionMaterial::new(SceneMaterial {
                base_color: Some(Color(0xf4c45aff)),
                unlit: Some(true),
                ..Default::default()
            }),
        },
    )?;
    app.set_built_in_models(false);
    instance.set("built-in-models", Value::Bool(false))?;
    let (drawn, uploads, work, split_pixels) = frame(&app)?;
    assert_eq!(work.scene_capture_passes - initial.scene_capture_passes, 2);
    assert_eq!(
        work.scene_capture_geometry_draws - initial.scene_capture_geometry_draws,
        1
    );
    assert_eq!(
        drawn,
        [
            original[0],
            gold,
            original[2],
            original[3],
            gold,
            original[5]
        ]
    );
    assert_eq!(
        calls.get(),
        4,
        "one color and one shared geometry pass per backend"
    );
    assert_eq!(
        frame(&app)?.2.scene_capture_passes,
        work.scene_capture_passes
    );
    assert_eq!(calls.get(), 4, "stable frame reuses both outputs");

    registration.invalidate();
    let (again, unchanged, refreshed, _) = frame(&app)?;
    assert_eq!(again, drawn);
    assert_eq!(unchanged, uploads);
    assert_eq!(
        refreshed.scene_capture_bytes_allocated,
        work.scene_capture_bytes_allocated
    );
    assert_eq!(calls.get(), 8);

    app.set_combine_attachments(true);
    instance.set("combine-attachments", Value::Bool(true))?;
    let (merged, unchanged, merged_stats, merged_pixels) = frame(&app)?;
    assert_eq!(merged_pixels, split_pixels);
    assert_eq!(merged, drawn);
    assert_eq!(unchanged, uploads);
    assert_eq!(
        merged_stats.scene_capture_passes - refreshed.scene_capture_passes,
        1
    );
    assert_eq!(
        merged_stats.scene_capture_mrt_passes - refreshed.scene_capture_mrt_passes,
        1
    );
    assert_eq!(
        calls.get(),
        10,
        "one prepare per backend for merged outputs"
    );
    assert_eq!(
        frame(&app)?.2.scene_capture_passes,
        merged_stats.scene_capture_passes
    );
    assert_eq!(calls.get(), 10, "a clean MRT capture skips prepare");

    let color_calls = Rc::new(Cell::new(0));
    let color_hook =
        register_scene_extension("xrack/demo-capture-color", ColorHook(color_calls.clone()))?;
    let (_, _, separated, pixels) = frame(&app)?;
    assert_eq!(pixels, merged_pixels);
    assert_eq!(
        separated.scene_capture_passes - merged_stats.scene_capture_passes,
        1,
        "the new color callback can reuse the previously split geometry output"
    );
    assert_eq!(
        separated.scene_capture_mrt_passes,
        merged_stats.scene_capture_mrt_passes
    );
    assert_eq!(
        color_calls.get(),
        2,
        "each backend keeps the color callback on fallback"
    );
    registration.invalidate();
    let (_, unchanged, repainted, pixels) = frame(&app)?;
    assert_eq!(pixels, merged_pixels);
    assert_eq!(unchanged, uploads);
    assert_eq!(
        repainted.scene_capture_passes - separated.scene_capture_passes,
        2
    );
    assert_eq!(
        repainted.scene_capture_mrt_passes,
        separated.scene_capture_mrt_passes
    );
    assert_eq!(color_calls.get(), 4);
    drop(color_hook);

    app.set_alternate_camera(true);
    instance.set("alternate-camera", Value::Bool(true))?;
    let (shifted, unchanged, shifted_stats, _) = frame(&app)?;
    assert_eq!(
        shifted,
        [
            gold,
            original[0],
            original[2],
            gold,
            original[3],
            original[5]
        ]
    );
    assert_eq!(unchanged, uploads);
    assert_eq!(
        shifted_stats.scene_capture_mrt_passes - separated.scene_capture_mrt_passes,
        1
    );

    original_material.set(true);
    registration.invalidate();
    let color = Color(0x4bbdc6ff);
    app.set_actor_color(color);
    instance.set("actor-color", Value::Color(color))?;
    let (original_style, unchanged, _, _) = frame(&app)?;
    assert_eq!(original_style[0], [75, 189, 198, 255]);
    assert_eq!(original_style[3], original_style[0]);
    assert_eq!(unchanged[0], uploads[0]);

    fail.set(true);
    registration.invalidate();
    app.set_actor_color(Color(0xed543aff));
    instance.set("actor-color", Value::Color(Color(0xed543aff)))?;
    app.set_alternate_camera(false);
    instance.set("alternate-camera", Value::Bool(false))?;
    app.set_built_in_models(true);
    instance.set("built-in-models", Value::Bool(true))?;
    let (baseline, _, failed_draw, _) = frame(&app)?;
    assert_eq!(
        baseline, original,
        "an incompatible MRT draw discards the takeover"
    );
    drop(registration);
    let (declarative, _, restored, _) = frame(&app)?;
    assert_eq!(declarative, original);
    assert_eq!(
        restored.scene_capture_mrt_passes - failed_draw.scene_capture_mrt_passes,
        1
    );
    Ok(())
}

#[test]
fn live_texture_alpha_updates_only_the_shadow_tiles_that_sample_it()
-> Result<(), Box<dyn std::error::Error>> {
    use published_capture_ui::IndependentDepthInputsProbe;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Value;

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device.clone())?;
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("IndependentDepthInputsProbe")?;
    let mut app = IndependentDepthInputsProbe::new();
    let input = Interaction::default();
    let work = |renderer: &Renderer| {
        let stats = renderer.scene_draw_stats();
        [
            renderer.scene_shadow_passes(),
            stats.shadow_packed_passes,
            stats.occlusion_depth_draws,
            stats.occlusion_evaluations,
        ]
    };
    let compare = |aot: &mut Renderer,
                   interpreted: &mut Renderer,
                   app: &IndependentDepthInputsProbe|
     -> Result<(Snapshot, [u64; 4]), Box<dyn std::error::Error>> {
        let before = work(aot);
        let generated = aot.snapshot(&app.render_shared(), 144, 72, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 144, 72, 1.0, &input)?;
        assert_eq!(generated.rgba, dynamic.rgba);
        let after = work(aot);
        assert_eq!(after, work(interpreted));
        Ok((generated, std::array::from_fn(|i| after[i] - before[i])))
    };

    let (initial, cold) = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(&cold[..2], &[2, 1], "two shadow faces with one packed tile");
    assert!(cold[2] > 0 && cold[3] == 1, "{cold:?}");
    assert_eq!(pixel(&initial, 36, 36), [255, 255, 255, 255]);
    assert_eq!(pixel(&initial, 72, 36), [0, 0, 255, 255]);
    assert_eq!(pixel(&initial, 108, 36), [255, 255, 255, 255]);
    assert_eq!(compare(&mut aot, &mut interpreted, &app)?.1, [0; 4]);

    app.set_accent(Color(0x00ff00ff));
    instance.set("accent", Value::Color(Color(0x00ff00ff)))?;
    let (accent, color_work) = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(pixel(&accent, 72, 36), [0, 255, 0, 255]);
    assert_eq!(color_work, [0; 4], "opaque RGB changes cannot modify depth");

    app.set_mask_visible(false);
    instance.set("mask-visible", Value::Bool(false))?;
    let (cutout, alpha_work) = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(
        &alpha_work[..2],
        &[1, 1],
        "only the left light redraws and packs its shadow face"
    );
    assert_eq!(&alpha_work[2..], &cold[2..], "AO sees the updated coverage");
    assert_ne!(pixel(&cutout, 36, 36), pixel(&accent, 36, 36));
    assert_eq!(pixel(&cutout, 108, 36), pixel(&accent, 108, 36));
    let mut fresh = Renderer::with_device(device)?;
    let rebuilt = fresh.snapshot(&app.render_shared(), 144, 72, 1.0, &input)?;
    assert_eq!(
        cutout.rgba, rebuilt.rgba,
        "partial shadow updates match a cold atlas"
    );
    assert_eq!(compare(&mut aot, &mut interpreted, &app)?.1, [0; 4]);

    app.set_mask_visible(true);
    instance.set("mask-visible", Value::Bool(true))?;
    let (restored, restored_work) = compare(&mut aot, &mut interpreted, &app)?;
    assert_eq!(restored_work, alpha_work);
    assert_eq!(restored.rgba, accent.rgba);
    Ok(())
}

#[test]
fn changing_one_texture_keeps_unrelated_viewports_and_named_material_passes_cached()
-> Result<(), Box<dyn std::error::Error>> {
    use published_capture_ui::IndependentCaptureInputsProbe;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Value;

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("IndependentCaptureInputsProbe")?;
    let mut app = IndependentCaptureInputsProbe::new();
    let input = Interaction::default();
    let work = |renderer: &Renderer| {
        let stats = renderer.scene_draw_stats();
        [stats.viewport_renders, stats.scene_capture_passes]
    };
    let compare = |aot: &mut Renderer,
                   interpreted: &mut Renderer,
                   app: &IndependentCaptureInputsProbe,
                   expected: [u64; 2]|
     -> Result<Snapshot, Box<dyn std::error::Error>> {
        let before = work(aot);
        let generated = aot.snapshot(&app.render_shared(), 128, 32, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 128, 32, 1.0, &input)?;
        assert_eq!(generated.rgba, dynamic.rgba);
        assert_eq!(work(aot), work(interpreted));
        let after = work(aot);
        assert_eq!([after[0] - before[0], after[1] - before[1]], expected);
        Ok(generated)
    };
    let check = |snapshot: &Snapshot, right: [u8; 4]| {
        for x in [16, 80] {
            assert_eq!(pixel(snapshot, x, 16), [255, 0, 0, 255]);
        }
        for x in [48, 112] {
            assert_eq!(pixel(snapshot, x, 16), right);
        }
    };

    let initial = compare(&mut aot, &mut interpreted, &app, [2, 4])?;
    check(&initial, [0, 0, 255, 255]);
    assert_eq!(
        compare(&mut aot, &mut interpreted, &app, [0, 0])?.rgba,
        initial.rgba,
    );

    app.set_second_color(Color(0x00ff00ff));
    instance.set("second-color", Value::Color(Color(0x00ff00ff)))?;
    let changed = compare(&mut aot, &mut interpreted, &app, [1, 2])?;
    check(&changed, [0, 255, 0, 255]);

    app.set_show_second(false);
    instance.set("show-second", Value::Bool(false))?;
    let missing = compare(&mut aot, &mut interpreted, &app, [1, 1])?;
    assert_eq!(pixel(&missing, 48, 16), [17, 34, 51, 255]);
    assert_eq!(pixel(&missing, 112, 16), [255, 255, 255, 255]);
    for x in [16, 80] {
        assert_eq!(pixel(&missing, x, 16), [255, 0, 0, 255]);
    }
    assert_eq!(
        compare(&mut aot, &mut interpreted, &app, [0, 0])?.rgba,
        missing.rgba,
    );

    app.set_show_second(true);
    instance.set("show-second", Value::Bool(true))?;
    let restored = compare(&mut aot, &mut interpreted, &app, [1, 1])?;
    assert_eq!(restored.rgba, changed.rgba);
    Ok(())
}

#[test]
fn named_capture_history_advances_once_per_frame_and_only_on_demand()
-> Result<(), Box<dyn std::error::Error>> {
    use published_capture_ui::CaptureFeedbackProbe;
    use xrack_layout::{Size, StackTransitions};
    use xrack_renderer_wgpu::{RenderDevice, WindowDamage};
    use xrack_runtime::Value;

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device)?;
    const SOURCE: &str = "tests/published_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("published_capture.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("CaptureFeedbackProbe")?;
    let mut app = CaptureFeedbackProbe::new();
    let input = Interaction::default();
    let counts = |renderer: &Renderer| renderer.scene_draw_stats().scene_capture_effect_passes;
    let compare = |aot: &mut Renderer,
                   interpreted: &mut Renderer,
                   app: &CaptureFeedbackProbe,
                   passes: u64|
     -> Result<Snapshot, Box<dyn std::error::Error>> {
        let before = counts(aot);
        let generated = aot.snapshot(&app.render_shared(), 128, 32, 1.0, &input)?;
        let dynamic = interpreted.snapshot(&instance.render_shared(), 128, 32, 1.0, &input)?;
        assert_eq!(generated.rgba, dynamic.rgba);
        assert_eq!(counts(aot) - before, passes);
        assert_eq!(counts(aot), counts(interpreted));
        assert_eq!(aot.needs_redraw(), interpreted.needs_redraw());
        Ok(generated)
    };
    let red = |snapshot: &Snapshot| [16, 48, 80, 112].map(|x| pixel(snapshot, x, 16)[0]);

    let initial = compare(&mut aot, &mut interpreted, &app, 2)?;
    assert_eq!(red(&initial), [99, 99, 17, 99]);
    assert!(aot.needs_redraw());
    let next = compare(&mut aot, &mut interpreted, &app, 2)?;
    assert_eq!(red(&next), [137, 137, 17, 137]);

    app.set_show_late(true);
    instance.set("show-late", Value::Bool(true))?;
    let late = compare(&mut aot, &mut interpreted, &app, 3)?;
    assert_eq!(red(&late), [165, 165, 99, 165]);

    app.set_advancing(false);
    instance.set("advancing", Value::Bool(false))?;
    assert_eq!(
        compare(&mut aot, &mut interpreted, &app, 0)?.rgba,
        late.rgba
    );
    assert!(!aot.needs_redraw());

    app.set_history_revision(1);
    instance.set("history-revision", Value::Int(1))?;
    let reset = compare(&mut aot, &mut interpreted, &app, 3)?;
    assert_eq!(red(&reset), [99, 99, 99, 99]);
    // Keep a visible paused viewport cached past the GPU caches' idle TTL.
    for _ in 0..125 {
        assert_eq!(
            compare(&mut aot, &mut interpreted, &app, 0)?.rgba,
            reset.rgba
        );
    }

    app.set_advancing(true);
    instance.set("advancing", Value::Bool(true))?;
    let resumed = compare(&mut aot, &mut interpreted, &app, 3)?;
    assert_eq!(red(&resumed), [137, 137, 137, 137]);
    app.set_show_local(false);
    app.set_show_late(false);
    app.set_show_static(true);
    app.set_second_x(xrack_runtime::Length(96.0));
    instance.set("show-local", Value::Bool(false))?;
    instance.set("show-late", Value::Bool(false))?;
    instance.set("show-static", Value::Bool(true))?;
    instance.set("second-x", Value::Length(xrack_runtime::Length(96.0)))?;

    // The visible 3D pixels now come from two disjoint images of one hidden
    // producer. The static capture between them must keep its backing pixels.
    aot.set_window_damage_forced(true);
    let scene = app.render_shared();
    let layout = Rc::new(aot.layout_with_input(&scene, Size::new(128., 32.), &input));
    let present = |aot: &mut Renderer,
                   interpreted: &mut Renderer,
                   scene: &xrack_runtime::Node,
                   layout: &Rc<xrack_layout::LayoutNode>,
                   expected: [u8; 4],
                   effect_passes: u64|
     -> Result<WindowDamage, Box<dyn std::error::Error>> {
        let target = aot.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack named capture feedback window"),
            size: wgpu::Extent3d {
                width: 128,
                height: 32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let before = counts(aot);
        let damage = aot.draw_window_prepared(
            scene,
            layout,
            &target,
            1.0,
            &input,
            &StackTransitions::default(),
        )?;
        let reference = interpreted.snapshot(&instance.render_shared(), 128, 32, 1.0, &input)?;
        let pixels = gpu_readback::read_texture(aot, &target)?;
        assert_eq!(pixels, reference.rgba);
        assert_eq!(red(&reference), expected);
        assert_eq!(counts(aot) - before, effect_passes);
        assert_eq!(aot.needs_redraw(), interpreted.needs_redraw());
        Ok(damage)
    };
    assert_eq!(
        present(
            &mut aot,
            &mut interpreted,
            &scene,
            &layout,
            [165, 0, 17, 165],
            1
        )?,
        WindowDamage::Full,
    );
    let assert_local = |damage: WindowDamage| {
        let WindowDamage::PartialRegions(regions) = damage else {
            panic!("expected disjoint image damage, got {damage:?}");
        };
        let regions = regions.rectangles();
        assert_eq!(regions.len(), 2);
        assert!(regions[0].x + regions[0].width < 48, "{regions:?}");
        assert!(regions[1].x >= 80, "{regions:?}");
    };
    for expected in [188, 207] {
        assert_local(present(
            &mut aot,
            &mut interpreted,
            &scene,
            &layout,
            [expected, 0, 17, expected],
            1,
        )?);
        assert!(aot.needs_redraw());
    }

    app.set_advancing(false);
    instance.set("advancing", Value::Bool(false))?;
    assert_eq!(
        present(
            &mut aot,
            &mut interpreted,
            &app.render_shared(),
            &layout,
            [207, 0, 17, 207],
            0,
        )?,
        WindowDamage::Unchanged,
    );
    assert!(!aot.needs_redraw());

    app.set_history_revision(2);
    instance.set("history-revision", Value::Int(2))?;
    assert_local(present(
        &mut aot,
        &mut interpreted,
        &app.render_shared(),
        &layout,
        [99, 0, 17, 99],
        1,
    )?);

    app.set_show_producer(false);
    instance.set("show-producer", Value::Bool(false))?;
    let scene = app.render_shared();
    let layout = Rc::new(aot.layout_with_input(&scene, Size::new(128., 32.), &input));
    assert_ne!(
        present(&mut aot, &mut interpreted, &scene, &layout, [17; 4], 0)?,
        WindowDamage::Unchanged,
        "removing a producer invalidates all images of its outputs",
    );

    app.set_show_images(false);
    instance.set("show-images", Value::Bool(false))?;
    app.set_show_static(false);
    instance.set("show-static", Value::Bool(false))?;
    app.set_show_producer(true);
    instance.set("show-producer", Value::Bool(true))?;
    app.set_advancing(true);
    instance.set("advancing", Value::Bool(true))?;
    app.set_history_revision(3);
    instance.set("history-revision", Value::Int(3))?;
    app.set_show_scroll(true);
    instance.set("show-scroll", Value::Bool(true))?;
    let scene = app.render_shared();
    let layout = Rc::new(aot.layout_with_input(&scene, Size::new(128., 32.), &input));
    // Replacing three images with one viewport invalidates the prior backing.
    for expected in [99, 137] {
        assert_eq!(
            present(
                &mut aot,
                &mut interpreted,
                &scene,
                &layout,
                [17, 17, 17, expected],
                1,
            )?,
            WindowDamage::Full,
        );
    }
    let damage = present(
        &mut aot,
        &mut interpreted,
        &scene,
        &layout,
        [17, 17, 17, 165],
        1,
    )?;
    assert!(
        matches!(damage, WindowDamage::Partial { x, .. } if x >= 94),
        "{damage:?}"
    );

    app.set_show_scroll(false);
    instance.set("show-scroll", Value::Bool(false))?;
    compare(&mut aot, &mut interpreted, &app, 0)?;
    assert!(
        !aot.needs_redraw(),
        "unused histories cannot schedule a frame"
    );
    Ok(())
}

#[test]
fn custom_geometry_and_gpu_follow_scene_clipping_and_paint_order()
-> Result<(), Box<dyn std::error::Error>> {
    let geometry_calls = Rc::new(Cell::new(0));
    let geometry = register_geometry("custom-render-test/geometry", {
        let calls = Rc::clone(&geometry_calls);
        move |context| {
            calls.set(calls.get() + 1);
            assert_eq!(context.bounds, Rect::new(0.0, 0.0, 20.0, 20.0));
            let color = if context.revision == 0 {
                Color(0x00ff00ff)
            } else {
                Color(0xffffffff)
            };
            (0..10)
                .map(|row| Geometry::Rectangle {
                    bounds: Rect::new(0.0, row as f32 * 2.0, 40.0, 2.0),
                    color,
                })
                .collect()
        }
    })?;
    assert!(register_geometry("custom-render-test/geometry", |_| Vec::new()).is_err());

    let gpu_calls = Rc::new(Cell::new(0));
    let gpu = register_gpu("custom-render-test/gpu", {
        let calls = Rc::clone(&gpu_calls);
        let pipelines = OnceCell::new();
        move |context| {
            calls.set(calls.get() + 1);
            assert_eq!(context.format, wgpu::TextureFormat::Rgba8Unorm);
            assert_eq!(context.size[0], (context.paint.bounds.width * 2.0) as u32);
            assert_eq!(context.size[1], (context.paint.bounds.height * 2.0) as u32);
            if context.paint.data == "fail" {
                return Err("rejected sample".into());
            }
            let pipelines =
                pipelines.get_or_init(|| color_pipelines(context.device, context.format));
            let pipeline = &pipelines[usize::from(context.paint.data != "warm")];
            let mut pass = context
                .encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("custom XRack GPU test"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: context.target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
            pass.set_pipeline(pipeline);
            pass.draw(0..3, 0..1);
            Ok(())
        }
    })?;

    let input = Interaction::default();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let interpreted = Program::from_module(&preview.module)?.create("CustomRenderProbe")?;
    let mut generated = CustomRenderProbe::new();

    for (revision, data, flat, g) in [
        (0, "warm", [0, 255, 0, 255], 0),
        (1, "cool", [255, 255, 255, 255], 255),
    ] {
        generated.set_paint_revision(revision);
        generated.set_paint_data(data.into());
        interpreted.set("paint-revision", revision.into())?;
        interpreted.set("paint-data", data.to_owned().into())?;
        let aot = renderer.snapshot(&generated.render_shared(), 128, 96, 2.0, &input)?;
        let scene = interpreted.try_render()?;
        let dynamic = renderer.snapshot(&scene, 128, 96, 2.0, &input)?;
        assert_eq!(aot.rgba, dynamic.rgba);
        assert_eq!(pixel(&aot, 18, 18), flat);
        assert_eq!(pixel(&aot, 32, 32), [255, g, 0, 255]);
        assert_eq!(pixel(&aot, 38, 38), [0, 0, 255, 255]);
        assert_eq!(pixel(&aot, 18, 54), [17, 34, 51, 255]);
        assert_eq!(pixel(&aot, 110, 23), [17, 34, 51, 255]);
        let blended = pixel(&aot, 96, 23);
        assert_eq!(blended[3], 255);
        assert!(blended[0].abs_diff(136) <= 2);
        assert!(blended[1].abs_diff(((34u16 + g as u16) / 2) as u8) <= 2);
        assert!(blended[2].abs_diff(25) <= 2);
    }

    assert_eq!(geometry_calls.get(), 4);
    assert_eq!(gpu_calls.get(), 8);
    assert_eq!(renderer.rectangle_batch_draws(), 4);

    generated.set_paint_data("fail".into());
    let result = renderer.snapshot(&generated.render_shared(), 128, 96, 2.0, &input);
    assert!(matches!(result, Err(error) if error.contains("rejected sample")));
    generated.set_paint_data("warm".into());
    let recovered = renderer.snapshot(&generated.render_shared(), 128, 96, 2.0, &input)?;
    assert_eq!(pixel(&recovered, 32, 32), [255, 0, 0, 255]);
    drop((geometry, gpu));
    let fallback = renderer.snapshot(&generated.render_shared(), 128, 96, 2.0, &input)?;
    assert_eq!(pixel(&fallback, 32, 32), [17, 34, 51, 255]);
    assert!(register_geometry("custom-render-test/geometry", |_| Vec::new()).is_ok());
    Ok(())
}

#[test]
fn display_list_batches_images_and_glyphs_with_pixel_parity()
-> Result<(), Box<dyn std::error::Error>> {
    use custom_render_ui::DisplayListProbe;
    use xrack_runtime::{Image, ImageFormat, LoadedFonts};

    let asset = Image::Embedded {
        format: ImageFormat::Png,
        bytes: include_bytes!("../examples/media/assets/sprite-atlas.png"),
        size: [8, 8],
    };
    let fonts = LoadedFonts::new(vec![
        include_bytes!("../examples/layout/fonts/demo.ttc").to_vec(),
    ]);
    let mut aot = DisplayListProbe::new();
    aot.set_picture(asset.clone());
    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let interpreter = Program::from_module(&preview.module)?.create("DisplayListProbe")?;
    interpreter.set("picture", asset.into())?;
    let mut aot = aot.render();
    let mut interpreted = interpreter.try_render()?.as_ref().clone();
    aot.set_loaded_fonts(Some(fonts.clone()));
    interpreted.set_loaded_fonts(Some(fonts));

    let gpu = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut optimized = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_display_batching_enabled(false);
    let input = Interaction::default();
    for scale in [1.0, 2.0] {
        for scene in [&aot, &interpreted] {
            let width = (112.0 * scale) as u32;
            let height = (80.0 * scale) as u32;
            let before = optimized.display_batch_stats();
            let expected = direct.snapshot(scene, width, height, scale, &input)?;
            let actual = optimized.snapshot(scene, width, height, scale, &input)?;
            let after = optimized.display_batch_stats();
            assert_eq!(
                after.image_batches - before.image_batches,
                1,
                "scale {scale}"
            );
            assert_eq!(after.images - before.images, 2, "scale {scale}");
            assert_eq!(
                after.glyph_batches - before.glyph_batches,
                1,
                "scale {scale}"
            );
            assert_eq!(after.text_runs - before.text_runs, 2, "scale {scale}");
            assert_eq!(actual.layout, expected.layout);
            for (i, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
                assert!(
                    actual.abs_diff(*expected) <= 1,
                    "scale {scale}, pixel {}, channel {}: {actual} differs from {expected}",
                    i / 4,
                    i % 4
                );
            }
        }
    }
    Ok(())
}

#[test]
fn compiled_plans_and_indexed_models_match_the_interpreter()
-> Result<(), Box<dyn std::error::Error>> {
    use custom_render_ui::{PerformanceProbe, PerformanceRow};
    use xrack_runtime::{RecordValue, Value, update_profile};

    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let optimized = preview.module.to_mlir();
    assert!(optimized.contains("xr.concat"), "{optimized}");
    assert!(
        optimized.contains("xr.cache_callback_default"),
        "{optimized}"
    );
    assert!(
        optimized.contains("xr.inline_callback_default"),
        "{optimized}"
    );
    let instance = Program::from_module(&preview.module)?.create("PerformanceProbe")?;
    let mut generated = PerformanceProbe::new();

    let row = |owner: &str, label: &str| PerformanceRow {
        owner: owner.into(),
        label: label.into(),
    };
    let host_row = |owner: &str, label: &str| {
        RecordValue::new(
            "PerformanceRow",
            [
                ("owner".into(), Value::String(owner.into())),
                ("label".into(), Value::String(label.into())),
            ]
            .into_iter()
            .collect(),
        )
    };
    generated.set_rows(vec![row("one", "A"), row("One", "B"), row("one-more", "C")]);
    let host = xrack_runtime::RecordList::new(
        "PerformanceRow",
        vec![
            host_row("one", "A"),
            host_row("One", "B"),
            host_row("one-more", "C"),
        ],
    );
    instance.set("rows", Value::RecordList(host))?;
    assert_eq!(generated.get_selected(), [row("one", "A")]);
    assert_eq!(generated.get_filtered().len(), 3);
    assert_eq!(generated.get_sorted()[0].label, "B");
    assert_eq!(instance.record_model("selected")?.model().len(), 1);
    assert_eq!(instance.record_model("filtered")?.model().len(), 3);
    let projected = generated.model_selected();
    assert_eq!(projected.row_key(0), generated.model_rows().row_key(0));

    let profile = update_profile::measure(|| {
        generated.model_rows().push(row("two", "D"));
        assert_eq!(generated.model_selected().len(), 1);
    })
    .ok_or("profiling already active")?;
    assert_eq!(profile.model_rows_scanned, 1);
    assert_eq!(profile.model_rows_cloned, 0);

    let before_color = generated.render();
    generated.set_ink(Color(0xffffffff));
    assert!(before_color.same_frame_inputs(&generated.render()));
    assert!(generated.get_has_one());
    assert_eq!(instance.get("has-one")?, Value::Bool(true));
    assert_eq!(generated.get_plus_result(), 11);
    assert_eq!(instance.get("plus-result")?, Value::Int(11));
    assert_eq!(generated.get_summary(), "[7]: one");
    assert_eq!(instance.get("summary")?, Value::String("[7]: one".into()));
    generated.invoke_advance();
    instance.invoke("advance", &[])?;
    assert_eq!(generated.get_summary(), "[9]: one");
    assert_eq!(instance.get("summary")?, Value::String("[9]: one".into()));
    generated.on_calculate(|| 27);
    instance.on("calculate", Rc::new(|_| Ok(Some(27i64.into()))))?;
    assert_eq!(generated.get_summary(), "[27]: one");
    assert_eq!(instance.get("summary")?, Value::String("[27]: one".into()));
    assert_eq!(generated.get_plus_result(), 12);
    assert_eq!(instance.get("plus-result")?, Value::Int(12));
    generated.on_add_amount(|value| value * 3);
    instance.on(
        "add-amount",
        Rc::new(|args| {
            let [Value::Int(value)] = args else {
                return Err("expected int argument".into());
            };
            Ok(Some(Value::Int(value * 3)))
        }),
    )?;
    assert_eq!(generated.get_plus_result(), 24);
    assert_eq!(instance.get("plus-result")?, Value::Int(24));

    Ok(())
}

#[test]
fn opaque_geometry_reuses_its_gpu_buffer_after_translation()
-> Result<(), Box<dyn std::error::Error>> {
    use custom_render_ui::RetainedGeometryProbe;
    use xrack_runtime::Length;

    let mut component = RetainedGeometryProbe::new();
    let gpu = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut retained = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    retained.set_retained_geometry_enabled(true);
    let input = Interaction::default();
    for position in [10.0, 20.0, 22.0] {
        component.set_offset(Length(position));
        let scene = component.render();
        let expected = direct.snapshot(&scene, 160, 64, 1.0, &input)?;
        let actual = retained.snapshot(&scene, 160, 64, 1.0, &input)?;
        assert_eq!(actual.rgba, expected.rgba, "offset {position}");
    }
    let (reuses, bytes) = retained.retained_geometry_stats();
    assert_eq!(reuses, 2);
    assert_eq!(bytes, 12 * 6 * 24);

    let rows = xrack_runtime::VecModel::from(vec![10, 20]);
    let first = rows.row_key(0).ok_or("first row")?;
    let second = rows.row_key(1).ok_or("second row")?;
    for row in [first, second] {
        let mut scene = component.render();
        scene.row_key = Some(row);
        retained.snapshot(&scene, 160, 64, 1.0, &input)?;
    }
    // Briefly leave the viewport and then return with the same source key.
    for _ in 0..4 {
        retained.snapshot(&xrack_runtime::Node::hidden(), 160, 64, 1.0, &input)?;
    }
    let mut scene = component.render();
    scene.row_key = Some(first);
    retained.snapshot(&scene, 160, 64, 1.0, &input)?;
    assert_eq!(retained.retained_row_geometry_reuses(), 1);
    assert_eq!(retained.retained_geometry_stats().1, 3 * 12 * 6 * 24);
    Ok(())
}
