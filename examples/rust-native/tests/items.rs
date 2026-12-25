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
        assert_eq!(self.cursor_changed.emit(&(1, 9)), Ok(()));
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

#[test]
fn host_changes_survive_clipping_and_disabling_until_unmount() {
    #[derive(XRackItem)]
    struct Meter {
        #[property(local, paint)]
        samples: Property<i64>,
        #[property(in_out)]
        count: Property<i64>,
        prepared: Rc<Cell<usize>>,
        released: Rc<Cell<usize>>,
    }
    impl CustomItem for Meter {
        fn polish_mut(&mut self, _: xrack::CustomItemData<'_>) {
            self.prepared.set(self.prepared.get() + 1);
        }
        fn release_resources(&self) {
            self.released.set(self.released.get() + 1);
        }
    }
    let (local, public) = (Property::new(0), Property::new(0));
    let (prepared, released) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (samples, count, a, b) = (
        local.clone(),
        public.clone(),
        prepared.clone(),
        released.clone(),
    );
    let _guard = xrack::register_item(move || Meter {
        samples: samples.clone(),
        count: count.clone(),
        prepared: a.clone(),
        released: b.clone(),
    })
    .unwrap();
    let x = ui::State::new(px(0));
    let enabled = ui::State::new(true);
    let (dx, on) = (x.clone(), enabled.clone());
    let host = ui::app(move || {
        Window::new().child(
            ui::Pane::new()
                .enabled(&on)
                .width(px(100))
                .height(px(70))
                .clip(true)
                .child(
                    ui::item::<Meter>()
                        .id("test")
                        .width(px(80))
                        .height(px(40))
                        .x(&dx),
                ),
        )
    });
    let mut driver = UiDriver::headless(host, Size::new(240., 100.));
    let id = driver.node("test").mounted_item().unwrap().id();
    for (new_x, enable, n) in [(0, true, 1), (140, true, 2), (0, false, 3), (0, true, 4)] {
        driver.update(|_| {
            x.set(px(new_x));
            enabled.set(enable);
        });
        let old = prepared.get();
        driver.update(|_| {
            assert!(local.set(n * 10));
            assert!(local.set(n));
            assert!(public.set(n));
        });
        let node = driver.node("test");
        assert_eq!(node.mounted_item().unwrap().id(), id);
        assert_eq!((local.get(), public.get()), (n, n));
        let item = node.custom_item().unwrap();
        node.polish_custom_item(&item);
        node.polish_custom_item(&item);
        assert_eq!(prepared.get(), old + 1);
    }
    drop(driver);
    assert_eq!(released.get(), 1);
    assert!(!local.set(10) && !public.set(10));
}

#[test]
fn material_derive_packs_declared_floats_in_order() {
    #[derive(xrack_macros::XRackMaterial)]
    #[material("test.tint")]
    struct Tint {
        #[uniform]
        amount: f32,
        #[uniform]
        angle: f32,
        #[texture]
        texture: Option<xrack::ImageAsset>,
    }
    let material: xrack::PaintMaterial = Tint {
        amount: 0.25,
        angle: 1.0,
        texture: None,
    }
    .into();
    assert!(
        matches!(material,xrack::PaintMaterial::Shader{name,uniforms:[0.25,1.,0.,0.],image:None} if name=="test.tint")
    );
}
