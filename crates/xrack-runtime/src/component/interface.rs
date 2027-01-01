//! Public component entry points and their forwarding implementation.
use crate::*;

/// A UI component publishes a scene and handles routed input. Handwritten
/// components only need render and dispatch. Every other capability is optional.
/// The blanket ComponentExt implementation supplies the typed caller API.
pub trait Component: ComponentExt {
    fn render(&self) -> Node;
    /// Return the current scene. Reactive components may reuse a clean snapshot.
    fn render_shared(&self) -> Rc<Node> {
        Rc::new(self.render())
    }
    /// Report invalidation caused by a shared reactive dependency.
    fn scene_dirty(&self) -> bool {
        false
    }
    /// Read a host-writable scalar on the root. Uses the same access rules as
    /// the typed setter and never exposes private fields or output bindings.
    fn input_scalar(&self, _name: &str) -> Option<Value> {
        None
    }
    /// Route a dynamically selected input through the normal property setter.
    /// Missing, protected or mismatched inputs return false without a write.
    fn set_input_scalar(&mut self, _name: &str, _value: Value) -> bool {
        false
    }
    /// The public `scene` property of a component mounted by a Loader.
    #[doc(hidden)]
    fn exported_scene3d(&self) -> Option<std::sync::Arc<scene3d::SceneModel>> {
        None
    }
    fn dispatch(&mut self, element_id: &str, event: &str) -> bool;
    #[doc(hidden)]
    fn route_input(&mut self, scene: &Node, path: &[usize], input: InputRoute<'_>) -> bool {
        input.event().apply(self, scene, path)
    }
    fn window_controller(&self) -> Option<&dyn capabilities::WindowController> {
        None
    }
    fn window_controller_mut(&mut self) -> Option<&mut dyn capabilities::WindowController> {
        None
    }
    fn component_inspector(&self) -> Option<&dyn capabilities::ComponentInspector> {
        None
    }
    fn virtual_content(&self) -> Option<&dyn capabilities::VirtualContent> {
        None
    }
    fn table_operations(&self) -> Option<&dyn capabilities::TableOperations> {
        None
    }
    fn input_router(&mut self) -> Option<&mut dyn capabilities::InputRouter> {
        None
    }
}
impl<T: Component + ?Sized> Component for Box<T> {
    fn render(&self) -> Node {
        (**self).render()
    }
    fn render_shared(&self) -> Rc<Node> {
        (**self).render_shared()
    }
    fn scene_dirty(&self) -> bool {
        (**self).scene_dirty()
    }
    fn input_scalar(&self, name: &str) -> Option<Value> {
        (**self).input_scalar(name)
    }
    fn set_input_scalar(&mut self, name: &str, value: Value) -> bool {
        (**self).set_input_scalar(name, value)
    }
    fn exported_scene3d(&self) -> Option<std::sync::Arc<scene3d::SceneModel>> {
        (**self).exported_scene3d()
    }
    fn dispatch(&mut self, element_id: &str, event: &str) -> bool {
        (**self).dispatch(element_id, event)
    }
    fn route_input(&mut self, scene: &Node, path: &[usize], input: InputRoute<'_>) -> bool {
        (**self).route_input(scene, path, input)
    }
    fn window_controller(&self) -> Option<&dyn capabilities::WindowController> {
        (**self).window_controller()
    }
    fn window_controller_mut(&mut self) -> Option<&mut dyn capabilities::WindowController> {
        (**self).window_controller_mut()
    }
    fn component_inspector(&self) -> Option<&dyn capabilities::ComponentInspector> {
        (**self).component_inspector()
    }
    fn virtual_content(&self) -> Option<&dyn capabilities::VirtualContent> {
        (**self).virtual_content()
    }
    fn table_operations(&self) -> Option<&dyn capabilities::TableOperations> {
        (**self).table_operations()
    }
    fn input_router(&mut self) -> Option<&mut dyn capabilities::InputRouter> {
        (**self).input_router()
    }
}
