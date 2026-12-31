//! Emit immutable document data for rich text literals.
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use xrack_runtime::{Color, ListItem, ListKind, StyledParagraph, StyledRun, StyledText, TableCell};

fn optional<T>(value: Option<T>, emit: impl FnOnce(T) -> TokenStream) -> TokenStream {
    match value {
        Some(value) => {
            let data = emit(value);
            quote!(::core::option::Option::Some(#data))
        }
        None => quote!(::core::option::Option::None),
    }
}

fn run_data(run: &StyledRun) -> TokenStream {
    let StyledRun { start, end, style } = run;
    let bold = style.bold;
    let italic = style.italic;
    let monospace = style.monospace;
    let strikethrough = style.strikethrough;
    let underline = style.underline;
    let overline = style.overline;
    let transform = style.transform;
    let transform = format_ident!("{transform:?}");
    let scale = optional(style.font_scale, |size| {
        let units = size.units();
        quote!(::xrack_runtime::LineScale::from_units(#units))
    });
    let tint = |Color(rgba)| quote!(::xrack_runtime::Color(#rgba));
    let color = optional(style.color, tint);
    let background = optional(style.background, tint);
    let family = optional(style.font_family.as_ref(), |value| {
        let name = value.as_str();
        quote!(::xrack_runtime::FontFamilyName::from_compiled(#name))
    });
    let size = match style.font_size {
        Some(value) => {
            let units = value.units();
            quote!(::xrack_runtime::InlineFontSize::from_units(#units))
        }
        None => quote!(::core::option::Option::None),
    };
    let weight = style.font_weight.map_or_else(
        || quote!(::core::option::Option::None),
        |w| {
            let n = w.value();
            quote!(::xrack_runtime::InlineFontWeight::new(#n))
        },
    );
    let distance = |d: xrack_runtime::TextDistance| {
        let units = d.units();
        quote!(::xrack_runtime::TextDistance::from_units(#units))
    };
    let letters = optional(style.letter_spacing, distance);
    let words = optional(style.word_spacing, distance);
    let features = optional(style.font_features.as_ref(), |settings| {
        let pairs = settings.settings().iter().map(|(tag, v)| {
            let tag = proc_macro2::Literal::byte_string(tag);
            quote!((*#tag,#v))
        });
        quote!({const F:&[([u8;4],u16)]=&[#(#pairs),*];::xrack_runtime::OpenTypeFeatures::from_compiled(F)})
    });
    let variations = optional(style.font_variations.as_ref(), |settings| {
        let pairs = settings.fixed().iter().map(|(tag, v)| {
            let tag = proc_macro2::Literal::byte_string(tag);
            quote!((*#tag,#v))
        });
        quote!({const V:&[([u8;4],i32)]=&[#(#pairs),*];::xrack_runtime::FontVariations::from_compiled(V)})
    });
    let baseline = style.baseline;
    let baseline = format_ident!("{baseline:?}");
    quote! {
        ::xrack_runtime::StyledRun {
            start: #start,
            end: #end,
            style: ::xrack_runtime::TextStyle {
                bold: #bold,
                italic: #italic,
                monospace: #monospace,
                strikethrough: #strikethrough,
                underline: #underline,overline:#overline,transform: ::xrack_runtime::TextTransform::#transform,font_scale:#scale,
                color: #color,
                background: #background,
                font_family: #family,
                font_weight:#weight,
                word_spacing:#words,letter_spacing:#letters,
                font_features:#features,font_variations:#variations,
                font_size: #size,
                baseline: ::xrack_runtime::TextBaseline::#baseline,
            },
        }
    }
}

fn list_data(ListItem { depth, kind }: ListItem) -> TokenStream {
    let kind = match kind {
        ListKind::Bullet => quote!(::xrack_runtime::ListKind::Bullet),
        ListKind::Task { checked } => quote!(::xrack_runtime::ListKind::Task { checked: #checked }),
        ListKind::Numbered { start } => {
            let start = optional(start, |n| quote!(#n));
            quote!(::xrack_runtime::ListKind::Numbered { start: #start })
        }
    };
    quote!(::xrack_runtime::ListItem { kind: #kind, depth: #depth })
}

fn width(w: xrack_runtime::TableWidth) -> TokenStream {
    match w {
        xrack_runtime::TableWidth::Auto => quote!(::xrack_runtime::TableWidth::Auto),
        xrack_runtime::TableWidth::Pixels(n) => quote!(::xrack_runtime::TableWidth::Pixels(#n)),
        xrack_runtime::TableWidth::Percent(n) => quote!(::xrack_runtime::TableWidth::Percent(#n)),
    }
}

fn page_breaks(policy: xrack_runtime::PageBreaks) -> TokenStream {
    let xrack_runtime::PageBreaks { before, after } = policy;
    quote!(::xrack_runtime::PageBreaks{before:#before, after:#after})
}

fn cell_data(cell: TableCell) -> TokenStream {
    let TableCell {
        depth,
        row,
        column,
        rows,
        columns,
        header,
        row_span,
        column_span,
        ordinal,
        anchors,
        table,
        format,
    } = cell;
    let tint = |Color(v)| quote!(::xrack_runtime::Color(#v));
    let space = |s: xrack_runtime::ParagraphSpace| {
        let u = s.units();
        quote!(::xrack_runtime::ParagraphSpace::from_units(#u))
    };

    let table_width = width(table.width);
    let spacing = space(table.spacing);
    let table_pad = optional(table.padding, space);
    let border = |edge: xrack_runtime::TableBorder| {
        let width = optional(edge.width, space);
        let color = optional(edge.color, tint);
        let style = optional(edge.style, |s| {
            let name = format_ident!("{s:?}");
            quote!(::xrack_runtime::TableBorderStyle::#name)
        });
        quote!(::xrack_runtime::TableBorder { width:#width, color:#color, style:#style })
    };
    let table_edge = border(table.border);
    let collapsed = table.collapsed;
    let float = optional(table.float, |side| {
        let side = format_ident!("{side:?}");
        quote!(::xrack_runtime::FloatSide::#side)
    });
    let breaks = page_breaks(table.page_breaks);
    let cell_width = width(format.width);
    let fill = optional(format.background, tint);
    let vertical = format.vertical;
    let vertical = format_ident!("{vertical:?}");
    let pad = optional(format.padding, |s| {
        let edges = s.into_iter().map(space);
        quote!([#(#edges),*])
    });
    let edges = format.borders.into_iter().map(border);
    quote! {::xrack_runtime::TableCell {
        depth:#depth,row:#row,column:#column,rows:#rows,columns:#columns,header:#header,
        row_span:#row_span,column_span:#column_span,ordinal:#ordinal,anchors:#anchors,
        table: ::xrack_runtime::TableFormat{float:#float,page_breaks:#breaks,width:#table_width,spacing:#spacing,padding:#table_pad,border:#table_edge,collapsed:#collapsed},
        format: ::xrack_runtime::TableCellFormat{vertical: ::xrack_runtime::TextVerticalAlignment::#vertical,background:#fill,width:#cell_width,padding:#pad,borders:[#(#edges),*]},
    }}
}

fn paragraph_data(p: &StyledParagraph) -> TokenStream {
    let StyledParagraph { start, end, style } = *p;
    let alignment = optional(style.alignment, |value| {
        let name = format_ident!("{value:?}");
        quote!(::xrack_runtime::TextHorizontalAlignment::#name)
    });
    let heading = optional(style.heading, |value| {
        let name = format_ident!("{value:?}");
        quote!(::xrack_runtime::HeadingLevel::#name)
    });
    let list = optional(style.list, list_data);
    let direction = optional(style.direction, |value| {
        let name = format_ident!("{value:?}");
        quote!(::xrack_runtime::LayoutDirection::#name)
    });
    let left = style.margin_left.units();
    let right = style.margin_right.units();
    let indent = style.first_line_indent.units();
    let quote_depth = style.quote_depth;
    let rule = style.rule;
    let rule_width = width(style.rule_width);
    let list_style = style.list_style;
    let list_style = format_ident!("{list_style:?}");
    let background = optional(
        style.background,
        |Color(rgba)| quote!(::xrack_runtime::Color(#rgba)),
    );
    use xrack_runtime::ParagraphLineHeight;
    let line_height = match style.line_height {
        ParagraphLineHeight::Natural => quote!(::xrack_runtime::ParagraphLineHeight::Natural),
        ParagraphLineHeight::Multiple(scale) => {
            let units = scale.units();
            quote!(::xrack_runtime::ParagraphLineHeight::Multiple(::xrack_runtime::LineScale::from_units(#units)))
        }
        ParagraphLineHeight::Fixed(size) => {
            let units = size.units();
            quote!(match ::xrack_runtime::InlineFontSize::from_units(#units) {
                ::core::option::Option::Some(size) => ::xrack_runtime::ParagraphLineHeight::Fixed(size),
                ::core::option::Option::None => ::xrack_runtime::ParagraphLineHeight::Natural,
            })
        }
    };
    let before = style.space_before.units();
    let after = style.space_after.units();
    let breaks = page_breaks(style.page_breaks);
    let no_wrap = style.no_wrap;
    let cell = optional(style.cell, cell_data);
    quote! {
        ::xrack_runtime::StyledParagraph {
            start: #start, end: #end,
            style: ::xrack_runtime::ParagraphStyle {
                alignment: #alignment, direction: #direction, heading: #heading,
                list: #list,list_style: ::xrack_runtime::ListStyle::#list_style, cell: #cell,rule_width:#rule_width,
                space_before: ::xrack_runtime::ParagraphSpace::from_units(#before),
                space_after: ::xrack_runtime::ParagraphSpace::from_units(#after),
                margin_left: ::xrack_runtime::ParagraphSpace::from_units(#left),
                margin_right: ::xrack_runtime::ParagraphSpace::from_units(#right),
                first_line_indent: ::xrack_runtime::TextDistance::from_units(#indent),
                no_wrap:#no_wrap, page_breaks:#breaks, quote_depth: #quote_depth, rule: #rule, line_height: #line_height, background: #background,
            },
        }
    }
}

pub(crate) fn declaration(name: &Ident, text: &StyledText, shared: &TokenStream) -> TokenStream {
    let plain = text.text();
    let runs = text.runs().iter().map(run_data);
    let links = text.links().iter().map(|link| {
        let start = link.start;
        let end = link.end;
        let href = link.href.as_ref();
        quote! {
            ::xrack_runtime::StyledLink {
                start: #start, end: #end, href: ::std::borrow::Cow::Borrowed(#href),
            }
        }
    });
    let anchors = text.anchors().iter().map(|a| {
        let start = a.start;
        let name = a.name.as_ref();
        quote! { ::xrack_runtime::StyledAnchor {
            start: #start, name: ::std::borrow::Cow::Borrowed(#name),
        } }
    });
    let paragraphs = text.paragraphs().iter().map(paragraph_data);
    quote! {
        #shared static #name: ::xrack_runtime::StyledText = {
            static RUNS: &[::xrack_runtime::StyledRun] = &[#(#runs),*];
            static LINKS: &[::xrack_runtime::StyledLink] = &[#(#links),*];
            static PARAGRAPHS: &[::xrack_runtime::StyledParagraph] = &[#(#paragraphs),*];
            static ANCHORS: &[::xrack_runtime::StyledAnchor] = &[#(#anchors),*];
            static DOCUMENT: ::xrack_runtime::CompiledStyledText =
                ::xrack_runtime::CompiledStyledText::new(#plain, RUNS, LINKS, PARAGRAPHS, ANCHORS);
            ::xrack_runtime::StyledText::from_compiled(&DOCUMENT)
        };
    }
}
