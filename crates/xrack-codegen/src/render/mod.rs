use super::*;
use xrack_syntax::item_schema::BindingPlan as Plan;
use xrack_syntax::property::PropertyId as Prop;

/// Specialized dispatch keys are constants. All other declarations
/// resolve their process-local ID once per binding, on first use.
pub(super) fn property_key(key: &str) -> TokenStream {
    if let Some(symbol) = Prop::parse(key).and_then(Prop::symbol) {
        let id = format_ident!("{}", symbol);
        quote!(::xrack_runtime::PropertyId::#id)
    } else {
        quote!(::xrack_runtime::scene_key!(#key))
    }
}

/// Ordinary expression values must type check against their receiver's
/// declaration in generated Rust. Resources, computed state and the placement
/// of a component instance already have a prepared scene representation.
fn scene_write(site: ElementSite<'_, '_>, key: &str, value: TokenStream) -> TokenStream {
    use xrack_syntax::item_schema::fields;
    let name = site.name;
    if let Some(kind) = site.element.item_kind()
        && let Some(id) = Prop::parse(key)
        && let Some(decl) = kind.declaration().property_by_id(id)
        && decl.typed_scene_input()
    {
        let module = format_ident!("{}", fields::module_name(kind));
        let field = format_ident!("{}", fields::field_name(id));
        return quote!(#name.bind_field(::xrack_runtime::fields::#module::#field,#value););
    }
    let id = property_key(key);
    quote!(#name.write_input(#id,#value);)
}

mod bindings;
mod children;
mod handles;
mod registrations;
mod views;

/// Compile-time identity of the node being emitted. Statement order is kept in
/// the caller's output stream, and only recursive phases allocate child names.
#[derive(Clone, Copy)]
struct ElementSite<'a, 's> {
    element: OperationRef<'a>,
    scope: &'s VisualScope<'s>,
    name: &'s Ident,
    kind: Option<ItemKind>,
    key: &'a str,
}

impl<'a> Generator<'a> {
    pub(super) fn render_element(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
        out: &mut TokenStream,
        next: &mut usize,
        render_content: RenderContent,
    ) -> Result<Ident, String> {
        let mut guards = element.children_of(OperationKind::ShowIf).peekable();
        if guards.peek().is_none() {
            return self.render_element_body(element, scope, out, next, render_content);
        }
        let close = element
            .item_kind()
            .and_then(picker_value)
            .map(|_| {
                let popup = picker_field(element_key(element)?);
                Ok::<_, String>(quote!(self.__state.#popup.close();))
            })
            .transpose()?;
        if self.use_visual_plan
            && guards
                .peek()
                .is_some_and(|guard| guard.is_statically_hidden())
        {
            let name = format_ident!("__xr_hidden_{}", *next);
            *next += 1;
            out.extend(quote!(let #name = { #close ::xrack_runtime::Node::hidden() };));
            return Ok(name);
        }
        let guards = guards
            .map(|guard| self.visual_value(guard, scope))
            .collect::<Result<Vec<_>, _>>()?;
        let mut body = TokenStream::new();
        let name = self.render_element_body(element, scope, &mut body, next, render_content)?;
        out.extend(quote! {
            let #name = if #((#guards) &&)* true {
                #body
                #name
            } else {
                #close
                ::xrack_runtime::Node::hidden()
            };
        });
        Ok(name)
    }

    pub(super) fn canvas_pixel_readers(
        &self,
        op: OperationRef<'a>,
    ) -> Result<(TokenStream, TokenStream, TokenStream), String> {
        let (Type::Record(drawing), Type::RecordList(sources)) = (
            value_type(self.operand(op, 0)?)?,
            value_type(self.operand(op, 1)?)?,
        ) else {
            return Err("invalid Canvas pixel operation sources".into());
        };
        let (convert, read) = self.canvas_snapshot_readers(drawing.clone())?;
        let convert_sources = if drawing == sources {
            convert.clone()
        } else {
            if self.record_field_type(drawing, "commands")?
                != self.record_field_type(sources.clone(), "commands")?
            {
                return Err(
                    "Canvas pixel operation sources require the same command model type".into(),
                );
            }
            self.canvas_snapshot_readers(sources)?.0
        };
        Ok((convert, convert_sources, read))
    }

    pub(super) fn canvas_snapshot_readers(
        &self,
        record: Box<str>,
    ) -> Result<(TokenStream, TokenStream), String> {
        let Type::RecordList(commands) = self.record_field_type(record.clone(), "commands")? else {
            return Err("invalid command model in Canvas snapshot source".into());
        };
        let resource_directory =
            if self.record_field_type(record.clone(), "resource-directory") == Ok(Type::String) {
                quote!(source.resource_directory)
            } else {
                quote!(::std::string::String::new())
            };
        let viewport_id =
            if self.record_field_type(record.clone(), "viewport-id") == Ok(Type::String) {
                quote!(source.viewport_id)
            } else {
                quote!(::std::string::String::new())
            };
        let item_bounds = if [
            ("item-bounds.valid", Type::Bool),
            ("item-bounds.width", Type::Length),
            ("item-bounds.height", Type::Length),
            ("item-bounds.clip", Type::Bool),
        ]
        .into_iter()
        .all(|(field, ty)| self.record_field_type(record.clone(), field) == Ok(ty))
        {
            quote!(source.item_bounds.valid.then_some((
                [source.item_bounds.width, source.item_bounds.height],
                source.item_bounds.clip,
            )))
        } else {
            quote!(::core::option::Option::None)
        };
        let [view_width, view_height, content_width, content_height] = [
            "viewport-width",
            "viewport-height",
            "content-width",
            "content-height",
        ]
        .map(|axis| {
            if self.record_field_type(record.clone(), &format!("layout-axes.{axis}"))
                == Ok(Type::Bool)
            {
                let axis = ident(axis);
                quote!(source.layout_axes.#axis)
            } else {
                quote!(false)
            }
        });
        let record = ty(&Type::Record(record));
        let fields = xrack_syntax::builtins::CANVAS_SNAPSHOT_SOURCE_FIELDS
            .iter()
            .map(|(name, _)| ident(name));
        let convert = quote!(|source: #record| ::xrack_runtime::CanvasSnapshotSource {
            #(#fields: source.#fields,)*
            resource_directory: #resource_directory,
            viewport_id: #viewport_id,
            item_bounds: #item_bounds,
            viewport_follows_layout: [#view_width, #view_height],
            content_follows_layout: [#content_width, #content_height],
            commands: source.commands,
        });
        Ok((convert, self.canvas_record_reader(commands)?))
    }

    fn canvas_command_reader(&self, binding: OperationRef<'a>) -> Result<TokenStream, String> {
        let Some(Type::RecordList(record)) = operand_type(binding) else {
            return Err("invalid canvas command model".into());
        };
        self.canvas_record_reader(record)
    }

    fn canvas_record_reader(&self, record: Box<str>) -> Result<TokenStream, String> {
        let read = xrack_syntax::builtins::CANVAS_COMMAND_FIELDS
            .iter()
            .map(|(name, _)| {
                let field = ident(name);
                if *name == "source" {
                    quote!(source: row.source.clone().into(),)
                } else {
                    quote!(#field: row.#field.clone(),)
                }
            });
        let enums = xrack_syntax::builtins::CANVAS_ENUM_FIELDS
            .iter()
            .map(|(name, variants)| {
                let field = ident(name);
                let ty = ty(&self.record_field_type(record.clone(), name)?);
                let names = variants.iter().map(|name| ident(name));
                let indices = (0..variants.len()).map(Literal::usize_unsuffixed);
                Ok(quote!(#field: match &row.#field { #(#ty::#names => #indices,)* },))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let paints = xrack_syntax::builtins::CANVAS_PAINT_PROPERTIES.iter().map(|name| {
            let paint = ident(name);
            let mode_ty = ty(&self.record_field_type(record.clone(), &format!("{name}.mode"))?);
            let modes = xrack_syntax::builtins::CANVAS_PAINT_MODES.iter().map(|name| ident(name));
            let indices = (0..xrack_syntax::builtins::CANVAS_PAINT_MODES.len()).map(Literal::usize_unsuffixed);
            let hatch_ty = ty(&self.record_field_type(record.clone(), &format!("{name}.hatch"))?);
            let hatches = xrack_syntax::builtins::CANVAS_HATCH_MODES.iter().map(|name| ident(name));
            let hatch_indices = (0..xrack_syntax::builtins::CANVAS_HATCH_MODES.len()).map(Literal::usize_unsuffixed);
            let fields = xrack_syntax::builtins::CANVAS_PAINT_FIELDS.iter().map(|(name, _)| ident(name));
            Ok(quote! {
                #paint: {
                    let mode = match &row.#paint.mode { #(#mode_ty::#modes => #indices,)* };
                    (mode != 0).then(|| ::std::boxed::Box::new(::xrack_runtime::CanvasPaintData {
                        mode, hatch: match &row.#paint.hatch { #(#hatch_ty::#hatches => #hatch_indices,)* },
                        #(#fields: row.#paint.#fields.clone(),)*
                    }))
                },
            })
        }).collect::<Result<Vec<_>, String>>()?;
        let small_caps =
            if self.record_field_type(record.clone(), "font-small-caps") == Ok(Type::Bool) {
                quote!(row.font_small_caps)
            } else {
                quote!(false)
            };
        let oblique = if self.record_field_type(record.clone(), "font-oblique") == Ok(Type::Bool) {
            quote!(row.font_oblique)
        } else {
            quote!(false)
        };
        let path_in_canvas_space =
            if self.record_field_type(record.clone(), "path-in-canvas-space") == Ok(Type::Bool) {
                quote!(row.path_in_canvas_space)
            } else {
                quote!(false)
            };
        let row_ty = ty(&Type::Record(record));
        Ok(quote!(|row: &#row_ty| {
            let mut inputs = ::xrack_runtime::CanvasCommandInputs::default();
            inputs.track(&row.dashes);
            inputs.track(&row.dash_lengths);
            inputs.track(&row.clip_paths);
            ::core::option::Option::Some(::xrack_runtime::CanvasCommandData {
                inputs,
                #(#read)*
                #(#enums)*
                #(#paints)*
                font_small_caps: #small_caps,
                font_oblique: #oblique,
                path_in_canvas_space: #path_in_canvas_space,
                dash_lengths: row.dash_lengths.snapshot().iter().map(|dash| dash.length.0).collect(),
                source_region: [row.source_region.x, row.source_region.y, row.source_region.width, row.source_region.height],
                source_sample: row.source_sample.enabled.then_some([
                    row.source_sample.x, row.source_sample.y, row.source_sample.width, row.source_sample.height,
                ]),
                clip: row.clip.enabled.then_some([row.clip.x, row.clip.y, row.clip.width, row.clip.height]),
            })
        }))
    }

    fn render_element_body(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
        out: &mut TokenStream,
        next: &mut usize,
        render_content: RenderContent,
    ) -> Result<Ident, String> {
        let name = format_ident!("__xr_node_{}", *next);
        *next += 1;
        let binding_op = self.begin_element_node(element, scope, out, &name)?;
        self.render_state_selection(element, scope, out)?;
        let site = ElementSite {
            element,
            scope,
            name: &name,
            kind: element.item_kind(),
            key: element_key(element)?,
        };
        self.emit_node_handles(site, out)?;
        let plan = if self.use_visual_plan {
            xrack_resources::ScenePlan::render(element)?
        } else {
            None
        };
        // Dynamic mounts and rows use their own runtime identity, not a
        // declaration number shared across instances.
        let track = plan.is_some_and(|plan| {
            plan.local() != 0 && plan.local() & xrack_runtime::RenderPlan::STRUCTURE == 0
        });
        if track {
            out.extend(quote!(let __xr_reads=::xrack_runtime::RenderReadScope::begin();));
        }
        self.emit_element_bindings(site, out, binding_op)?;
        if track {
            out.extend(quote!(__xr_reads.finish(&mut #name);));
        }
        if let Some(plan) = plan {
            let std::ops::Range { start, end } = plan.declarations();
            let local = plan.local();
            let subtree = plan.subtree();
            // A private panel edit can shift every subsequent module-wide span.
            // In iteration builds keep both bounds in one launcher word so the
            // unchanged crates stay byte-identical and preview IDs stay unique.
            let render_plan = if let Some(bank) = self.bank {
                let packed = bank.word(u64::from(start) | (u64::from(end) << 32));
                quote!({
                    let span = #packed;
                    ::xrack_runtime::RenderPlan::new(
                        span as ::core::primitive::u32,
                        (span >> 32) as ::core::primitive::u32,
                        #local,
                        #subtree,
                    )
                })
            } else {
                quote!(::xrack_runtime::RenderPlan::new(#start, #end, #local, #subtree))
            };
            out.extend(quote! { #name.set_render_plan(#render_plan); });
        }
        self.emit_window_registrations(site, out)?;
        if self.emit_special_content(site, out, next)? {
            return Ok(name);
        }
        self.emit_child_content(site, out, next, render_content)?;
        self.emit_scene_events(site, out)?;
        self.finish_element_node(site, out, next)?;
        if site.kind == Some(ItemKind::CustomItem) && site.key != "root" {
            out.extend(crate::item_api::connect(element, &name)?);
        }
        Ok(name)
    }

    fn begin_element_node(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
        out: &mut TokenStream,
        name: &Ident,
    ) -> Result<OperationKind, String> {
        let id = element.attr("id")?;
        let id = if id.is_empty() {
            quote!(::core::option::Option::None)
        } else {
            quote!(::core::option::Option::Some(#id))
        };
        let binding_op = if element.kind() == OperationKind::Instance {
            let key = element_key(element)?;
            let ui = if let Some(&slot) = scope.row_delegates.get(key) {
                let slot = Literal::usize_unsuffixed(slot);
                quote!(__xr_delegates.#slot)
            } else {
                let instance = instance_field(key);
                quote!(self.__state.#instance)
            };
            out.extend(quote! {
                let mut #name = #ui.render();
                #name.set_static_id(#id);
            });
            OperationKind::LayoutBind
        } else {
            let (kind, application_window) = scene_element(element.require_item_kind()?);
            let variant = format_ident!("{}", kind.name());
            out.extend(quote! {
                let mut #name = ::xrack_runtime::Node::new(::xrack_runtime::ItemKind::#variant, #id);
            });
            if application_window {
                out.extend(quote!(#name.set_application_window(true);));
            }
            let handler = element
                .children_of(OperationKind::Handler)
                .find(|child| child.attribute("name") == Some("clicked"));
            if (element.attribute("id").is_some_and(|name| !name.is_empty())
                || kind == ItemKind::Button
                || handler.is_some())
                && let Some(location) = element.source_location()
            {
                let component = self.component_name;
                let location = trace_location(self.trace_entry, location);
                let handler = handler
                    .and_then(OperationRef::source_location)
                    .map(|at| trace_location(self.trace_entry, at))
                    .map_or_else(
                        || quote!(::core::option::Option::None),
                        |location| quote!(::core::option::Option::Some(#location)),
                    );
                out.extend(quote! {
                    {
                        static __XRACK_TRACE_SOURCE: ::xrack_runtime::action_trace::ActionSource =
                            ::xrack_runtime::action_trace::ActionSource {
                                component: ::std::borrow::Cow::Borrowed(#component),
                                element: #location,
                                handler: #handler,
                            };
                        #name.set_action_source(::xrack_runtime::action_trace::ActionSourceRef::Compiled(
                            &__XRACK_TRACE_SOURCE,
                        ));
                    }
                });
            }
            if kind == ItemKind::StackPage {
                let route = element.attr("id")?;
                out.extend(quote!(#name.write_input("__stack-route", #route.to_owned());));
            }
            if element.attribute("delegate").is_some() {
                out.extend(quote!(#name.write_input("__item-delegate", true);));
            }
            OperationKind::Bind
        };
        Ok(binding_op)
    }
}
