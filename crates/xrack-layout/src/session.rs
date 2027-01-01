use crate::{
    FrameCache, Interaction, LayoutNode, LayoutObservers, PreparedFrame, Size, WindowEffects,
};
use std::rc::{Rc, Weak};
use web_time::Instant;
use xrack_runtime::{Component, LayoutDirection, Node, TimerQueue, WindowGeometry};

/// Per-window lifecycle shared by native, embedded, preview and headless hosts.
/// The host supplies its clock, text metrics and platform-specific effects.
#[derive(Default)]
pub struct WindowSession {
    geometry: Option<WindowGeometry>,
    direction: LayoutDirection,
    // The frame cache owns the adjusted root. Never keep an old authored
    // tree alive just to recognize it on the next scroll tick.
    window_root: Option<(Weak<Node>, Weak<Node>)>,
    cache: FrameCache,
    pub observers: LayoutObservers,
    component_observers: xrack_runtime::ComponentObservers,
    delivery_interrupted: bool,
    pub timers: TimerQueue,
}

impl WindowSession {
    /// Commit observers after layout, using the same retry budget as loaders.
    pub fn dispatch_component_events(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
    ) -> bool {
        if component.scene_dirty() {
            return false;
        }
        self.component_observers.commit(scene);
        let delivered = xrack_runtime::dispatch_loader_events(component, scene);
        self.delivery_interrupted = !delivered;
        delivered
    }

    /// A callback interrupted delivery on a committed scene. A dirty scene
    /// before dispatch only calls for a layout retry. It neither initiates
    /// nor clears a request to resume event delivery on the next frame.
    pub fn has_pending_commit(&self) -> bool {
        self.delivery_interrupted
    }

    pub fn geometry(&self) -> WindowGeometry {
        self.geometry.unwrap_or_default()
    }

    /// Call before rendering the component so geometry-dependent bindings are current.
    pub fn publish_geometry(
        &mut self,
        component: &impl Component,
        geometry: WindowGeometry,
    ) -> bool {
        if self.geometry == Some(geometry) {
            return false;
        }
        if self.geometry().content_insets != geometry.content_insets {
            self.window_root = None;
            self.cache.invalidate_geometry();
        }
        self.geometry = Some(geometry);
        component.publish_window_geometry(geometry);
        true
    }

    pub fn publish_size(&mut self, component: &impl Component, size: Size) -> bool {
        self.publish_geometry(
            component,
            WindowGeometry {
                size: [size.width.into(), size.height.into()],
                ..Default::default()
            },
        )
    }

    pub fn set_layout_direction(&mut self, direction: LayoutDirection) {
        if self.direction != direction {
            self.direction = direction;
            self.window_root = None;
            self.cache.invalidate_geometry();
        }
    }

    pub fn cache(&self) -> &FrameCache {
        &self.cache
    }

    pub fn invalidate_geometry(&mut self) {
        self.cache.invalidate_geometry();
    }

    /// Prepare visible delegates before publishing a frame to input, accessibility or paint.
    pub fn prepare_component(
        &mut self,
        component: &impl Component,
        scene: Rc<Node>,
        input: &Interaction,
        typography: Option<Rc<()>>,
        mut resolve: impl FnMut(Rc<Node>, Size, Option<LayoutNode>) -> (Rc<Node>, LayoutNode),
    ) -> PreparedFrame {
        let mut prepared = self.prepare(scene, input, typography, |base, viewport, previous| {
            let frame = resolve(base.clone(), viewport, previous);
            // A row edit can cancel a range without invalidating the base scene.
            // Retry once from that base. Structural edits need a fresh render
            // from the host and must never replay a stale range here.
            if frame.1.has_missing_list_rows() && !component.scene_dirty() {
                drop(frame);
                return resolve(base, viewport, None);
            }
            frame
        });
        prepared.source_generation = component.source_generation();
        prepared
    }

