use proc_macro2::{Ident, TokenStream};
use quote::quote;
use xrack_runtime::StyledText;

pub(crate) fn declaration(name: &Ident, text: &StyledText, shared: &TokenStream) -> TokenStream {
    let plain = text.text();
    let runs = text.runs().iter().map(|run| {
        let start = run.start;
        let end = run.end;
        let style = &run.style;
        let bold = style.bold;
        let italic = style.italic;
        let monospace = style.monospace;
        let strikethrough = style.strikethrough;
        let underline = style.underline;
        let tint = |value: Option<xrack_runtime::Color>| match value {
            Some(color) => {
                let rgba = color.0;
                quote!(::core::option::Option::Some(::xrack_runtime::Color(#rgba)))
            }
            None => quote!(::core::option::Option::None),
        };
        let color = tint(style.color);
        let background = tint(style.background);
        let family=style.font_family.as_ref().map_or_else(||quote!(::core::option::Option::None),|value|{
            let family=value.as_str();
            quote!(::core::option::Option::Some(::xrack_runtime::FontFamilyName::from_compiled(#family)))
        });
        let size=style.font_size.map_or_else(||quote!(::core::option::Option::None),|value|{
            let units=value.units();
            quote!(::xrack_runtime::InlineFontSize::from_units(#units))
        });
        let baseline=quote::format_ident!("{}",format!("{:?}",style.baseline));
        quote! {
            ::xrack_runtime::StyledRun {
                start: #start,
                end: #end,
                style: ::xrack_runtime::TextStyle {
                    bold: #bold,
                    italic: #italic,
                    monospace: #monospace,
                    strikethrough: #strikethrough,
                    underline: #underline,
                    color: #color,
                    background: #background,
                    font_family: #family,
                    font_size: #size,
                    baseline: ::xrack_runtime::TextBaseline::#baseline,
                },
            }
        }
    });
    let links = text.links().iter().map(|link| {
        let start = link.start;
        let end = link.end;
        let href = link.href.as_ref();
        quote! {
            ::xrack_runtime::StyledLink { start: #start, end: #end, href: ::std::borrow::Cow::Borrowed(#href) }
        }
    });
    let init = if text.paragraphs().is_empty() {
        quote!(::xrack_runtime::StyledText::from_compiled_parts(#plain, &[#(#runs),*], LINKS))
    } else {
        let paragraphs=text.paragraphs().iter().map(|p|{
            let start=p.start;
            let end=p.end;
            let alignment=p.style.alignment.map_or_else(||quote!(::core::option::Option::None),|value|{
                let name=quote::format_ident!("{}",format!("{value:?}"));
                quote!(::core::option::Option::Some(::xrack_runtime::TextHorizontalAlignment::#name))
            });
            let heading=p.style.heading.map_or_else(||quote!(::core::option::Option::None),|value|{
                let name=quote::format_ident!("{}",format!("{value:?}"));
                quote!(::core::option::Option::Some(::xrack_runtime::HeadingLevel::#name))
            });
            let list=p.style.list.map_or_else(||quote!(::core::option::Option::None), |item|{
                let depth=item.depth;
                let kind=match item.kind{
                    xrack_runtime::ListKind::Bullet=>quote!(::xrack_runtime::ListKind::Bullet),
                    xrack_runtime::ListKind::Task{checked}=>quote!(::xrack_runtime::ListKind::Task{checked:#checked}),
                    xrack_runtime::ListKind::Numbered{start}=>{
                        let start=start.map_or_else(||quote!(::core::option::Option::None),|n|quote!(::core::option::Option::Some(#n)));
                        quote!(::xrack_runtime::ListKind::Numbered{start:#start})
                    }
                };
                quote!(::core::option::Option::Some(::xrack_runtime::ListItem{kind:#kind,depth:#depth}))
            });
            let direction=p.style.direction.map_or_else(||quote!(::core::option::Option::None),|value|{
                let name=quote::format_ident!("{}",format!("{value:?}"));
                quote!(::core::option::Option::Some(::xrack_runtime::LayoutDirection::#name))
            });
            let before=p.style.space_before.units();
            let cell=p.style.cell.map_or_else(||quote!(::core::option::Option::None),|cell|{
                let xrack_runtime::TableCell{row,column,rows,columns,header}=cell;
                quote!(::core::option::Option::Some(::xrack_runtime::TableCell{
                    row:#row,column:#column,rows:#rows,columns:#columns,header:#header
                }))
            });
            let after=p.style.space_after.units();
            quote!(::xrack_runtime::StyledParagraph{start:#start,end:#end,style: ::xrack_runtime::ParagraphStyle {
                alignment:#alignment,direction:#direction,heading:#heading,list:#list,cell:#cell,
                space_before: ::xrack_runtime::ParagraphSpace::from_units(#before),
                space_after: ::xrack_runtime::ParagraphSpace::from_units(#after)
            }})
        });
        quote!(::xrack_runtime::StyledText::from_compiled_document(#plain,&[#(#runs),*],LINKS,&[#(#paragraphs),*]))
    };
    quote! {
        #shared static #name: ::xrack_runtime::StyledText = {
            static LINKS: &[::xrack_runtime::StyledLink] = &[#(#links),*];
            #init
        };
    }
}
