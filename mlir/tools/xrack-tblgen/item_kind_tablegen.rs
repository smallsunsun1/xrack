use std::io::{self, Write};
use xrack_syntax::builtins::ItemKind;

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(out, "// Generated from xrack_syntax::builtins::ItemKind.")?;
    writeln!(
        out,
        "def XR_ItemKind : I32Enum<\"ItemKind\", \"XRack built-in item kind\", ["
    )?;
    writeln!(out, "  I32EnumCase<\"Invalid\", 0>")?;
    for &kind in ItemKind::BUILTINS {
        let id = kind
            .builtin_id()
            .ok_or_else(|| io::Error::other("built-in item has no XR dialect ID"))?;
        writeln!(out, "  , I32EnumCase<\"{}\", {id}>", kind.name())?;
    }
    writeln!(out, "]> {{ let cppNamespace = \"::xrack::dialect\"; }}")?;
    writeln!(
        out,
        "def XR_ItemKindAttr : EnumAttr<Xrack_Dialect, XR_ItemKind, \"item_kind\"> {{ let assemblyFormat = \"`<` $value `>`\"; }}"
    )?;
    out.flush()
}
