//! Generated forwarding methods for the public Component interface.

use crate::{Ident, TokenStream, quote};
pub(super) fn runtime_impl(
    name: &Ident,
    init_handle: &Option<TokenStream>,
    hooks: TokenStream,
    window: TokenStream,
    table_routes: bool,
) -> TokenStream {
    let table_api = table_routes.then(|| quote! {
        impl ::xrack_runtime::capabilities::TableOperations for #name {
            fn route_table_query(
                &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                input: ::xrack_runtime::InputRoute<'_>,
            ) -> ::core::option::Option<::xrack_runtime::TableQueryResult> {
                use ::xrack_runtime::{RoutedEvent, TableQuery, TableQueryResult};
                let RoutedEvent::QueryTable(query) = *input.event() else { return ::core::option::Option::None; };
                let overridden = self.__input_path_available(scene, path, input)?;
                let child_input = input.with_root_visibility_override(overridden);
                if let ::core::option::Option::Some(result) = self.__with_delegate(scene, path, false, Some(child_input), |ui, child, rest, input| {
                    input.and_then(|input| ::xrack_runtime::ComponentExt::route_table_query(ui, child, rest, input))
                }) {
                    return result;
                }
                match query {
                    TableQuery::Copy(columns) => self.__copy_table_path(path, scene.at_path(path)?, columns, input)
                        .map(TableQueryResult::Text),
                    TableQuery::NextEdit(navigation) => self.__next_table_edit_cell(scene, path, navigation, input)
                        .map(TableQueryResult::Position),
                }
            }

            fn prepare_table_paste(
                &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                row: ::core::primitive::usize, columns: ::std::vec::Vec<::core::primitive::usize>,
            ) -> ::core::option::Option<::xrack_runtime::TablePaste> {
                ::xrack_runtime::prepare_table_paste(self, || self.as_weak(), scene, path, row, columns)
            }

            fn table_paste_stamp(
                &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
            ) -> ::core::option::Option<(::core::primitive::u64, ::core::primitive::u64)> {
                let node = scene.interactive_at_path(path)?;
                if !node.boolean("pasteable", false) {
                    return ::core::option::Option::None;
                }
                self.__with_delegate(scene, path, false, None, |ui, child, rest, _| ::xrack_runtime::ComponentExt::table_paste_stamp(ui, child, rest))
                    .unwrap_or_else(|| self.__table_paste_stamp(path, node))
            }

            fn replay_table_edit_at(
                &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize], redo: ::core::primitive::bool,
            ) -> ::core::primitive::bool {
                let mut ui = Self { __state: self.__state.clone(), #init_handle };
                ::xrack_runtime::RoutedEvent::ReplayTable { redo }.deliver_input(&mut ui, scene, path)
            }
        }
    });
    let table_port =
        table_routes.then(|| quote!(::xrack_runtime::component_capabilities!(TableOperations);));
    let window_port = (!window.is_empty())
        .then(|| quote!(::xrack_runtime::component_capabilities!(WindowController);));
    let window_api = (!window.is_empty()).then(|| {
        quote! {
            impl ::xrack_runtime::capabilities::WindowController for #name { #window }
        }
    });
    quote! {
        #window_api
        #table_api
        impl ::xrack_runtime::Component for #name {
            #table_port
            #window_port
            ::xrack_runtime::component_capabilities!(VirtualContent);
            #hooks

            fn render(&self) -> ::xrack_runtime::Node {
                #name::render(self)
            }

            fn render_shared(&self) -> ::std::rc::Rc<::xrack_runtime::Node> {
                self.__render_shared()
            }

            fn scene_dirty(&self) -> ::core::primitive::bool {
                self.__state.__scene.is_dirty()
            }

            fn dispatch(
                &mut self,
                id: &::core::primitive::str,
                event: &::core::primitive::str,
            ) -> ::core::primitive::bool {
                #name::dispatch(self, id, event)
            }

            fn route_input(&mut self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize], input: ::xrack_runtime::InputRoute<'_>) -> ::core::primitive::bool {
                self.__route_input(scene, path, input)
            }
        }
        impl ::xrack_runtime::capabilities::VirtualContent for #name {
            fn list_rows(
                    &self,
                    path: &[::core::primitive::usize],
                    rows: ::core::ops::Range<::core::primitive::usize>,
                ) -> ::std::vec::Vec<::xrack_runtime::Node> {
                    self.__render_shared().list_rows_at(path, rows)
                }
        }
    }
}
