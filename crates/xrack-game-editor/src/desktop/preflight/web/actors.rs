//! Emit typed host adapters for the normal XRack AOT compiler. The model
//! and the original actor interface have already passed native preflight.
use crate::{
    invalid,
    logic::{ports, script::Script},
};
use std::io::{self, Write};
use xrack_compiler::{
    ast::{Callback, Member, Type},
    semantic::rust_name,
};

pub(super) fn variant(ty: &Type) -> io::Result<&'static str> {
    match ty {
        Type::Int => Ok("Int"),
        Type::Float => Ok("Float"),
        Type::Bool => Ok("Bool"),
        Type::String => Ok("String"),
        Type::Vector3D => Ok("Vector3D"),
        Type::Length => Ok("Length"),
        Type::IntList => Ok("IntList"),
        Type::StringList => Ok("StringList"),
        _ => Err(invalid("Unsupported portable host type")),
    }
}
pub(super) fn arguments(cb: &Callback, signal: bool) -> io::Result<String> {
    let mut out = Vec::new();
    for (index, p) in cb.parameters.iter().enumerate() {
        let value = if !signal {
            format!("a{index}")
        } else if cb.parameters.len() == 1 {
            "(*args).clone()".into()
        } else {
            format!("args.{index}.clone()")
        };
        out.push(format!(
            "::xrack_runtime::Value::{}({value})",
            variant(&p.ty)?
        ));
    }
    Ok(out.join(","))
}
pub(super) fn actor(out: &mut Vec<u8>, index: usize, text: &str) -> io::Result<()> {
    let spec = Script::parse(text)?;
    let file = format!("actor-{index}.xr");
    let mut ast =
        xrack_compiler::parse_document(text, &file, Some(&[])).map_err(io::Error::other)?;
    // Validate the unmodified document first. Only this private adapter
    // module can read and restore the actor's checked scalar storage.
    xrack_compiler::prepare_runtime_module(&ast, &file, Some(&[])).map_err(io::Error::other)?;
    for member in &mut ast.components[0].members {
        if let Member::Property(p) = member {
            p.visibility = "in-out".into();
        }
    }
    let generated =
        xrack_compiler::generate_document(&ast, &file, Some(&[])).map_err(io::Error::other)?;
    writeln!(out,"mod actor_{index} {{mod generated {{ {generated} }}
        use ::xrack_game_editor::logic::host::portable::{{Instance,Script,StoredScalar,Property}};
        use ::xrack_runtime::Value;
        use ::xrack_ecs::ScalarType;
        pub(super) fn install(){{::xrack_game_editor::logic::host::portable::register({text:?},build);}}
        fn build()->(Script,Instance,Vec<StoredScalar>){{
            let mut program=Script::default();
            let mut binding=Instance::default();
            let mut storage=Vec::new();
            let mut actor=generated::ActorLogic::new();")?;
    for channel in &spec.outputs {
        writeln!(out, "program.outputs.insert({channel:?}.into());")?;
    }
    for req in &spec.requests {
        let via = match &req.via {
            Some((c, p)) => format!("Some(({c:?}.into(),{p:?}.into()))"),
            None => "None".to_owned(),
        };
        writeln!(
            out,
            "program.requests.push(::xrack_game_editor::logic::fields::Access{{via:{via},owner:{:?}.into(),path:{:?}.into(),kind: ::xrack_game_editor::logic::fields::Kind::{:?},write:{}}});",
            req.owner, req.path, req.kind, req.write
        )?;
    }
    for (name, p) in &spec.ports {
        if p.pure {
            continue;
        }
        let params = p
            .parameters
            .iter()
            .map(|(n, t)| format!("({n:?}.into(),ScalarType::{t:?})"))
            .collect::<Vec<_>>()
            .join(",");
        let result = p
            .result
            .map_or_else(|| "None".into(), |v| format!("Some(ScalarType::{v:?})"));
        writeln!(
            out,
            "program.ports.insert({name:?}.into(),::xrack_game_editor::logic::ports::Port{{name:{name:?}.into(),pure:false,event:{},parameters:vec![{params}],result:{result}}});",
            p.event
        )?;
    }
    for member in &ast.components[0].members {
        let Member::Callback(cb) = member else {
            continue;
        };
        if cb.method || cb.private {
            continue;
        }
        let label = &cb.name;
        let name = rust_name(label);
        if cb.signal {
            if spec.ports.get(label).is_some_and(|p| p.event) {
                continue;
            }
            let args = arguments(cb, true)?;
            writeln!(
                out,
                "{{let host=binding.host.clone();binding.slots.push(actor.r#{name}().connect(move |args|host.emit({label:?},vec![{args}])));}}"
            )?;
        } else {
            let args = arguments(cb, false)?;
            let signature = (0..cb.parameters.len())
                .map(|i| format!("a{i}"))
                .collect::<Vec<_>>()
                .join(",");
            let call = format!("host.call({label:?},&[{args}])");
            let body = if let Some(t) = &cb.return_type {
                format!(
                    "match {call}{{Some(Value::{}(v))=>v,_=>Default::default()}}",
                    variant(t)?
                )
            } else {
                format!("let _={call};")
            };
            writeln!(
                out,
                "{{let host=binding.host.clone();actor.on_{name}(move|{signature}|{{{body}}});}}"
            )?;
        }
    }
    writeln!(
        out,
        "let actor=::std::rc::Rc::new(::std::cell::RefCell::new(actor));"
    )?;
    for p in &spec.properties {
        let field = rust_name(&p.name);
        let tag = variant(&p.ty)?;
        writeln!(out,"program.properties.push(Property{{name:{:?}.into(),visibility:{:?}.into()}});
            {{let get=actor.clone();let set=actor.clone();storage.push(StoredScalar::new(
                move|| Value::{tag}(get.borrow().get_{field}()),
                move|value|{{let Value::{tag}(value)=value else{{return Err(::std::io::Error::other(\"Invalid saved scalar\"));}};set.borrow_mut().set_{field}(value);Ok(())}}));}}",p.name,p.visibility)?;
    }
    for member in &ast.components[0].members {
        let Member::Callback(cb) = member else {
            continue;
        };
        if cb.name != "tick" && !spec.ports.get(&cb.name).is_some_and(|p| p.event) {
            continue;
        }
        let name = if cb.name == "tick" {
            "invoke_tick".into()
        } else {
            format!("emit_{}", rust_name(&cb.name))
        };
        let mut unpack = Vec::new();
        let mut values = Vec::new();
        for (i, p) in cb.parameters.iter().enumerate() {
            if ports::kind(&p.ty).is_none() {
                return Err(invalid("Unsupported actor event parameter"));
            }
            unpack.push(format!("Value::{}(v{i})", variant(&p.ty)?));
            values.push(format!("(*v{i}).clone()"));
        }
        writeln!(out,"{{let receiver=actor.clone();binding.entry({:?},move|args|{{
            if let [{}]=args{{receiver.borrow_mut().{name}({});Ok(())}}else{{Err(::std::io::Error::other(\"Invalid actor event\"))}}
        }});}}",cb.name,unpack.join(","),values.join(","))?;
    }
    writeln!(out, "(program,binding,storage)}}}}")?;
    Ok(())
}
