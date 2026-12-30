//! Read-only text operations shared by compilation, tooling and both backends.
use crate::{
    ast::Type,
    builtins::{BuiltinSignature, ItemKind, item_text_selection_kind},
};

/// Only collect the information a component actually uses.
pub type Requirements = u16;

pub const SOURCE: Requirements = 1;
pub const DISPLAY: Requirements = 2;
pub const MEASURE: Requirements = 4;
pub const POSITIONS: Requirements = 8;
pub const CURSOR: Requirements = 16;
pub const LINKS: Requirements = 32;
pub const PREEDIT: Requirements = 64;
pub const LENGTH: Requirements = 128;

pub const HOVER: Requirements = 256;
pub const FORMATTING: Requirements = 512;
pub const PARAGRAPH: Requirements = 1024;
pub const SELECTION_LINK: Requirements = 2048;
pub const DIRECTION: Requirements = 4096;

pub fn requirements(name: &str) -> Option<Requirements> {
    Some(match name {
        "get-text" | "get-formatted-text" | "is-right-to-left" => SOURCE,
        "text-length" => LENGTH,
        "display-text" => DISPLAY,
        "preedit-text" => PREEDIT,
        "content-width" | "content-height" | "line-count" | "truncated" => MEASURE,
        "cursor-rectangle" => CURSOR,
        "position-at" | "position-to-rectangle" => POSITIONS,
        "hovered-link" => HOVER,
        "link-at" => LINKS,
        "selection-link" => FORMATTING | SELECTION_LINK,
        "paragraph-margin-left"
        | "paragraph-margin-right"
        | "first-line-indent"
        | "paragraph-line-height"
        | "paragraph-line-height-factor"
        | "quote-depth"
        | "paragraph-background"
        | "horizontal-rule" => PARAGRAPH,
        "table-depth"
        | "table-cell-vertical-alignment"
        | "table-row-span"
        | "table-column-span"
        | "table-width-percent"
        | "table-preferred-width"
        | "table-column-width"
        | "table-column-width-percent"
        | "table-cell-spacing" => PARAGRAPH,
        "selection-font-weight"
        | "selection-font-weight-state"
        | "selection-letter-spacing"
        | "selection-letter-spacing-state"
        | "selection-word-spacing"
        | "selection-word-spacing-state"
        | "selection-font-features"
        | "selection-font-features-state"
        | "selection-font-variations"
        | "selection-font-variations-state" => FORMATTING,
        "paragraph-direction" => PARAGRAPH | DIRECTION,
        "paragraph-alignment"
        | "table-row"
        | "table-column"
        | "table-rows"
        | "table-columns"
        | "table-header"
        | "heading-level"
        | "list-marker"
        | "list-depth"
        | "task-checked"
        | "paragraph-space-before"
        | "paragraph-space-after" => PARAGRAPH,
        "selection-bold"
        | "selection-font-family"
        | "selection-font-size"
        | "selection-text-color"
        | "selection-text-background"
        | "selection-font-family-state"
        | "selection-font-size-state"
        | "selection-text-color-state"
        | "selection-text-background-state"
        | "selection-italic"
        | "selection-underline"
        | "selection-strikethrough"
        | "selection-overline"
        | "selection-monospace"
        | "selection-superscript"
        | "selection-subscript" => FORMATTING,
        _ => return None,
    })
}

pub fn property(kind: ItemKind, name: &str) -> Option<Type> {
    requirements(name)?;
    if item_text_selection_kind(kind) || matches!(kind, ItemKind::Text | ItemKind::Label) {
        kind.declaration().read_only_type(name)
    } else {
        None
    }
}

pub struct Method {
    pub signature: BuiltinSignature,
    pub inputs: &'static [Type],
    pub output: Type,
}

pub const METHODS: &[Method] = &[
    Method {
        signature: BuiltinSignature {
            name: "get-text",
            parameters: &["start: int", "end: int"],
            result: Some("string"),
            documentation: "Reads committed text between two UTF-8 byte offsets, clamped down to grapheme boundaries. Password editors return an empty string.",
        },
        inputs: &[Type::Int, Type::Int],
        output: Type::String,
    },
    Method {
        signature: BuiltinSignature {
            name: "get-formatted-text",
            parameters: &["start: int", "end: int"],
            result: Some("styled-text"),
            documentation: "Returns a committed UTF-8 range with styles and links rebased to the selection. Password editors return an empty styled value.",
        },
        inputs: &[Type::Int, Type::Int],
        output: Type::StyledText,
    },
    Method {
        signature: BuiltinSignature {
            name: "is-right-to-left",
            parameters: &["start: int", "end: int"],
            result: Some("bool"),
            documentation: "Tests the first strong direction of committed text in the UTF-8 byte range. Empty, neutral and password ranges return false.",
        },
        inputs: &[Type::Int, Type::Int],
        output: Type::Bool,
    },
    Method {
        signature: BuiltinSignature {
            name: "position-at",
            parameters: &["x: length", "y: length"],
            result: Some("int"),
            documentation: "Returns the nearest committed UTF-8 caret offset at a local logical point, or -1 before layout.",
        },
        inputs: &[Type::Length, Type::Length],
        output: Type::Int,
    },
    Method {
        signature: BuiltinSignature {
            name: "position-to-rectangle",
            parameters: &["offset: int"],
            result: Some("bounds2d"),
            documentation: "Maps a committed UTF-8 byte offset to local caret bounds in the current text layout. The rectangle is invalid before layout.",
        },
        inputs: &[Type::Int],
        output: Type::Bounds2D,
    },
];

pub const LINK_AT: Method = Method {
    signature: BuiltinSignature {
        name: "link-at",
        parameters: &["x: length", "y: length"],
        result: Some("string"),
        documentation: "Returns the destination of a visible link at a local logical point, or an empty string.",
    },
    inputs: &[Type::Length, Type::Length],
    output: Type::String,
};

pub fn method(kind: ItemKind, name: &str) -> Option<&'static Method> {
    if name == LINK_AT.signature.name && kind.declaration().property("hovered-link").is_some() {
        return Some(&LINK_AT);
    }
    if !item_text_selection_kind(kind) {
        return None;
    }
    METHODS.iter().find(|method| method.signature.name == name)
}
