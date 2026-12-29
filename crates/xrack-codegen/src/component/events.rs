//! Route callbacks, control events, table edits and delegate requests.

use super::ComponentParts;
use crate::{
    Generator, ItemKind, OperationRef, TableClipboardArms, TableProjection, TokenStream, quote,
};
impl<'a> Generator<'a> {
    pub(super) fn declare_input(
        &self,
        root: OperationRef<'a>,
        instance_routes: TokenStream,
        exclusive_button_dispatch: TokenStream,
        table_routes: bool,
    ) -> Result<TokenStream, String> {
        let table_actions = if table_routes {
            quote! {
                RoutedEvent::PasteTable(paste) => scene.at_path(path).is_some_and(|node| {
                    self.__apply_table_paste(path, node, *paste, input)
                }),
                RoutedEvent::ReplayTable { redo } => scene.table_edit_history_model(path).is_some_and(|model| {
                    self.__replay_table_edit(path, model, *redo, input)
                }),
            }
        } else {
            quote!(RoutedEvent::PasteTable(_) | RoutedEvent::ReplayTable { .. } => false,)
        };
        let mut dispatch = TokenStream::new();
        let mut path_dispatch = TokenStream::new();
        let mut dispatch_handlers = TokenStream::new();
        self.dispatch_arms(
            root,
            &mut Vec::new(),
            &mut dispatch,
            &mut path_dispatch,
            &mut dispatch_handlers,
        )?;
        let mut edits = TokenStream::new();
        self.edit_arms(root, &mut Vec::new(), &mut edits)?;
        let mut ranges = TokenStream::new();
        self.range_arms(root, &mut Vec::new(), &mut ranges)?;
        let mut controls = TokenStream::new();
        self.control_arms(root, &mut Vec::new(), &mut controls)?;
        let mut focus = TokenStream::new();
        self.focus_arms(root, &mut Vec::new(), &mut focus)?;
        let mut keys = TokenStream::new();
        self.key_arms(root, &mut Vec::new(), &mut keys)?;
        let mut wheels = TokenStream::new();
        let mut pointers = TokenStream::new();
        let mut input_availability = TokenStream::new();
        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        self.pointer_input_arms(
            root,
            &mut Vec::new(),
            &mut wheels,
            &mut pointers,
            &mut input_availability,
            &projection,
        )?;
        let mut drag = TokenStream::new();
        self.drag_arms(root, &mut Vec::new(), &mut drag)?;
        let record_editor_visibility = matches!(
            root.require_item_kind(),
            Ok(ItemKind::TableView | ItemKind::StandardTableView | ItemKind::TreeView)
        )
        .then(|| quote!(input.record_root_visibility_override(&self.__state.__binding_lifetime);));

        let link = &self.link;
        Ok(quote! {                #link fn __input_path_available(
                            &self,
                            scene: &::xrack_runtime::Node,
                            path: &[::core::primitive::usize],
                            input: ::xrack_runtime::InputRoute<'_>,
                        ) -> ::core::option::Option<::core::primitive::bool> {
                            let mut child_visibility_overridden = false;
                            if input.checks_availability() {
                                let mut node = scene;
                                for depth in 0..=path.len() {
                                    let root_visibility_overridden = depth == 0 && input.root_visibility_overridden();
                                    if !input.available(|| match &path[..depth] { #input_availability _ => true }) {
                                        return ::core::option::Option::None;
                                    }
                                    if let ::core::option::Option::Some(&index) = path.get(depth) {
                                        node = node.child_at(index)?;
                                        if node.kind == ::xrack_runtime::ItemKind::ListRow {
                                            // The row route validates its own delegate and model.
                                            break;
                                        }
                                    }
                                }
                            }
                            ::core::option::Option::Some(child_visibility_overridden)
                        }

                        #link fn __route_input(
                            &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                            input: ::xrack_runtime::InputRoute<'_>,
                        ) -> ::core::primitive::bool {
                            let ::core::option::Option::Some(child_visibility_overridden) = self.__input_path_available(scene, path, input) else {
                                return false;
                            };
                            #record_editor_visibility
                            let event = input.event();
                            let follow_row = event.follows_row(scene, path);
                            let child_input = input.with_root_visibility_override(child_visibility_overridden);
                            if let ::core::option::Option::Some(result) = self.__with_delegate(scene, path, follow_row, Some(child_input), |ui, child, rest, input| {
                                input.is_some_and(|input| ui.route_input(child, rest, input))
                            }) {
                                return result;
                            }
                            if !input.is_current() { return false; }
                            use ::xrack_runtime::{EventResult, RoutedEvent};
                            match event {
                                #exclusive_button_dispatch
                                RoutedEvent::Dispatch(name) => self.__dispatch_delegate_event(scene, path, event, input)
                                    .unwrap_or_else(|| self.__dispatch_path(path, name, input)),
                                RoutedEvent::Edit(text) => scene.at_path(path).is_some_and(|node| self.__edit_path(path, node, (*text).into(), input)),
                                RoutedEvent::EditStyled(value) => scene.at_path(path).is_some_and(|node| self.__edit_path(path,node,value.text().into(),input)),
                                #table_actions
                                RoutedEvent::Control(action) => self.__dispatch_delegate_event(scene, path, event, input)
                                    .unwrap_or_else(|| scene.at_path(path).is_some_and(|node| self.__control_path(path, node, *action, input))),
                                RoutedEvent::Range(action) => self.__dispatch_delegate_event(scene, path, event, input)
                                    .unwrap_or_else(|| scene.range_target(path).is_some_and(|node| self.__range_path(path, node, *action, input))),
                                RoutedEvent::ResizeSplit(_) | RoutedEvent::ResizeSplitSizes(_) | RoutedEvent::CommitCell { .. } => {
                                    self.__dispatch_delegate_event(scene, path, event, input).unwrap_or(false)
                                }
                                RoutedEvent::Focus(event) => self.__focus_path(path, *event),
                                RoutedEvent::Key(phase, event) => self.__key_path(path, *phase, event) == EventResult::Accept,
                                RoutedEvent::Wheel(event) => self.__wheel_path(path, event) == EventResult::Accept,
                                RoutedEvent::Pointer(event) => self.__pointer_path(path, event),
                                RoutedEvent::Drag(event) => self.__drag_path(path, event),
                                RoutedEvent::QueryTable(_) => false,
                            }
                        }

                        pub fn dispatch(
                            &mut self,
                            element_id: &::core::primitive::str,
                            event: &::core::primitive::str,
                        ) -> ::core::primitive::bool {
                            self.__dispatch(element_id, event)
                        }

                        #link fn __dispatch(
                            &self,
                            element_id: &::core::primitive::str,
                            event: &::core::primitive::str,
                        ) -> ::core::primitive::bool {
                            if let ::core::option::Option::Some((key, id)) = element_id.split_once('/') {
                                match key {
                                    #instance_routes
                                    _ => false,
                                }
                            } else {
                                self.__dispatch_local(element_id, event)
                            }
                        }

                        #link fn __dispatch_path(
                            &self,
                            path: &[::core::primitive::usize],
                            event: &::core::primitive::str,
                            input: ::xrack_runtime::InputRoute<'_>,
                        ) -> ::core::primitive::bool {
                            match path {
                                #path_dispatch
                                _ => false,
                            }
                        }

