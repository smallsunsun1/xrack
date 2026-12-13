use crate::completion::Workspace;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};
use xrack_assets::{
    files::local_path, scene_effect::prepare_scene_effect, shader_uniforms::ShaderUniformField,
};
use xrack_ir::{
    Expr,
    modules::normalize_source_path,
    semantic::{LoweredElementKind, LoweredMember},
};
use xrack_parser::{
    ast::{Diagnostic, PropertyMode, RecordDef, Span, Type},
    builtins::ItemKind,
};

pub(crate) type Shaders = BTreeMap<PathBuf, Arc<ShaderSchema>>;

pub(crate) struct ShaderSchema {
    text: String,
    fields: Result<Vec<ShaderUniformField>, String>,
}

pub(crate) struct Scan<'a, 'w> {
    workspace: &'a Workspace<'w>,
    records: BTreeMap<&'a str, &'a RecordDef>,
    source_files: &'a [PathBuf],
    previous: &'a Shaders,
    pub(crate) shaders: Shaders,
    pub(crate) inputs: BTreeMap<PathBuf, Span>,
    pub(crate) errors: Vec<Diagnostic>,
}

impl<'a, 'w> Scan<'a, 'w> {
    pub(crate) fn new(
        workspace: &'a Workspace<'w>,
        records: &'a [RecordDef],
        source_files: &'a [PathBuf],
        previous: &'a Shaders,
    ) -> Self {
        Self {
            workspace,
            records: records
                .iter()
                .map(|record| (record.name.as_str(), record))
                .collect(),
            source_files,
            previous,
            shaders: Shaders::new(),
            inputs: BTreeMap::new(),
            errors: Vec::new(),
        }
    }

