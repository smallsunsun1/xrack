use super::*;
use accesskit::{Action, NodeId};
use xrack_layout::{TextMeasurer, layout};
use xrack_runtime::{Length, spin_value_after};

struct Measure;
impl TextMeasurer for Measure {
    fn measure(&mut self, _: &str, _: f32, _: f32) -> Size {
        Size::new(32., 16.)
    }
}

struct Counter {
    value: Rc<Cell<i64>>,
    edits: usize,
    locked: bool,
}

impl Counter {
    fn new(value: i64) -> Self {
        Self {
            value: Rc::new(Cell::new(value)),
            edits: 0,
            locked: false,
        }
    }
}

impl Component for Counter {
    xrack_runtime::component_capabilities!(InputRouter);

    fn render(&self) -> Node {
        let mut window = Node::new("Window", None);
        let mut control = Node::new("SpinBox", Some("count"));
        control.write_input("accessible-name", "Quantity".to_string());
        control.write_input("width", Length(180.));
        control.write_input("height", Length(40.));
        control.write_input("minimum", i64::MIN);
        control.write_input("maximum", i64::MAX);
        control.write_input("value", self.value.get());
        control.write_input("read-only", self.locked);
        window.push_child(control);
        window
    }

    fn dispatch(&mut self, _: &str, _: &str) -> bool {
        false
    }
}
impl xrack_runtime::capabilities::InputRouter for Counter {
    fn control_at(&mut self, scene: &Node, path: &[usize], action: ControlAction) -> bool {
        assert_eq!(path, [0]);
        let ControlAction::Spin(action) = action else {
            panic!("wrong control action")
        };
        let Some(value) = spin_value_after(scene.at_path(path).unwrap(), action) else {
            return false;
        };
        self.value.set(value);
        self.edits += 1;
        true
    }
}

fn request(id: NodeId, data: ActionData) -> ActionRequest {
    ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: id,
        data: Some(data),
    }
}

#[test]
fn integer_accessibility_preserves_exact_values_and_rejects_stale_requests() {
    let initial = 9_007_199_254_740_993_i64;
    let mut app = Application::new(Counter::new(initial), LocalExecutor::new(|| {}));
    let mut projection = Projection::default();
    let mut refresh = |app: &mut Application<Counter>| {
        let scene = Rc::new(app.component.render());
        let frame = Rc::new(layout(&scene, Size::new(200., 60.), &mut Measure));
        app.set_test_scene(scene.clone());
        app.set_test_layout(frame.clone());
        let update = projection
            .update(&scene, &frame, &app.input, 1., None)
            .unwrap();
        let (id, node) = update
            .nodes
            .into_iter()
            .find(|(_, n)| n.label() == Some("Quantity"))
            .unwrap();
        (id, node, projection.route(id))
    };
    let (id, control, route) = refresh(&mut app);
    let route = route.unwrap();
    assert_eq!(control.value(), Some("9007199254740993"));
    assert_eq!(control.numeric_value(), None);
    assert!(control.supports_action(Action::SetValue));
    for data in [
        ActionData::Value("9223372036854775808".into()),
        ActionData::Value("2.5".into()),
        ActionData::NumericValue(initial as f64),
        ActionData::NumericValue(5.5),
        ActionData::NumericValue(f64::INFINITY),
        ActionData::NumericValue(f64::NAN),
    ] {
        app.accessibility_action(route.clone(), request(id, data));
    }
    assert_eq!(app.component.value.get(), initial);
    assert_eq!(app.component.edits, 0);
    app.accessibility_action(
        route.clone(),
        request(id, ActionData::Value(i64::MIN.to_string().into())),
    );
    assert_eq!(app.component.value.get(), i64::MIN);
    let (_, minimum, _) = refresh(&mut app);
    assert!(!minimum.supports_action(Action::Decrement));
    assert_eq!(minimum.value(), Some("-9223372036854775808"));
    app.accessibility_action(route.clone(), request(id, ActionData::NumericValue(7.)));
    assert_eq!(app.component.value.get(), 7);
    assert_eq!(app.component.edits, 2);
    app.component.locked = true;
    let (_, locked, _) = refresh(&mut app);
    assert!(!locked.supports_action(Action::SetValue));
    app.accessibility_action(route, request(id, ActionData::NumericValue(9.)));
    assert_eq!(app.component.value.get(), 7);
    assert_eq!(app.component.edits, 2);
}

#[test]
#[ignore = "Requires an offscreen GPU device"]
fn embedded_spin_set_value_routes_exact_text_and_rejects_a_retired_tree() {
    use crate::mobile_accessibility::MobileAccessibility;
    use xrack_renderer_wgpu::wgpu;
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let renderer = rt
        .block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
        .unwrap();
    let counter = Counter::new(5);
    let value = counter.value.clone();
    let mut view = EmbeddedView::new(counter, renderer, [200, 60], 1.).unwrap();
    let mut bridge = MobileAccessibility::default();
    assert!(bridge.update(&view));
    let (id, node) = bridge
        .latest()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Quantity"))
        .unwrap();
    assert!(node.supports_action(Action::SetValue));
    let id = *id;
    assert!(bridge.perform(
        &mut view,
        request(id, ActionData::Value(i64::MAX.to_string().into()))
    ));
    assert_eq!(value.get(), i64::MAX);
    bridge.reset();
    assert!(!bridge.perform(&mut view, request(id, ActionData::NumericValue(1.))));
    assert_eq!(value.get(), i64::MAX);
}
