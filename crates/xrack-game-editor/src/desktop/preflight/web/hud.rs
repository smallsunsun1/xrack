//! Generate an adapter for the same validated GameHud contract as Studio.
use super::super::{Editor, invalid};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use xrack_compiler::{ast::Member, semantic::rust_name};
pub(super) fn emit(out: &mut Vec<u8>, editor: &Editor, root: &Path) -> io::Result<()> {
    let interface = &editor.levels.interface;
    let Some(name) = interface.settings().and_then(|s| s.hud.as_deref()) else {
        writeln!(
            out,
            "pub(super) fn mount_hud(_: &mut super::StudioPlayer,_:super::Events)->std::io::Result<Option<super::Hud>>{{Ok(None)}}"
        )?;
        return Ok(());
    };
    let path = root.join(name);
    let entry = path
        .to_str()
        .ok_or_else(|| invalid("Expected a UTF-8 HUD file name"))?;
    let ui = interface
        .documents()
        .filter(|(p, _)| p.starts_with("ui/"))
        .map(|(p, _)| root.join(p))
        .collect::<Vec<_>>();
    let sources = ui
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "xr"))
        .cloned()
        .collect::<Vec<_>>();
    let ast = xrack_compiler::parse_document(&fs::read_to_string(&path)?, entry, Some(&sources))
        .map_err(io::Error::other)?;
    let code =
        xrack_compiler::generate_document(&ast, entry, Some(&ui)).map_err(io::Error::other)?;
    let c = ast
        .components
        .iter()
        .find(|c| c.name == "GameHud" && c.exported)
        .ok_or_else(|| invalid("Missing GameHud export"))?;
    writeln!(out,"mod overlay {{ {code} }}
        pub(super) fn mount_hud(view:&mut super::StudioPlayer,events:super::Events)->::std::io::Result<Option<super::Hud>>{{
            use ::xrack_runtime::{{ComponentExt,Value}};
            use ::xrack_game_editor::play::HudAction;
            let mut hud=overlay::GameHud::new();
            let mut slots=::xrack_runtime::SceneScope::new();
            let slot=view.dynamic_container(\"game-hud-slot\").ok_or_else(||std::io::Error::other(\"Missing GameHud slot\"))?;
            let locale=::xrack_runtime::LocaleContext::default();
            hud.set_locale_context(locale.clone());")?;
    let mut fields = vec![];
    for member in &c.members {
        match member {
            Member::Property(p) if matches!(p.visibility.as_str(), "in" | "in-out") => {
                if let Ok(tag) = super::actors::variant(&p.ty) {
                    fields.push((&p.name, tag));
                }
            }
            Member::Callback(cb)
                if cb.signal
                    && !cb.private
                    && cb
                        .parameters
                        .iter()
                        .all(|p| super::actors::variant(&p.ty).is_ok()) =>
            {
                let key = &cb.name;
                let ident = rust_name(key);
                let args = super::actors::arguments(cb, true)?;
                writeln!(
                    out,
                    "{{let events=events.clone();slots.keep(hud.r#{ident}().connect(move |args|{{if let Some(event)=HudAction::parse({key:?},&[{args}]){{events(event);}}}}));}}"
                )?;
            }
            _ => {}
        }
    }
    let names = fields
        .iter()
        .map(|p| format!("{:?}", p.0))
        .collect::<Vec<_>>()
        .join(",");
    writeln!(out,"let weak=hud.as_weak();slot.mount(hud,weak.clone());
        Ok(Some(super::Hud{{_slots:slots,locale,update:Box::new(move|session,frame|{{
            let mut hud=weak.upgrade().ok_or_else(||std::io::Error::other(\"Missing project HUD\"))?;
            frame.visit(session,[{names}],|name,value|{{match(name,value){{")?;
    for (key, tag) in fields {
        let ident = rust_name(key);
        writeln!(
            out,
            "({key:?},Value::{tag}(v))=>{{if hud.get_{ident}()!=v{{hud.set_{ident}(v);}}}},"
        )?;
    }
    writeln!(
        out,
        "_=>return Err(std::io::Error::other(\"HUD type mismatch\")),}} Ok(())}}) }})}}))}}"
    )?;
    Ok(())
}