    #[expect(
        clippy::expect_used,
        reason = "each host must publish its viewport before the first component render"
    )]
    pub fn prepare(
        &mut self,
        scene: Rc<Node>,
        input: &Interaction,
        typography: Option<Rc<()>>,
        resolve: impl FnOnce(Rc<Node>, Size, Option<LayoutNode>) -> (Rc<Node>, LayoutNode),
    ) -> PreparedFrame {
        let geometry = self
            .geometry
            .expect("publish geometry before preparing a frame");
        let [width, height] = geometry.size;
        let viewport = Size::new(width as f32, height as f32);
        self.cache.update_typography(typography);
        // Supply host defaults before checking the cache. Applying them in
        // resolve would make every inset window look like it created dynamic
        // rows and disable projection even for a simple position change.
        let scene = self.window_scene(scene, geometry.content_insets);
        self.cache
            .prepare_reusing(scene, viewport, input, |scene, previous| {
                resolve(scene, viewport, previous)
            })
    }

    fn window_scene(&mut self, scene: Rc<Node>, insets: [f64; 4]) -> Rc<Node> {
        if insets == [0.0; 4] && self.direction != LayoutDirection::RightToLeft {
            return scene;
        }
        let source = Rc::downgrade(&scene);
        if let Some((last, adjusted)) = &self.window_root
            && last.ptr_eq(&source)
            && let Some(root) = adjusted.upgrade()
        {
            return root;
        }
        let mut root = scene;
        if insets != [0.0; 4] {
            crate::set_window_safe_area(Rc::make_mut(&mut root), insets);
        }
        let root = crate::apply_system_layout_direction(root, self.direction);
        self.window_root = Some((source, Rc::downgrade(&root)));
        root
    }

    /// Publish geometry and text observations from the same prepared pair.
    /// Hosts that own a clock also publish scroll activity here.
    pub fn observe_frame(
        &mut self,
        frame: &PreparedFrame,
        input: &Interaction,
        text: &mut impl crate::TextMeasurer,
        now: Option<Instant>,
    ) {
        if let Some(now) = now {
            self.sync_observers(frame, input, now);
        } else {
            self.observers.sync_frame(frame);
        }
        self.observers.sync_text(frame, input, text);
    }

    pub fn sync_observers(&mut self, frame: &PreparedFrame, input: &Interaction, now: Instant) {
        self.observers.sync_frame(frame);
        self.observers
            .sync_scroll_activity(frame.scene(), frame.layout(), input, now);
    }

    pub fn sync_effects(&mut self, frame: Option<&PreparedFrame>, now: Instant) -> WindowEffects {
        let effects = frame.map_or_else(WindowEffects::default, PreparedFrame::window_effects);
        self.timers.sync(now, effects.timers());
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FramePreparation, Rect};
    use std::cell::Cell;

    #[derive(Default)]
    struct View {
        publications: Cell<usize>,
        dirty: bool,
    }

    struct Text;
    impl crate::TextMeasurer for Text {
        fn measure(&mut self, _: &str, _: f32, _: f32) -> Size {
            Size::new(0.0, 0.0)
        }
    }

    impl Component for View {
        xrack_runtime::component_capabilities!(WindowController);

        fn render(&self) -> Node {
            Node::new("Window", None)
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }

        fn scene_dirty(&self) -> bool {
            self.dirty
        }
    }
    impl xrack_runtime::capabilities::WindowController for View {
        fn publish_window_geometry(&self, _: WindowGeometry) {
            self.publications.set(self.publications.get() + 1);
        }
    }

    #[test]
    fn swipe_neighbor_retries_cancelled_rows_before_publication() {
        use xrack_runtime::{
            Length, ListMetrics, ListRowRenderer, PageIdentity, Repeater, SwipePreviewHandle,
            VecModel,
        };

        for (permanent, dirty) in [(false, false), (true, false), (false, true)] {
            let view = View {
                dirty,
                ..Default::default()
            };
            let mut session = WindowSession::default();
            let input = Interaction::default();
            session.publish_size(&view, Size::new(160.0, 60.0));
            let mut pages = Node::new("SwipeView", None);
            for id in ["current", "next"] {
                pages.push_child(Node::new("SwipePage", Some(id)));
            }
            let handle = SwipePreviewHandle::default();
            handle.request(
                (0, PageIdentity::of(&pages.children[0], 0)),
                (1, PageIdentity::of(&pages.children[1], 1)),
            );
            pages.enable_swipe_preview(handle);
            let calls = Rc::new(Cell::new(0));
            let count = calls.clone();
            let rows = VecModel::from(vec!["first".to_owned(), "second".to_owned()]);
            let repeater = Repeater::<_, ()>::default();
            let mut list = Node::new("ListView", None);
            list.list_view_mut().metrics = Some(ListMetrics {
                row_count: 2,
                first_row: 0,
            });
            list.write_input("width", Length(160.0));
            list.write_input("height", Length(60.0));
            list.write_input("row-height", Length(24.0));
            list.set_list_row_renderer(ListRowRenderer::new(move |range| {
                count.set(count.get() + 1);
                if permanent {
                    return Vec::new();
                }
                repeater.render_range(
                    || rows.clone(),
                    range,
                    |_, read, _| {
                        let text = read();
                        if text == "second" && count.get() == 1 {
                            assert!(rows.set_row(0, "updated".into()));
                        }
                        let mut label = Node::new("Text", None);
                        label.write_input("text", text);
                        label
                    },
                )
            }));
            pages.mount_swipe_pages(|index, page| {
                if index == 1 {
                    page.push_child(list.clone());
                }
            });
            let mut window = view.render();
            pages.write_input("width", Length(160.0));
            pages.write_input("height", Length(60.0));
            window.push_child(pages);
            let frame = session.prepare_component(
                &view,
                Rc::new(window),
                &input,
                None,
                |scene, size, _| {
                    crate::prepare_scene_with_input(&view, scene, size, &mut Text, &input)
                },
            );
            assert_eq!(calls.get(), if dirty { 1 } else { 2 });
            assert_eq!(frame.layout().has_missing_list_rows(), permanent || dirty);
            let pages = &frame.scene().children[0];
            assert!(pages.children[1].children.is_empty());
            let (_, next) = pages
                .stack_view()
                .swipe_preview
                .as_ref()
                .unwrap()
                .page
                .as_ref()
                .unwrap();
            if !permanent && !dirty {
                let rows = &next.children[0].children;
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0].children[0].text("text"), Some("updated"));
            }
        }
    }

    #[test]
    fn an_inset_window_can_project_motion_without_losing_its_safe_area() {
        use xrack_runtime::Length;
        let view = View::default();
        let input = Interaction::default();
        let mut session = WindowSession::default();
        let mut geometry = WindowGeometry {
            size: [380.0, 720.0],
            content_insets: [12.0, 48.0, 12.0, 24.0],
            ..Default::default()
        };
        session.publish_geometry(&view, geometry);
        let scene = |x| {
            let mut root = view.render();
            let mut thumb = Node::new("Rectangle", None);
            for (key, value) in [("x", x), ("width", 20.0), ("height", 20.0)] {
                thumb.write_input(key, Length(value));
            }
            root.push_child(thumb);
            Rc::new(root)
        };
        let prepare = |session: &mut WindowSession, root| {
            session.prepare(root, &input, None, |scene, size, _| {
                crate::prepare_scene_with_input(&view, scene, size, &mut Text, &input)
            })
        };
        let root = scene(8.0);
        let first = prepare(&mut session, root.clone());
        let idle = prepare(&mut session, root.clone());
        assert_eq!(idle.preparation(), FramePreparation::Reused);
        assert!(Rc::ptr_eq(first.scene(), idle.scene()));
        assert_ne!(
            crate::window_safe_area(&root, idle.layout().bounds),
            crate::window_safe_area(idle.scene(), idle.layout().bounds)
        );
        let next = scene(50.0);
        let moved = prepare(&mut session, next.clone());
        assert_eq!(moved.preparation(), FramePreparation::Reprojected);
        assert_eq!(
            moved.layout().children[0].bounds,
            Rect::new(62.0, 48.0, 20.0, 20.0)
        );
        assert_eq!(first.layout().children[0].bounds.x, 20.0);
        geometry.content_insets = [0.0, 12.0, 0.0, 8.0];
        session.publish_geometry(&view, geometry);
        let rotated = prepare(&mut session, next);
        assert_eq!(rotated.preparation(), FramePreparation::LaidOut);
        assert_eq!(
            rotated.layout().children[0].bounds,
            Rect::new(50.0, 12.0, 20.0, 20.0)
        );
    }

    #[test]
    fn stable_inputs_reuse_layout_but_insets_direction_and_font_changes_relayout() {
        let view = View::default();
        let mut session = WindowSession::default();
        let root = view.render_shared();
        let input = Interaction::default();
        let font = Rc::new(());
        let prepare = |session: &mut WindowSession, font: Rc<()>| {
            session.prepare(root.clone(), &input, Some(font), |scene, size, _| {
                crate::prepare_scene_with_input(&view, scene, size, &mut Text, &input)
            })
        };
        let size = Size::new(640.0, 360.0);
        assert!(session.publish_size(&view, size));
        assert_eq!(prepare(&mut session, font.clone()).viewport(), size);
        assert!(!session.publish_size(&view, size));
        assert_eq!(view.publications.get(), 1);
        assert_eq!(
            prepare(&mut session, font.clone()).preparation(),
            FramePreparation::Reused
        );
        session.set_layout_direction(LayoutDirection::RightToLeft);
        let rtl = prepare(&mut session, font.clone());
        assert_eq!(
            rtl.scene().layout_direction(),
            Some(LayoutDirection::RightToLeft)
        );
        assert_eq!(rtl.preparation(), FramePreparation::LaidOut);
        let geometry = WindowGeometry {
            content_insets: [5.0; 4],
            ..session.geometry()
        };
        assert!(session.publish_geometry(&view, geometry));
        let inset = prepare(&mut session, font.clone());
        assert_eq!(inset.preparation(), FramePreparation::LaidOut);
        assert_eq!(
            crate::window_safe_area(inset.scene(), inset.layout().bounds),
            Rect::new(5.0, 5.0, 630.0, 350.0)
        );
        assert_eq!(
            prepare(&mut session, Rc::new(())).preparation(),
            FramePreparation::LaidOut
        );
        assert!(root.layout_direction().is_none());
    }
}
