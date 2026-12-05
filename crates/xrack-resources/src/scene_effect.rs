use std::{path::Path, sync::Arc};
use xrack_assets::scene_effect::prepare_scene_effect;
pub(super) use xrack_assets::scene_effect::{load_source, reaches_function, validate};
use xrack_runtime::shader_uniforms::ShaderUniformField;

pub(super) enum EffectKind {
    Scene(Vec<ShaderUniformField>),
    Fragment2D(Vec<ShaderUniformField>),
}

pub(super) fn load(path: &Path) -> Result<(Arc<str>, EffectKind), String> {
    let source = load_source(path, "shader effect")?;
    match prepare_scene_effect(&source) {
        Ok((shader, fields)) => Ok((shader, EffectKind::Scene(fields))),
        Err(scene_error) => match xrack_assets::shader2d::validated_source(
            &source,
            xrack_syntax::builtins::SHADER_EFFECT_TEXTURE_LIMIT,
        ) {
            Ok(shader) => Ok((source.into(), EffectKind::Fragment2D(shader.uniforms))),
            Err(effect_error) => {
                let is_2d = source
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .any(|word| word == "shade");
                Err(if is_2d { effect_error } else { scene_error })
            }
        },
    }
}