    pub(crate) fn component(&mut self, members: &[LoweredMember<'_>]) {
        // A mutable property can select a different shader after the initial frame.
        let fixed = members
            .iter()
            .filter_map(|member| match member {
                LoweredMember::Property(property)
                    if matches!(property.mode, PropertyMode::Formula | PropertyMode::Once) =>
                {
                    Some((property.name.as_str(), &property.init))
                }
                _ => None,
            })
            .collect();
        let mut views = Vec::new();
        for member in members {
            match member {
                LoweredMember::BeginElement { kind, .. } => views.push(
                    (*kind == LoweredElementKind::Builtin(ItemKind::SceneView3D))
                        .then(EffectBindings::default),
                ),
                LoweredMember::EndElement => {
                    if let Some(Some(view)) = views.pop() {
                        self.viewport(view, &fixed);
                    }
                }
                LoweredMember::Binding(binding) => {
                    if let Some(Some(view)) = views.last_mut() {
                        match binding.name.as_str() {
                            "scene-effect" => view.shader = Some(&binding.value),
                            "scene-effect-uniforms" => view.uniforms = Some(&binding.value),
                            "scene-effects" => view.passes = Some(&binding.value),
                            "scene-captures" => view.captures = Some(&binding.value),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn viewport(&mut self, view: EffectBindings<'_>, fixed: &Fixed<'_>) {
        if let Some(model) = view.passes {
            self.passes(model, fixed);
        } else if let Some((shader, uniforms)) = view.shader.zip(view.uniforms) {
            self.binding(shader, uniforms, fixed);
        }
        if let Some(captures) = view.captures.map(|expr| resolve(expr, fixed))
            && captures.op == "record_array"
        {
            for row in &captures.args {
                if let Some(effects) = self.field(row, "effects", fixed) {
                    self.passes(effects, fixed);
                }
            }
        }
    }

    fn passes(&mut self, model: &Expr, fixed: &Fixed<'_>) {
        let model = resolve(model, fixed);
        if model.op != "record_array" {
            return;
        }
        for pass in &model.args {
            let shader = self.field(pass, "shader", fixed);
            let uniforms = self.field(pass, "uniforms", fixed);
            if let Some((shader, uniforms)) = shader.zip(uniforms) {
                self.binding(shader, uniforms, fixed);
            }
        }
    }

    fn field<'e>(&self, record: &'e Expr, name: &str, fixed: &Fixed<'e>) -> Option<&'e Expr> {
        let mut record = record;
        let mut seen = BTreeSet::<*const Expr>::new();
        loop {
            record = resolve(record, fixed);
            if !seen.insert(record) {
                return None;
            }
            match record.op.as_str() {
                "make_record" => {
                    let Type::Record(ty) = &record.ty else {
                        return None;
                    };
                    let index = self
                        .records
                        .get(ty.as_ref())?
                        .fields
                        .iter()
                        .position(|field| field.name == name)?;
                    return record.args.get(index);
                }
                "update_record" => {
                    if let Some(index) = record.value.split(',').position(|field| field == name) {
                        return record.args.get(index);
                    }
                    record = record.args.last()?;
                }
                _ => return None,
            }
        }
    }

    fn binding(&mut self, shader: &Expr, values: &Expr, fixed: &Fixed<'_>) {
        let shader = resolve(shader, fixed);
        let Type::Record(ty) = &values.ty else { return };
        if shader.op != "shader_url" {
            return;
        }
        let file = shader
            .span
            .source
            .checked_sub(1)
            .and_then(|index| self.source_files.get(index))
            .unwrap_or(&self.workspace.entry);
        let Some(parent) = file.parent() else {
            return;
        };
        let path = match local_path(&shader.value) {
            Ok(relative) => normalize_source_path(&parent.join(relative)),
            Err(message) => {
                self.errors.push(Diagnostic {
                    span: shader.span,
                    message,
                });
                return;
            }
        };
        self.inputs.entry(path.clone()).or_insert(shader.span);
        if !self.shaders.contains_key(&path) {
            let text = match self.workspace.load_effect_shader(&path) {
                Ok(text) => text,
                Err(error) => {
                    self.errors.push(Diagnostic {
                        span: shader.span,
                        message: format!("3D effect shader {:?}: {error}", shader.value),
                    });
                    return;
                }
            };
            let schema = self
                .previous
                .get(&path)
                .filter(|shader| shader.text == text)
                .cloned()
                .unwrap_or_else(|| {
                    Arc::new(ShaderSchema {
                        fields: prepare_scene_effect(&text).map(|(_, fields)| fields),
                        text: text.into_owned(),
                    })
                });
            self.shaders.insert(path.clone(), schema);
        }
        let Some(schema) = self.shaders.get(&path) else {
            return;
        };
        let fields = match &schema.fields {
            Ok(fields) => fields,
            Err(error) => {
                self.errors.push(Diagnostic {
                    span: shader.span,
                    message: format!(
                        "3D effect shader {:?}: {}",
                        shader.value,
                        error.lines().next().unwrap_or(error),
                    ),
                });
                return;
            }
        };
        let Some(record) = self.records.get(ty.as_ref()) else {
            return;
        };
        for field in &record.fields {
            if let Some(message) = fields.iter().find_map(|expected| {
                xrack_syntax::uniforms::type_mismatch(expected, &field.name, &field.ty.name())
            }) {
                let span = self
                    .field(values, &field.name, fixed)
                    .filter(|field| field.span.line > 0)
                    .map_or(values.span, |field| field.span);
                self.errors.push(Diagnostic {
                    span,
                    message: format!("3D {message}"),
                });
            }
        }
    }
}

#[derive(Default)]
struct EffectBindings<'a> {
    shader: Option<&'a Expr>,
    uniforms: Option<&'a Expr>,
    passes: Option<&'a Expr>,
    captures: Option<&'a Expr>,
}

type Fixed<'a> = BTreeMap<&'a str, &'a Expr>;

fn resolve<'a>(mut expr: &'a Expr, fixed: &Fixed<'a>) -> &'a Expr {
    for _ in 0..fixed.len() {
        if expr.op != "read" || expr.owner.as_deref() != Some("root") {
            break;
        }
        let Some(next) = fixed.get(expr.value.as_str()) else {
            break;
        };
        expr = next;
    }
    expr
}
