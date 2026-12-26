use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use serde_json::Value as Json;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};
use xrack_compiler::{CompilerError, semantic::rust_name};
use xrack_compiler::{ast::Type, mlir::Module};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;
use xrack_testing::{Key, Scenario, Step, value_json};

fn error(message: impl ToString) -> CompilerError {
    CompilerError::UiTest(message.to_string())
}

fn source(path: &Path) -> Result<String, CompilerError> {
    fs::read_to_string(path).map_err(|source| CompilerError::Io {
        path: path.into(),
        source,
    })
}

fn filename(path: &Path) -> Result<&str, CompilerError> {
    path.to_str()
        .ok_or_else(|| error(format!("{}: expected a UTF-8 file path", path.display())))
}

fn load_program(
    path: &Path,
    text: &str,
    scenario: Option<&Scenario>,
) -> Result<(Program, Vec<String>), CompilerError> {
    let mut preview = xrack_compiler::prepare_preview(text, filename(path)?, BTreeMap::new())?;
    if let Some(scenario) = scenario {
        check_game_hooks(scenario, &preview.module)?;
    }
    let translations = preview.take_translation_catalog();
    let (program, _) =
        Program::from_module_with_file_resources(&preview.module, path, translations)
            .map_err(error)?;
    Ok((program, preview.components))
}

