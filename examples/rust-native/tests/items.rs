//! A Rust-only application. No build script, .xr file or compiler executable.
use std::{cell::Cell, rc::Rc};
use xrack::{
    CustomItem, CustomItemContext, CustomItemEvent, EventResult, ItemValueType, PropertyTracker,
    Signal, XRackItem as _,
    layout::Size,
    ui::{self, Property, Window, px},
};
use xrack_macros::XRackItem;
use xrack_testing::UiDriver;

#[derive(PartialEq)]
struct SyntaxTree {
    nodes: Vec<usize>,
}

#[derive(XRackItem)]
#[xrack(implementation = "test.editor", accessible_name = "Code editor")]
struct Editor {
    #[property(in_out)]
    text: Property<String>,
    #[property]
    language: Property<String>,
    #[signal]
    cursor_changed: Signal<(i32, i32)>,
    // This type never needs a Value conversion or a DSL declaration.
    #[property(local, paint)]
    syntax: Property<SyntaxTree>,
}

impl CustomItem for Editor {
    fn event_mut(&mut self, _: CustomItemContext<'_>, event: CustomItemEvent<'_>) -> EventResult {
        if !matches!(event, CustomItemEvent::Activate) {
            return EventResult::Reject;
        }
        let reject = self.language.read(|language| language == "locked");
        assert!(!self.language.set("wrong".to_owned()));
        assert!(self.text.set("intermediate".into()));
        assert!(self.text.set("committed".into()));
        assert_eq!(self.text.get(), "committed");
        if reject {
            return EventResult::Reject;
        }
        let _ = self.syntax.set(SyntaxTree { nodes: vec![0, 9] });
        assert_eq!(self.syntax.read(|tree| tree.nodes.len()), 2);
        self.cursor_changed.emit(&(1, 9)).unwrap();
        EventResult::Accept
    }
}

#[test]
fn private_types_stay_in_rust_and_the_description_is_static() {
    let api = Editor::DESCRIPTOR;
    assert_eq!(api.properties.len(), 2);
    assert_eq!(api.properties[0].ty, ItemValueType::String);
    assert_eq!(
        api.signals[0].arguments,
        &[ItemValueType::Int, ItemValueType::Int]
    );
    assert!(!Editor::DECLARATION.contains("syntax"));
    assert!(!Editor::DECLARATION.contains("Property<"));
    assert!(Editor::DECLARATION.contains("in-out property <string> text;"));
}

#[test]
fn direct_rust_item_commits_once_and_detaches_handles() {
    let text = Property::new("before".to_owned());
    let language = Property::new("locked".to_owned());
    let cursor = Rc::new(Cell::new((0, 0)));
    let signal = Signal::new();
    let seen = cursor.clone();
    let _connection = signal.receiver().connect(move |p| seen.set(*p));
    let (source, mode) = (text.clone(), language.clone());
    let signal = std::cell::RefCell::new(Some(signal));
    let guard = xrack::register_item(move || Editor {
        text: source.clone(),
        language: mode.clone(),
        cursor_changed: signal.take().unwrap(),
        syntax: Property::new(SyntaxTree { nodes: vec![] }),
    })
    .unwrap();
    let builds = Rc::new(Cell::new(0));
    let times = builds.clone();
    let host = ui::app(move || {
        times.set(times.get() + 1);
        Window::new().child(
            ui::item::<Editor>()
                .id("editor")
                .width(px(160))
                .height(px(60)),
        )
    });
    let mut driver = UiDriver::headless(host, Size::new(200., 80.));
    let changes = Rc::new(Cell::new(0));
    let count = changes.clone();
    let tracker = PropertyTracker::new(move || count.set(count.get() + 1));
    tracker.evaluate(|| text.read(|s| assert_eq!(s, "before")));
    driver.click("editor");
    assert_eq!(text.get(), "before");
    assert_eq!(changes.get(), 0);
    assert!(language.set("rust".to_owned()));
    driver.update(|_| {});
    driver.click("editor");
    assert_eq!(text.get(), "committed");
    assert_eq!(changes.get(), 1);
    assert_eq!(cursor.get(), (1, 9));
    let old = tracker.evaluate(|| text.shared());
    assert!(text.set("committed".into()));
    assert!(Rc::ptr_eq(&old, &text.shared()));
    assert!(!tracker.is_dirty());
    let before = driver.node("editor").clone();
    driver.update(|_| assert!(text.set("after".into())));
    assert!(tracker.is_dirty());
    assert_eq!(old.as_str(), "committed");
    assert_eq!(builds.get(), 1);
    assert_ne!(
        before.int("__custom-layout-revision"),
        driver.node("editor").int("__custom-layout-revision")
    );
    drop(driver);
    assert!(!text.set("stale".into()));
    drop(guard);
    assert_eq!(text.get(), "after");
}