                        #link fn __control_path(
                            &self,
                            path: &[::core::primitive::usize],
                            node: &::xrack_runtime::Node,
                            action: ::xrack_runtime::ControlAction,
                            input: ::xrack_runtime::InputRoute<'_>,
                        ) -> ::core::primitive::bool {
                            match path {
                                #controls
                                _ => false,
                            }
                        }

                        #link fn __focus_path(&self, path: &[::core::primitive::usize], event: ::xrack_runtime::FocusEvent) -> ::core::primitive::bool {
                            match path { #focus _ => false }
                        }

                        #link fn __key_path(&self, path: &[::core::primitive::usize], phase: ::xrack_runtime::KeyPhase, event: &::xrack_runtime::KeyEvent) -> ::xrack_runtime::EventResult {
                            match path { #keys _ => ::xrack_runtime::EventResult::Reject }
                        }

                        #link fn __wheel_path(&self, path: &[::core::primitive::usize], event: &::xrack_runtime::WheelEvent) -> ::xrack_runtime::EventResult {
                            match path { #wheels _ => ::xrack_runtime::EventResult::Reject }
                        }

                        #link fn __pointer_path(&self, path: &[::core::primitive::usize], event: &::xrack_runtime::PointerEvent) -> ::core::primitive::bool {
                            match path { #pointers _ => false }
                        }

                        #link fn __drag_path(&self, path: &[::core::primitive::usize], event: &::xrack_runtime::DragEvent) -> ::core::primitive::bool {
                            match path { #drag _ => false }
                        }

                        #link fn __range_path(&self, path: &[::core::primitive::usize], node: &::xrack_runtime::Node, action: ::xrack_runtime::RangeAction, input: ::xrack_runtime::InputRoute<'_>) -> ::core::primitive::bool {
                            match path {
                                #ranges
                                _ => false,
                            }
                        }

                        #link fn __edit_path(&self, path: &[::core::primitive::usize], node: &::xrack_runtime::Node, text: ::std::string::String, input: ::xrack_runtime::InputRoute<'_>) -> ::core::primitive::bool {
                            match path {
                                #edits
                                _ => false,
                            }
                        }

                        #link fn __dispatch_local(
                            &self,
                            element_id: &::core::primitive::str,
                            event: &::core::primitive::str,
                        ) -> ::core::primitive::bool {
                            match (element_id, event) {
                                #dispatch
                                _ => false,
                            }
                        }

                        #link fn __dispatch_handler(
                            &self,
                            path: &[::core::primitive::usize],
                            event: &::core::primitive::str,
                        ) -> ::core::primitive::bool {
                            match (path, event) {
                                #dispatch_handlers
                                _ => false,
                            }
                        }
        })
    }
    pub(super) fn declare_delegate_routes(
        &self,
        parts: &mut ComponentParts,
        root: OperationRef<'a>,
    ) -> Result<(TokenStream, bool), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        let mut edit_navigation = TokenStream::new();
        self.table_edit_navigation_arms(root, &mut Vec::new(), &mut edit_navigation)?;
        let mut clipboard = TableClipboardArms::default();
        self.table_clipboard_arms(root, &mut Vec::new(), &mut clipboard)?;
        let TableClipboardArms {
            copies,
            pastes,
            paste_stamps,
            replays,
            fields: history_fields,
            defaults: history_defaults,
            methods: history_methods,
        } = clipboard;
        fields.extend(history_fields);
        defaults.extend(history_defaults);
        methods.extend(history_methods);
        let mut delegate_events = TokenStream::new();
        let mut delegates = TokenStream::new();
        self.delegate_event_arms(root, &mut Vec::new(), &mut delegate_events, &mut delegates)?;

        // A delegate can route to a table defined outside this component.
        // Prune only if there are no local or forwarded table actions.
        let table_routes = !delegates.is_empty()
            || !copies.is_empty()
            || !pastes.is_empty()
            || !paste_stamps.is_empty()
            || !replays.is_empty()
            || !edit_navigation.is_empty();
        if table_routes {
            methods.extend(quote! {
                fn __copy_table_path(
                    &self,
                    path: &[::core::primitive::usize],
                    node: &::xrack_runtime::Node,
                    columns: &[::core::primitive::usize],
                    input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::option::Option<::std::string::String> {
                    match path { #copies _ => ::core::option::Option::None }
                }

                fn __next_table_edit_cell(
                    &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                    navigation: ::xrack_runtime::TableEditNavigation<'_>, input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::option::Option<::xrack_runtime::TableEditPosition> {
                    let columns = navigation.columns;
                    match path { #edit_navigation _ => ::core::option::Option::None }
                }

                fn __table_paste_stamp(
                    &self, path: &[::core::primitive::usize],
                    node: &::xrack_runtime::Node,
                ) -> ::core::option::Option<(::core::primitive::u64, ::core::primitive::u64)> {
                    match path { #paste_stamps _ => ::core::option::Option::None }
                }

                fn __apply_table_paste(
                    &self, path: &[::core::primitive::usize], node: &::xrack_runtime::Node,
                    paste: ::xrack_runtime::TablePasteInput<'_>, route: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::primitive::bool {
                    match path { #pastes _ => false }
                }

                fn __replay_table_edit(
                    &self, path: &[::core::primitive::usize],
                    model: ::core::primitive::u64, redo: ::core::primitive::bool,
                    route: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::primitive::bool {
                    match path { #replays _ => false }
                }

            });
        }
        let routes = quote! {
                        fn __with_delegate<R: ::core::default::Default>(
                            &self,
                            scene: &::xrack_runtime::Node,
                            path: &[::core::primitive::usize],
                            follow_row: ::core::primitive::bool,
                            input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>,
                            visit: impl FnOnce(&mut dyn ::xrack_runtime::Component, &::xrack_runtime::Node, &[::core::primitive::usize], ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> R,
                        ) -> ::core::option::Option<R> {
                            match path { #delegates _ => None }
                        }

                        fn __dispatch_delegate_event(
                            &self,
                            scene: &::xrack_runtime::Node,
                            path: &[::core::primitive::usize],
                            action: &::xrack_runtime::RoutedEvent<'_>,
                            input: ::xrack_runtime::InputRoute<'_>,
                        ) -> ::core::option::Option<::core::primitive::bool> {
                            match path {
                                #delegate_events
                                _ => None,
                            }
                        }

        };
        Ok((routes, table_routes))
    }
}