pub(crate) fn run(
    path: &Path,
    aot: bool,
    definition: Option<&str>,
    output: Option<PathBuf>,
) -> Result<(), CompilerError> {
    let text = source(path)?;
    let scenario = if path.extension().is_some_and(|ext| ext == "xr") {
        load_definition(path, &text, definition)?
    } else {
        if definition.is_some() {
            return Err(error(
                "--test-definition selects a component in an .xr test file",
            ));
        }
        serde_json::from_str::<Scenario>(&text)
            .map_err(|err| error(format!("{}: {err}", path.display())))?
    };
    scenario.validate().map_err(error)?;
    let target = path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(&scenario.source);
    let target_text = source(&target)?;
    let mut scenario = scenario;
    if aot {
        // Keep Bazel action inputs relocatable. The test runner can resolve
        // the workspace-relative path before writing its failure bundle.
        scenario.source = filename(&target)?.to_owned();
    } else if let Ok(target) = target.canonicalize() {
        scenario.source = filename(&target)?.to_owned();
    }
    if aot {
        let generated = xrack_compiler::compile(&target_text, filename(&target)?)?;
        let module = Module::parse(&generated.mlir).map_err(error)?;
        let test = aot_test(&scenario, &module)?;
        let rust = generated.rust;
        return super::write_output(output, super::rust_source(quote!(#rust #test)));
    }
    let (program, components) = load_program(&target, &target_text, Some(&scenario))?;
    let instance = create(&program, &components, &scenario.component)?;
    let report = scenario
        .run_with_saves(
            instance,
            "interpreter",
            read_property,
            |instance| instance.take_error().map(|error| error.to_string()),
            |instance| match instance
                .invoke("export-save", &[])
                .map_err(|err| err.to_string())?
            {
                Some(Value::StringList(tokens)) => Ok(tokens),
                _ => Err("export-save must return [string]".into()),
            },
            |tokens| {
                let fresh = program
                    .create(&scenario.component)
                    .map_err(|e| e.to_string())?;
                match fresh
                    .invoke("import-save", &[Value::StringList(tokens.to_vec())])
                    .map_err(|err| err.to_string())?
                {
                    Some(Value::Bool(true)) => Ok(fresh),
                    _ => Err("import-save rejected the saved state".into()),
                }
            },
        )
        .map_err(error)?;
    super::write_output(output, serde_json::to_string_pretty(&report)?)?;
    if let Some(failure) = report.failure {
        let replay = failure
            .export()
            .unwrap_or_else(|e| format!("export failed: {e}"));
        return Err(error(format!(
            "{}: {failure} [replay: {replay}]",
            path.display()
        )));
    }
    Ok(())
}

fn create(
    program: &Program,
    components: &[String],
    selected: &str,
) -> Result<Instance, CompilerError> {
    if !components.iter().any(|name| name == selected) {
        return Err(error(format!(
            "component {selected} is not declared in the input .xr file"
        )));
    }
    program.create(selected).map_err(error)
}

fn read_property(instance: &Instance, name: &str) -> Result<Json, String> {
    let value = instance.get_snapshot(name).map_err(|err| err.to_string())?;
    value_json(&value).ok_or_else(|| format!("property {name} has an unsupported assertion type"))
}

fn load_definition(
    path: &Path,
    text: &str,
    definition: Option<&str>,
) -> Result<Scenario, CompilerError> {
    let (program, components) = load_program(path, text, None)?;
    let selected = match (definition, components.as_slice()) {
        (Some(name), _) => name,
        (None, [name]) => name,
        _ => {
            return Err(error(
                "an .xr test file must declare one test component, or select it with --test-definition",
            ));
        }
    };
    let instance = create(&program, &components, selected)?;
    let steps = Rc::new(RefCell::new(Vec::new()));
    let declared = instance
        .callbacks()
        .map(|(name, _, _)| name.to_owned())
        .collect::<Vec<_>>();
    for name in [
        "set-viewport",
        "show-keyboard",
        "hide-keyboard",
        "submit-editor",
        "set-application-state",
        "system-back",
        "expect-in-view",
        "click",
        "fill",
        "tab",
        "activate",
        "key-event",
        "pointer-event",
        "gamepad",
        "scroll",
        "advance-time",
        "advance-frames",
        "advance-ticks",
        "checkpoint",
        "restore-checkpoint",
        "expect-checkpoint",
        "expect",
        "expect-int",
        "expect-text",
        "expect-bool",
        "expect-node",
        "expect-focus",
    ] {
        if !declared.iter().any(|declared| declared == name) {
            continue;
        }
        let steps = steps.clone();
        instance
            .on(
                name,
                Rc::new(move |arguments| {
                    steps.borrow_mut().push(step(name, arguments)?);
                    Ok(None)
                }),
            )
            .map_err(error)?;
    }
    instance.invoke("run", &[]).map_err(error)?;
    let string = |property| match instance.get(property).map_err(error)? {
        Value::String(value) => Ok(value),
        _ => Err(error(format!("{property} must be a string"))),
    };
    let [mut width, mut height] = [640.0, 480.0];
    for (name, dimension) in [
        ("viewport-width", &mut width),
        ("viewport-height", &mut height),
    ] {
        if instance
            .properties()
            .any(|(property, _, _)| property == name)
        {
            match instance.get(name).map_err(error)? {
                Value::Length(value) => *dimension = value.0 as f32,
                _ => return Err(error(format!("{name} must be a length"))),
            }
        }
    }
    let steps = steps.take();
    Ok(Scenario {
        version: 1,
        source: string("source")?,
        component: string("component-name")?,
        viewport: [width, height],
        truncated: false,
        steps,
    })
}

fn step(name: &str, arguments: &[Value]) -> Result<Step, String> {
    let invalid = || format!("invalid arguments to UI test callback {name}");
    let parse = |value: &str| {
        serde_json::from_str(value).map_err(|err| format!("invalid JSON value for {name}: {err}"))
    };
    let step = match (name, arguments) {
        (
            "set-viewport",
            [
                Value::Length(width),
                Value::Length(height),
                Value::Length(left),
                Value::Length(top),
                Value::Length(right),
                Value::Length(bottom),
            ],
        ) => Step::SetViewport {
            width: width.0 as f32,
            height: height.0 as f32,
            safe_area: [left.0 as f32, top.0 as f32, right.0 as f32, bottom.0 as f32],
            keyboard: None,
        },
        (
            "show-keyboard",
            [
                Value::Length(x),
                Value::Length(y),
                Value::Length(width),
                Value::Length(height),
            ],
        ) => Step::ShowKeyboard {
            bounds: [x.0 as f32, y.0 as f32, width.0 as f32, height.0 as f32],
        },
        ("hide-keyboard", []) => Step::HideKeyboard {},
        ("submit-editor", [Value::Bool(accepted)]) => Step::SubmitEditor {
            accepted: *accepted,
        },
        ("set-application-state", [Value::ApplicationState(state)]) => {
            Step::SetApplicationState { state: *state }
        }
        ("system-back", [Value::Bool(handled)]) => Step::SystemBack { handled: *handled },
        (
            "expect-in-view",
            [
                Value::String(id),
                Value::Length(width),
                Value::Length(height),
            ],
        ) => Step::ExpectInView {
            id: id.clone(),
            min_width: width.0 as f32,
            min_height: height.0 as f32,
        },
        ("click", [Value::String(id)]) => Step::Click { id: id.clone() },
        ("fill", [Value::String(id), Value::String(text)]) => Step::Fill {
            id: id.clone(),
            text: text.clone(),
        },
        ("tab", [Value::Bool(backward)]) => Step::Tab {
            backward: *backward,
        },
        ("activate", [Value::String(key)]) => Step::Activate {
            key: match key.as_str() {
                "enter" => Key::Enter,
                "space" => Key::Space,
                _ => return Err("activate accepts enter or space".into()),
            },
        },
        ("key-event", [Value::String(key), Value::Bool(pressed)]) => Step::KeyEvent {
            key: key.clone(),
            pressed: *pressed,
        },
        (
            "pointer-event",
            [
                Value::Int(contact),
                Value::String(device),
                Value::String(phase),
                Value::Length(x),
                Value::Length(y),
                Value::String(button),
            ],
        ) => Step::PointerEvent(
            serde_json::from_value(serde_json::json!({
                "contact": contact, "device": device, "phase": phase,
                "at": [x.0, y.0], "button": button,
            }))
            .map_err(|err| format!("invalid pointer-event: {err}"))?,
        ),
        (
            "gamepad",
            [
                Value::Int(device),
                Value::Bool(connected),
                Value::Vector3D(left_stick),
                Value::Vector3D(right_stick),
                Value::Int(buttons),
                Value::Float(left_trigger),
                Value::Float(right_trigger),
            ],
        ) => {
            if left_stick.z != 0.0 || right_stick.z != 0.0 {
                return Err("gamepad stick vectors require z = 0".into());
            }
            Step::Gamepad {
                device: *device,
                connected: *connected,
                left_stick: [left_stick.x, left_stick.y],
                right_stick: [right_stick.x, right_stick.y],
                buttons: *buttons,
                left_trigger: *left_trigger,
                right_trigger: *right_trigger,
            }
        }
        ("scroll", [Value::String(id), Value::Length(dx), Value::Length(dy)]) => Step::Scroll {
            id: id.clone(),
            dx: dx.0 as f32,
            dy: dy.0 as f32,
        },
        ("advance-time", [Value::Int(milliseconds)]) => Step::AdvanceTime {
            milliseconds: (*milliseconds).try_into().map_err(|_| invalid())?,
        },
        ("advance-frames", [Value::Int(frames), Value::Int(milliseconds)]) => Step::AdvanceFrames {
            frames: (*frames).try_into().map_err(|_| invalid())?,
            milliseconds: (*milliseconds).try_into().map_err(|_| invalid())?,
        },
        ("advance-ticks", [Value::Int(ticks)]) => Step::AdvanceTicks {
            ticks: (*ticks).try_into().map_err(|_| invalid())?,
        },
        ("checkpoint", [Value::String(name)]) => Step::Checkpoint { name: name.clone() },
        ("restore-checkpoint", [Value::String(name)]) => {
            Step::RestoreCheckpoint { name: name.clone() }
        }
        ("expect-checkpoint", [Value::String(name)]) => {
            Step::ExpectCheckpoint { name: name.clone() }
        }
        ("expect-int", [Value::String(property), Value::Int(value)]) => Step::ExpectProperty {
            name: property.clone(),
            value: Json::from(*value),
        },
        ("expect-text", [Value::String(property), Value::String(value)]) => Step::ExpectProperty {
            name: property.clone(),
            value: Json::from(value.as_str()),
        },
        ("expect-bool", [Value::String(property), Value::Bool(value)]) => Step::ExpectProperty {
            name: property.clone(),
            value: Json::from(*value),
        },
        ("expect", [Value::String(property), Value::String(value)]) => Step::ExpectProperty {
            name: property.clone(),
            value: parse(value)?,
        },
        (
            "expect-node",
            [
                Value::String(id),
                Value::String(property),
                Value::String(value),
            ],
        ) => Step::ExpectNode {
            id: id.clone(),
            name: property.clone(),
            value: parse(value)?,
        },
        ("expect-focus", [Value::String(id)]) => Step::ExpectFocus {
            id: (!id.is_empty()).then(|| id.clone()),
        },
        _ => return Err(invalid()),
    };
    Ok(step)
}

fn needs_export(scenario: &Scenario) -> bool {
    scenario
        .steps
        .iter()
        .any(|s| matches!(s, Step::Checkpoint { .. }))
}

fn needs_import(scenario: &Scenario) -> bool {
    scenario
        .steps
        .iter()
        .any(|s| matches!(s, Step::RestoreCheckpoint { .. }))
}

// Check the actual component contract before invoking the interpreter or
// emitting calls into a generated Rust test. Do not instantiate an interpreter
// for AOT-only programs.
fn check_game_hooks(scenario: &Scenario, module: &Module) -> Result<(), CompilerError> {
    if !needs_export(scenario) {
        return Ok(());
    }
    let target = module
        .operations()
        .find(|op| {
            op.name() == "xr.component"
                && op.attribute("sym_name") == Some(scenario.component.as_str())
                && op.attribute("global") != Some("true")
        })
        .ok_or_else(|| error(format!("unknown component {}", scenario.component)))?;
    for (name, parameters, expected, signature) in [
        (
            "export-save",
            &[][..],
            Type::StringList,
            "export-save() -> [string]",
        ),
        (
            "import-save",
            &[Type::StringList][..],
            Type::Bool,
            "import-save(tokens: [string]) -> bool",
        ),
    ] {
        if name == "import-save" && !needs_import(scenario) {
            continue;
        }
        let valid = target
            .children()
            .find(|op| op.name() == "xr.callback" && op.attribute("name") == Some(name))
            .is_some_and(|callback| {
                callback
                    .parameters()
                    .is_ok_and(|p| p.iter().map(|param| &param.ty).eq(parameters))
                    && callback
                        .children()
                        .find(|op| op.name() == "xr.return")
                        .and_then(|ret| ret.operand(0)?.xr_type().ok())
                        .as_ref()
                        == Some(&expected)
            });
        if !valid {
            return Err(error(format!(
                "{} needs {signature} for game checkpoints",
                scenario.component
            )));
        }
    }
    Ok(())
}

fn aot_test(scenario: &Scenario, module: &Module) -> Result<TokenStream, CompilerError> {
    check_game_hooks(scenario, module)?;
    let name = rust_name(&scenario.component);
    let component = Ident::new_raw(&name, Span::call_site());
    let definition = serde_json::to_string(scenario)?;
    let element = module
        .operations()
        .find(|op| {
            op.name() == "xr.component"
                && op.attribute("sym_name") == Some(scenario.component.as_str())
                && op.attribute("global") != Some("true")
        })
        .ok_or_else(|| error(format!("unknown component {}", scenario.component)))?;
    let properties: BTreeMap<_, _> = element
        .children()
        .filter(|op| op.name() == "xr.property" && op.attribute("visibility") != Some("private"))
        .filter_map(|op| Some((op.attribute("name")?, op.operand(0)?.xr_type().ok()?)))
        .collect();
    let names: std::collections::BTreeSet<_> = scenario
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::ExpectProperty { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let mut getters = TokenStream::new();
    for name in names {
        let variant = match properties.get(name) {
            Some(Type::Bool) => quote!(Bool),
            Some(Type::Int) => quote!(Int),
            Some(Type::Float) => quote!(Float),
            Some(Type::Length) => quote!(Length),
            Some(Type::String) => quote!(String),
            Some(Type::StringList) => quote!(StringList),
            Some(Type::IntList) => quote!(IntList),
            Some(_) => {
                return Err(error(format!(
                    "property {name} has an unsupported AOT assertion type"
                )));
            }
            None => return Err(error(format!("unknown public property {name}"))),
        };
        let getter = format_ident!("get_{}", rust_name(name));
        getters.extend(quote! {
            #name => ::xrack_testing::value_json(&::xrack_runtime::Value::#variant(ui.#getter()))
                .ok_or_else(|| format!("property {name} is not available for assertions")),
        });
    }
    let run = if needs_export(scenario) {
        let restore = if needs_import(scenario) {
            quote!(|tokens| {
                let mut fresh = #component::new();
                if fresh.invoke_import_save(tokens.to_vec()) { Ok(fresh) }
                else { Err("import-save rejected the saved state".into()) }
            })
        } else {
            quote!(|_| Err("scenario does not restore game saves".into()))
        };
        quote!(scenario.run_with_saves(#component::new(), "aot", read, |_|None,
            |ui| Ok(ui.invoke_export_save()), #restore))
    } else {
        quote!(scenario.run(#component::new(), "aot", read, |_|None))
    };
    Ok(quote! {
        #[test]
        fn xrack_declarative_ui_test() -> Result<(), String> {
            let scenario = ::xrack_testing::Scenario::parse(#definition)?;
            let read = |ui: &#component, name: &str| match name {
                #getters
                _ => Err(format!("unknown property {name}")),
            };
            let report = #run?;
            if let Some(failure) = report.failure {
                let path=failure.export().unwrap_or_else(|e|format!("export failed: {e}"));
                return Err(format!("{failure} [replay: {path}]"));
            }
            Ok(())
        }
    })
}
