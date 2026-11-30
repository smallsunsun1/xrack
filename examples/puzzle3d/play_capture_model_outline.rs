use std::sync::Arc;
use xrack_renderer_femtovg::{
    SceneExtensionAttachment, SceneExtensionCaptureInput, SceneExtensionMaterial,
    SceneExtensionPrepare, SceneRenderExtension, register_scene_extension,
};
use xrack_runtime::{Color, scene_effect::CapturePipelineState, scene3d::SceneMaterial};

const COLOR: SceneExtensionCaptureInput = SceneExtensionCaptureInput {
    name: "replacement",
    attachment: SceneExtensionAttachment::Color,
};
const DEPTH: SceneExtensionCaptureInput = SceneExtensionCaptureInput {
    name: "replacement",
    attachment: SceneExtensionAttachment::Depth,
};

struct ModelRouter;

impl SceneRenderExtension for ModelRouter {
    fn capture_inputs(&self) -> &'static [SceneExtensionCaptureInput] {
        &[COLOR, DEPTH]
    }

    fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
        if ctx.frame.capture(COLOR).is_none() {
            return Ok(());
        }
        let Some(model) = ctx.frame.model else {
            return Ok(());
        };
        let selected = model.node_reference(1);
        let depth = (ctx.frame.revision & 1 != 0).then_some(DEPTH);
        ctx.replace_models_with_capture(vec![selected], true, COLOR, depth)
    }
}

struct ModelRedraw(Option<Arc<SceneExtensionMaterial>>);

struct CaptureReplay(Arc<SceneExtensionMaterial>);

impl SceneRenderExtension for CaptureReplay {
    fn draws_capture_models(&self) -> bool {
        true
    }

    fn supports_capture_mrt(&self) -> bool {
        true
    }

    fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
        let selected = vec!["actors".into()];
        ctx.draw_opaque_models_with_material(
            selected.clone(),
            true,
            Default::default(),
            self.0.clone(),
        )?;
        ctx.take_models(selected, true)
    }
}

impl SceneRenderExtension for ModelRedraw {
    fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
        let Some(model) = ctx.frame.model else {
            return Ok(());
        };
        if ctx.frame.revision & 2 == 0 {
            return Ok(());
        }
        let selected = vec![model.node_reference(1)];
        let state = CapturePipelineState {
            color_write_mask: if self.0.is_some() { 15 } else { 0b1110 },
            depth_write: Some(ctx.frame.revision & 1 != 0),
            ..Default::default()
        };
        if let Some(material) = &self.0 {
            ctx.draw_opaque_models_with_material(selected.clone(), true, state, material.clone())?;
        } else {
            ctx.draw_opaque_models(selected.clone(), true, state)?;
        }
        ctx.take_models(selected, true)
    }
}

fn main() -> Result<(), String> {
    match std::env::args().nth(1).as_deref() {
        Some("--native-capture") => {
            let material = SceneExtensionMaterial::new(SceneMaterial {
                base_color: Some(Color(0xf4c45aff)),
                unlit: Some(true),
                ..Default::default()
            });
            let _registration =
                register_scene_extension("xrack/demo-capture-replay", CaptureReplay(material))?;
            let mut app = native_capture_replay_ui::NativeCaptureReplayDemo::new();
            app.set_built_in_models(false);
            app.set_combine_attachments(true);
            xrack_platform_winit::run(app)
        }
        Some("--native-route") => {
            let _registration = register_scene_extension("xrack/demo-model-router", ModelRouter)?;
            let mut app = capture_model_outline_ui::ViewportModelRoutingDemo::new();
            app.set_native_routing(true);
            xrack_platform_winit::run(app)
        }
        Some(mode @ ("--native-redraw" | "--native-material")) => {
            let material = (mode == "--native-material").then(|| {
                SceneExtensionMaterial::new(SceneMaterial {
                    base_color: Some(Color(0xf4c45aff)),
                    unlit: Some(true),
                    ..Default::default()
                })
            });
            let _registration =
                register_scene_extension("xrack/demo-model-router", ModelRedraw(material))?;
            let mut app = capture_model_outline_ui::ViewportModelRoutingDemo::new();
            app.set_native_routing(true);
            xrack_platform_winit::run(app)
        }
        Some("--route") => {
            xrack_platform_winit::run(capture_model_outline_ui::ViewportModelRoutingDemo::new())
        }
        _ => xrack_platform_winit::run(capture_model_outline_ui::CaptureModelOutlineDemo::new()),
    }
}
