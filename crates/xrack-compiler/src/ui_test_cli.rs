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

fn load_program(path: &Path, text: &str) -> Result<(Program, Vec<String>), CompilerError> {
    let mut preview = xrack_compiler::prepare_preview(text, filename(path)?, BTreeMap::new())?;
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
    if aot {
        let generated = xrack_compiler::compile(&target_text, filename(&target)?)?;
        let module = Module::parse(&generated.mlir).map_err(error)?;
        let test = aot_test(&scenario, &module)?;
        let rust = generated.rust;
        return super::write_output(output, super::rust_source(quote!(#rust #test)));
    }
    let (program, components) = load_program(&target, &target_text)?;
    let instance = create(&program, &components, &scenario.component)?;
    let report = scenario
        .run(instance, "interpreter", read_property, |instance| {
            instance.take_error().map(|error| error.to_string())
        })
        .map_err(error)?;
    super::write_output(output, serde_json::to_string_pretty(&report)?)?;
    if let Some(failure) = report.failure {
        return Err(error(format!("{}: {failure}", path.display())));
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
    let (program, components) = load_program(path, text)?;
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

fn aot_test(scenario: &Scenario, module: &Module) -> Result<TokenStream, CompilerError> {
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
    Ok(quote! {
        #[test]
        fn xrack_declarative_ui_test() -> Result<(), String> {
            let scenario = ::xrack_testing::Scenario::parse(#definition)?;
            let report = scenario.run(
                #component::new(),
                "aot",
                |ui, name| match name {
                    #getters
                    _ => Err(format!("unknown property {name}")),
                },
                |_| None,
            )?;
            if let Some(failure) = report.failure {
                return Err(failure.to_string());
            }
            Ok(())
        }
    })
}
