//! Generate the Rust surface from the very same declarations as the XR compiler.
//! This host tool only needs xrack-syntax. No external program or network access.
use std::{collections::BTreeSet, env, fmt::Write, fs, path::PathBuf};
use xrack_syntax::{
    ast::Type,
    builtins::ItemKind,
    item_schema::{Access, EventDecl, EventParameters, EventRoute, PropertyType},
};

fn ident(name: &str) -> String {
    let s = name.replace('-', "_");
    match s.as_str() {
        "type" | "move" | "loop" | "ref" | "in" | "for" | "match" | "async" | "gen" | "mod"
        | "box" | "use" | "return" | "fn" | "struct" | "enum" | "where" => format!("r#{s}"),
        _ => s,
    }
}

fn native(ty: &Type) -> String {
    match ty {
        Type::Bool => "bool".into(),
        Type::String => "::std::string::String".into(),
        Type::Int => "i64".into(),
        Type::Float => "f64".into(),
        Type::StringList => "::std::vec::Vec<::std::string::String>".into(),
        Type::IntList => "::std::vec::Vec<i64>".into(),
        Type::DateList => "::std::vec::Vec<::xrack_runtime::Date>".into(),
        Type::SceneModel3D => "::std::sync::Arc<::xrack_runtime::scene3d::SceneModel>".into(),
        Type::Record(_) => "::xrack_runtime::RecordValue".into(),
        Type::RecordList(_) => "::xrack_runtime::RecordList".into(),
        Type::PhysicsContact3DList => {
            "::xrack_runtime::VecModel<::xrack_runtime::PhysicsContact3D>".into()
        }
        _ => format!("::xrack_runtime::{ty:?}"),
    }
}

fn prepared_scene_property(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "fog-volumes" => ("[::xrack_runtime::scene3d::FogVolume3D]", "SceneFogVolumes"),
        "lights" => ("::xrack_runtime::scene3d::SceneLightModel", "SceneLights"),
        "reflection-probes" => (
            "[::xrack_runtime::scene3d::ReflectionProbe]",
            "SceneReflections",
        ),
        "section-planes" => (
            "::xrack_runtime::scene3d::SectionPlanes",
            "SceneSectionPlanes",
        ),
        "particle-emitters" => (
            "[::xrack_runtime::scene3d::ParticleEmitter]",
            "SceneParticleEmitters",
        ),
        "particle-affectors" => (
            "[::xrack_runtime::scene3d::ParticleAffector]",
            "SceneParticleAffectors",
        ),
        "particle-instance-models" => (
            "[::xrack_runtime::scene3d::ParticleInstanceModel]",
            "SceneParticleInstanceModels",
        ),
        "scene-captures" => (
            "::xrack_runtime::scene3d::effect::Captures",
            "SceneCaptures",
        ),
        "scene-effects" => ("::xrack_runtime::scene3d::effect::Chain", "SceneEffects"),
        "preload-textures" => (
            "::xrack_runtime::scene3d::effect::PreloadTextures",
            "ScenePreloadTextures",
        ),
        "material-slots" => (
            "[::xrack_runtime::scene3d::SceneMaterialBinding]",
            "SpatialMaterialSlots",
        ),
        "animation-layers" => (
            "[::xrack_runtime::scene3d::MeshAnimationLayer]",
            "SpatialAnimationLayers",
        ),
        "animation-node-overrides" => (
            "[::xrack_runtime::scene3d::MeshAnimationNodeOverride]",
            "SpatialAnimationOverrides",
        ),
        "imported-camera-overrides" => (
            "[::xrack_runtime::scene3d::ImportedCameraOverride]",
            "SpatialImportedCameras",
        ),
        "imported-light-overrides" => (
            "[::xrack_runtime::scene3d::ImportedLightOverride]",
            "SpatialImportedLights",
        ),
        _ => return None,
    })
}

