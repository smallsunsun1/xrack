//! Optional capabilities and statically dispatched caller conveniences.
//! Only hosts with a capability implement its hooks. Inputs share a single
//! validation path on compiled, interpreted, native and live components.
use crate::*;

// The declaration below defines both a capability's optional hooks and
// the corresponding zero-configuration caller API. Method bodies for typed
// inputs live in one place, regardless of the number of generated components.
macro_rules! ports {
    (inputs {
        $(fn $action:ident($($params:tt)*) -> $return:ty $body:block)*
    } $(
        $(#[$doc:meta])* $port:ident {
            $($getter:ident fn $method:ident([$($receiver:tt)+] $(, $arg:ident : $ty:ty)*) -> $result:ty = $fallback:expr;)*
        }
    )*) => {
        $(
            $(#[$doc])*
            pub trait $port {
                $(fn $method($($receiver)+ self $(, $arg : $ty)*) -> $result {
                    $(let _ = $arg;)*
                    $fallback
                })*
            }
        )*
        /// Caller API implemented automatically for every component, including
        /// a boxed trait object. Capability methods are resolved on every call
        /// so a live replacement never keeps a borrow of the previous instance.
        pub trait ComponentExt {
            $(fn $action($($params)*) -> $return;)*
            $($(fn $method($($receiver)+ self $(, $arg : $ty)*) -> $result;)*)*
        }
        impl<T: Component + ?Sized> ComponentExt for T {
            $(fn $action($($params)*) -> $return $body)*
            $($(fn $method($($receiver)+ self $(, $arg : $ty)*) -> $result {
                match self.$getter() {
                    Some(service) => service.$method($($arg),*),
                    None => $fallback,
                }
            })*)*
        }
    };
}

/// Handwritten controls can opt into individual typed events. Generated
/// components and the interpreter handle the checked InputRoute directly.
pub trait InputRouter {
    /// Commit the complete value of an editable text item after input validation.
    fn edit_at(&mut self, _scene: &Node, _path: &[usize], _text: String) -> bool {
        false
    }
    /// Commit a TableCell or TreeCell draft only if its model row and original value still match.
    fn commit_table_cell(
        &mut self,
        _scene: &Node,
        _path: &[usize],
        _original: &str,
        _text: String,
    ) -> bool {
        false
    }
    /// Apply a range control action through the same path used by pointer and keyboard input.
    fn adjust_range_at(&mut self, _scene: &Node, _path: &[usize], _action: RangeAction) -> bool {
        false
    }
    fn control_at(&mut self, scene: &Node, path: &[usize], action: ControlAction) -> bool {
        action == ControlAction::ValidateTextSubmission
            && scene
                .interactive_at_path(path)
                .is_some_and(Node::accepts_text_submission)
    }
    #[doc(hidden)]
    fn drag_event_at(&mut self, _scene: &Node, _path: &[usize], _event: &DragEvent) -> bool {
        false
    }
    #[doc(hidden)]
    fn key_event_at(
        &mut self,
        _scene: &Node,
        _path: &[usize],
        _phase: KeyPhase,
        _event: &KeyEvent,
    ) -> EventResult {
        EventResult::Reject
    }
    #[doc(hidden)]
    fn focus_event_at(&mut self, _scene: &Node, _path: &[usize], _event: FocusEvent) -> bool {
        false
    }
    #[doc(hidden)]
    fn wheel_event_at(
        &mut self,
        _scene: &Node,
        _path: &[usize],
        _event: &WheelEvent,
    ) -> EventResult {
        EventResult::Reject
    }
    #[doc(hidden)]
    fn pointer_event_at(&mut self, _scene: &Node, _path: &[usize], _event: &PointerEvent) -> bool {
        false
    }
    fn resize_split_at(
        &mut self,
        _scene: &Node,
        _path: &[usize],
        _weights: &[(usize, f32)],
    ) -> bool {
        false
    }
    fn resize_split_sizes_at(
        &mut self,
        _scene: &Node,
        _path: &[usize],
        _sizes: &[(usize, f32)],
    ) -> bool {
        false
    }
}

ports! {
inputs {
    fn dispatch_at(&mut self, scene: &Node, path: &[usize], event: &str) -> bool {
        RoutedEvent::Dispatch(event).deliver_input(self, scene, path)
    }
    fn edit_at(&mut self, scene: &Node, path: &[usize], text: String) -> bool {
        RoutedEvent::Edit(&text).deliver_input(self, scene, path)
    }
    fn commit_table_cell(
        &mut self,
        scene: &Node,
        path: &[usize],
        original: &str,
        text: String,
    ) -> bool {
        RoutedEvent::CommitCell {
            original,
            text: &text,
        }
        .deliver_input(self, scene, path)
    }
    fn adjust_range_at(&mut self, scene: &Node, path: &[usize], action: RangeAction) -> bool {
        RoutedEvent::Range(action).deliver_input(self, scene, path)
    }
    fn control_at(&mut self, scene: &Node, path: &[usize], action: ControlAction) -> bool {
        RoutedEvent::Control(action).deliver_input(self, scene, path)
    }
    fn drag_event_at(&mut self, scene: &Node, path: &[usize], event: &DragEvent) -> bool {
        RoutedEvent::Drag(event).deliver_input(self, scene, path)
    }
    fn key_event_at(
        &mut self,
        scene: &Node,
        path: &[usize],
        phase: KeyPhase,
        event: &KeyEvent,
    ) -> EventResult {
        RoutedEvent::Key(phase, event)
            .deliver_input(self, scene, path)
            .into()
    }
    fn focus_event_at(&mut self, scene: &Node, path: &[usize], event: FocusEvent) -> bool {
        RoutedEvent::Focus(event).deliver_input(self, scene, path)
    }
    fn wheel_event_at(
        &mut self,
        scene: &Node,
        path: &[usize],
        event: &WheelEvent,
    ) -> EventResult {
        RoutedEvent::Wheel(event)
            .deliver_input(self, scene, path)
            .into()
    }
    fn pointer_event_at(&mut self, scene: &Node, path: &[usize], event: &PointerEvent) -> bool {
        RoutedEvent::Pointer(event).deliver_input(self, scene, path)
    }
    fn resize_split_at(
        &mut self,
        scene: &Node,
        path: &[usize],
        weights: &[(usize, f32)],
    ) -> bool {
        RoutedEvent::ResizeSplit(weights).deliver_input(self, scene, path)
    }
    fn resize_split_sizes_at(
        &mut self,
        scene: &Node,
        path: &[usize],
        sizes: &[(usize, f32)],
    ) -> bool {
        RoutedEvent::ResizeSplitSizes(sizes).deliver_input(self, scene, path)
    }
    fn copy_table_at(&self, scene: &Node, path: &[usize], columns: &[usize]) -> Option<String> {
        TableQuery::Copy(columns).run(self, scene, path)?.text()
    }
    fn next_table_edit_cell(
        &self,
        scene: &Node,
        path: &[usize],
        origin: TableEditPosition,
        columns: &[usize],
        backward: bool,
    ) -> Option<TableEditPosition> {
        TableQuery::NextEdit(TableEditNavigation {
            origin,
            columns,
            backward,
        })
        .run(self, scene, path)?
        .position()
    }
}

/// Native window requests and reactive platform observations.
WindowController {
    window_controller fn set_locale_context([&], context: LocaleContext) -> () = ();
    window_controller fn set_system_appearance_context([&], context: SystemAppearanceContext) -> () = ();
    window_controller_mut fn close_requested([&mut]) -> bool = true;
    window_controller_mut fn take_window_close_request([&mut]) -> bool = false;
    window_controller_mut fn take_window_commands([&mut]) -> Vec<WindowCommand> = Vec::new();
    window_controller fn has_window_commands([&]) -> bool = false;
    window_controller fn publish_window_status([&], status: WindowStatus) -> () = ();
    window_controller_mut fn publish_application_state([&mut], state: ApplicationState, notify: bool) -> () = ();
    window_controller fn publish_window_geometry([&], geometry: WindowGeometry) -> () = ();
    window_controller fn accepts_gamepad([&]) -> bool = false;
    window_controller_mut fn gamepad_changed([&mut], event: GamepadEvent) -> () = ();
    window_controller fn secondary_windows([&]) -> Option<Rc<[SecondaryWindowRegistration]>> = None;
}
/// Reads and deferred edits on table models. Cell commits use the input route.
TableOperations {
    table_operations fn route_table_query([&], scene: &Node, path: &[usize], input: InputRoute<'_>) -> Option<TableQueryResult> = None;
    table_operations fn prepare_table_paste([&], scene: &Node, path: &[usize], row: usize, columns: Vec<usize>) -> Option<TablePaste> = None;
    table_operations fn table_paste_stamp([&], scene: &Node, path: &[usize]) -> Option<(u64, u64)> = None;
    table_operations fn replay_table_edit_at([&], scene: &Node, path: &[usize], redo: bool) -> bool = false;
}
/// Materialize visible rows on demand.
VirtualContent {
    virtual_content fn list_rows([&], path: &[usize], rows: std::ops::Range<usize>) -> Vec<Node> = Vec::new();
}
/// Source generations and window inspection for live hosts.
ComponentInspector {
    component_inspector fn source_generation([&]) -> u64 = 0;
    component_inspector fn window_inspector([&], scene: &Rc<Node>) -> Option<WindowInspector> = None;
}}

/// Expose a capability implemented by this component. There is no allocation
/// or type map. Each getter borrows the component for the duration of one call.
#[macro_export]
macro_rules! component_capabilities {
    ($($role:ident),+ $(,)?) => { $($crate::component_capabilities!(@get $role);)+ };
    (@get WindowController) => {
        fn window_controller(&self) -> ::core::option::Option<&dyn $crate::capabilities::WindowController> {
            ::core::option::Option::Some(self)
        }
        fn window_controller_mut(&mut self) -> ::core::option::Option<&mut dyn $crate::capabilities::WindowController> {
            ::core::option::Option::Some(self)
        }
    };
    (@get VirtualContent) => {
        fn virtual_content(&self) -> ::core::option::Option<&dyn $crate::capabilities::VirtualContent> {
            ::core::option::Option::Some(self)
        }
    };
    (@get ComponentInspector) => {
        fn component_inspector(&self) -> ::core::option::Option<&dyn $crate::capabilities::ComponentInspector> {
            ::core::option::Option::Some(self)
        }
    };
    (@get TableOperations) => {
        fn table_operations(&self) -> ::core::option::Option<&dyn $crate::capabilities::TableOperations> {
            ::core::option::Option::Some(self)
        }
    };
    (@get InputRouter) => {
        fn input_router(&mut self) -> ::core::option::Option<&mut dyn $crate::capabilities::InputRouter> {
            ::core::option::Option::Some(self)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::{Component, ComponentExt, Node};
    use crate::{ControlAction, ItemKind};
    struct Minimal;
    impl Component for Minimal {
        fn render(&self) -> Node {
            Node::new(ItemKind::Window, None)
        }
        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }
    struct Custom(usize);
    impl Component for Custom {
        crate::component_capabilities!(ComponentInspector, InputRouter, VirtualContent);
        fn render(&self) -> Node {
            Node::new(ItemKind::Button, Some("button"))
        }
        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }
    impl super::ComponentInspector for Custom {
        fn source_generation(&self) -> u64 {
            self.0 as u64
        }
    }
    impl super::InputRouter for Custom {
        fn control_at(&mut self, _: &Node, _: &[usize], _: ControlAction) -> bool {
            self.0 += 1;
            true
        }
    }
    impl super::VirtualContent for Custom {
        fn list_rows(&self, _: &[usize], rows: std::ops::Range<usize>) -> Vec<Node> {
            rows.map(|_| self.render()).collect()
        }
    }
    #[test]
    fn boxed_components_dispatch_only_the_capabilities_they_supply() {
        let mut ui: Box<dyn Component> = Box::new(Minimal);
        assert!(ui.input_router().is_none());
        assert!(ui.window_controller().is_none());
        assert!(ui.table_operations().is_none());
        assert_eq!(ui.source_generation(), 0);
        assert!(ui.list_rows(&[], 1..2).is_empty());
        assert!(ui.close_requested());
        ui = Box::new(Custom(41));
        assert!(ui.input_router().is_some());
        assert_eq!(ui.list_rows(&[], 1..3).len(), 2);
        let scene = ui.render();
        assert!(ui.control_at(&scene, &[], ControlAction::Select(1)));
        assert_eq!(ui.source_generation(), 42);
    }
}