fn property(
    inputs: &mut BTreeSet<String>,
    out: &mut String,
    kind: ItemKind,
    p: &xrack_syntax::item_schema::PropertyDecl,
) -> std::fmt::Result {
    let ty = if p.rule == PropertyType::SceneModel {
        Type::SceneModel3D
    } else {
        p.ty()
    };
    let name = p.name;
    let method = ident(name);
    if name == "initial-focus" {
        return writeln!(
            out,
            "pub fn {method}(mut self, handle:&::xrack_runtime::FocusHandle) -> Self {{ self.element.node.set_initial_focus(handle); self }}"
        );
    }
    let native = native(&ty);
    // Record-backed XR inputs have prepared, shared runtime representations.
    // Rust callers can supply them directly without serializing a record list.
    let prepared;
    let (arg, encode, convert) = if kind == ItemKind::StandardListView && name == "model" {
        (
            "::xrack_runtime::VecModel<::std::string::String>",
            "Value::StringModel",
            true,
        )
    } else if matches!(ty, Type::Record(_) | Type::RecordList(_))
        && let Some((inner, variant)) = prepared_scene_property(name)
    {
        prepared = (
            format!("::std::sync::Arc<{inner}>"),
            format!("Value::{variant}"),
        );
        (prepared.0.as_str(), prepared.1.as_str(), true)
    } else {
        match &ty {
            Type::String => (native.as_str(), "Value::String", true),
            Type::RecordList(_) if name == "skin-joints" => (
                "::std::sync::Arc<[::xrack_runtime::scene3d::SceneSkinJoint]>",
                "|v| Value::SpatialSkinJoints(Some(v))",
                true,
            ),
            Type::RecordList(_) if name == "emission-track" => (
                "::xrack_runtime::scene3d::ParticleEmissionTrack",
                "|v| Value::SceneParticleTrack(Some(v))",
                false,
            ),
            Type::RecordList(_) if name == "path-points" => (
                "::xrack_runtime::scene3d::ScenePathPoints",
                "Value::ScenePathPoints",
                false,
            ),
            Type::Record(_) if name == "random-instances" => (
                "::xrack_runtime::scene3d::SceneRandomInstances",
                "|v| Value::InstanceTable3D(::xrack_runtime::InstanceTable3D::from_random(v))",
                false,
            ),
            Type::Record(_) if name == "render-models" => (
                "::xrack_runtime::scene3d::effect::CaptureModels",
                "Value::SceneRenderModels",
                false,
            ),
            Type::Record(_) if name == "material" => (
                "::std::sync::Arc<::xrack_runtime::scene3d::SceneMaterial>",
                "|v| Value::SpatialMaterial(Some(v))",
                false,
            ),
            Type::Record(_) if name == "geometry" => (
                "::xrack_runtime::scene3d::SpatialGeometry",
                "|v| Value::SpatialGeometry(Some(v))",
                false,
            ),
            Type::Record(_) => (native.as_str(), "Value::Record", false),
            Type::RecordList(_) => (native.as_str(), "Value::RecordList", false),
            Type::IntList => (native.as_str(), "Value::IntList", false),
            Type::DateList => (native.as_str(), "Value::DateList", false),
            _ => (native.as_str(), "Value::from", false),
        }
    };
    inputs.insert(if ty == Type::Brush {
        format!("property_input!({arg}, IntoBrush, IntoBrush::into_brush);")
    } else if convert {
        format!("property_input!({arg}, Into<{arg}>, Into::into);")
    } else {
        format!("property_input!({arg});")
    });
    writeln!(
        out,
        "pub fn {method}(self, value: impl IntoBinding<{arg}>) -> Self {{ self.set({name:?}, value, {encode}) }}"
    )?;
    // Generate links only for writes delivered by the Rust input adapter.
    if p.access == Access::TwoWay
        && matches!(
            name,
            "checked"
                | "check-state"
                | "text"
                | "value"
                | "open"
                | "edit-text"
                | "lower-value"
                | "upper-value"
                | "current-index"
                | "expanded"
                | "running"
                | "position"
        )
        && matches!(
            ty,
            Type::Bool | Type::Int | Type::Float | Type::String | Type::CheckState
        )
    {
        writeln!(out, "pub fn link_{method}(self, state: &State<{native}>) -> Self {{
            self.{method}(state).link({name:?},state,|v| match v {{ Value::{ty:?}(x) => Some(x), _ => None }})
        }}")?;
    }
    Ok(())
}

fn event(out: &mut String, e: &EventDecl) -> std::fmt::Result {
    let EventParameters::Fixed(args) = &e.parameters else {
        return Ok(());
    };
    if e.route == EventRoute::Internal {
        return Ok(());
    }
    let name = e.name;
    if !args.is_empty()
        && !matches!(e.route, EventRoute::Area | EventRoute::Spatial)
        && !matches!(
            name,
            "key-pressed"
                | "key-released"
                | "capture-key-pressed"
                | "capture-key-released"
                | "pointer-event"
                | "scroll-event"
                | "focus-gained"
                | "focus-lost"
                | "focus-within-changed"
                | "focus-changed-event"
                | "application-state-changed"
                | "gamepad-changed"
                | "edited"
                | "accepted"
                | "editing-finished"
                | "toggled"
                | "changed"
                | "check-state-changed"
                | "released"
                | "expanded-changed"
                | "wheel"
                | "tab-reselected"
                | "drag-finished"
                | "entered"
                | "dropped"
                | "files-entered"
                | "files-dropped"
                | "files-failed"
                | "position-changed"
                | "step"
                | "triggered"
                | "selected"
                | "search-triggered"
                | "hit-test"
        )
    {
        return Ok(());
    }
    if args
        .iter()
        .any(|t| matches!(t, Type::Record(_) | Type::RecordList(_)))
    {
        return Ok(());
    }
    let method = ident(name);
    let types = args
        .iter()
        .map(|t| {
            if *t == Type::StringList {
                "::xrack_runtime::VecModel<::std::string::String>".into()
            } else {
                native(t)
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    let pattern = args
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if *t == Type::StringList {
                format!("Value::StringModel(p{i})")
            } else {
                format!("Value::{t:?}(p{i})")
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    let params = args
        .iter()
        .enumerate()
        .map(|(i, ty)| match ty {
            Type::String
            | Type::StringList
            | Type::Font
            | Type::KeyEvent
            | Type::PhysicsContact3DList => format!("p{i}.clone()"),
            _ => format!("*p{i}"),
        })
        .collect::<Vec<_>>()
        .join(",");
    let (ret, call) = match e.result.as_ref() {
        None => ("", format!("callback({params}); true")),
        Some(Type::EventResult) => (
            " -> ::xrack_runtime::EventResult",
            format!("callback({params}) == ::xrack_runtime::EventResult::Accept"),
        ),
        Some(Type::Bool) => (" -> bool", format!("callback({params})")),
        _ => return Ok(()),
    };
    writeln!(
        out,
        "pub fn on_{method}(self, callback: impl Fn({types}){ret} + 'static) -> Self {{
        self.listen({name:?}, move |args| {{
            let [{pattern}] = args else {{ return false; }};
            {call}
        }})
    }}"
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    let mut out = String::new();
    let mut count = 0;
    let mut setters = 0;
    let mut inputs = BTreeSet::new();
    for kind in ItemKind::language_items() {
        let ty = kind.name();
        writeln!(out, "pub type {ty} = Widget<kinds::{ty}>;")?;
        writeln!(out, "impl Widget<kinds::{ty}> {{")?;
        let mut seen = BTreeSet::new();
        for p in kind.declaration().properties() {
            if p.bindable() && p.is_visual_binding() && seen.insert(p.name) {
                property(&mut inputs, &mut out, kind, p)?;
                setters += 1;
            }
        }
        for e in kind.declaration().events {
            event(&mut out, e)?;
        }
        writeln!(out, "}}")?;
        count += 1;
    }
    writeln!(
        out,
        "pub const WIDGET_COUNT: usize = {count}; pub const SETTER_COUNT: usize = {setters};"
    )?;
    writeln!(out, "#[doc(hidden)] pub mod kinds {{")?;
    for kind in ItemKind::language_items() {
        let ty = kind.name();
        let (scene, app) =
            xrack_syntax::builtins::scene_element(kind.delegate_base().unwrap_or(kind));
        let scene = scene.name();
        let delegate = kind.delegate_base().is_some();
        let viewport = kind
            .declaration()
            .has(xrack_syntax::item_schema::Capability::Viewport);
        let focus = kind
            .declaration()
            .has(xrack_syntax::item_schema::Capability::Focusable);
        writeln!(
            out,
            "pub enum {ty} {{}} impl super::Kind for {ty} {{
            const KIND: ::xrack_runtime::ItemKind = ::xrack_runtime::ItemKind::{scene};
            const APPLICATION: bool = {app};
            const FOCUS: bool = {focus};
            const VIEWPORT: bool = {viewport};
            const DELEGATE: bool = {delegate};
        }}"
        )?;
    }
    writeln!(out, "}}")?;
    let dest = PathBuf::from(env::var("OUT_DIR")?).join("widgets.rs");
    fs::write(
        dest.with_file_name("inputs.rs"),
        inputs.into_iter().collect::<Vec<_>>().join("\n"),
    )?;
    fs::write(dest, out)?;
    Ok(())
}
