//! Test XRack components without opening a window.
//!
//! `UiDriver` routes input through XRack's layout and interaction state machine.
//! Both generated Rust components and interpreter instances implement `Component`.
use std::time::{Duration, Instant};
pub use xrack_layout::{
    ActivationKey, EditAction, NavigationKey, Point, Rect, Size, TableEditCommit, TextMeasurer,
};
use xrack_layout::{
    ChoiceKey, EditSource, FocusObservers, Interaction, LayoutNode, MenuKey, MenuPanel,
    MenuShortcut, PreparedFrame, RowLayoutCache, ScrollBarUpdate, WindowSession,
    prepare_scene_with_row_cache,
};
use xrack_runtime::ItemKind;
pub use xrack_runtime::{ApplicationState, RowKey, WindowGeometry};
use xrack_runtime::{
    Component, ControlAction, EventResult, KeyEvent, KeyPhase, Node, RowSelection, ScrollRequests,
    TextCommand,
};

mod batch;
mod contract;
pub use contract::{ClipboardAccess, ControlSnapshot};
mod mobile;
mod pointer;
mod scenario;
pub use batch::UiBatch;
pub use pointer::{ContactButton, ContactPhase, PointerDevice, PointerStep};
pub use scenario::{Failure, Key, Report, Scenario, Step, value_json};

/// Approximate text metrics independent of installed fonts.
#[derive(Debug, Clone, Copy, Default)]
pub struct FixedText;

impl TextMeasurer for FixedText {
    fn typography_revision(&self) -> Option<std::rc::Rc<()>> {
        // FixedText has no mutable metrics. All drivers on this thread
        // can identify the same immutable typography.
        thread_local! { static METRICS: std::rc::Rc<()> = std::rc::Rc::new(()); }
        Some(METRICS.with(std::rc::Rc::clone))
    }

    fn measure(&mut self, text: &str, font_size: f32, max_width: f32) -> Size {
        let width = text.chars().count() as f32 * font_size * 0.55;
        Size::new(width.min(max_width), font_size)
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum TargetError {
    #[error("no materialized UI target matches {0}")]
    Missing(String),
    #[error("multiple UI targets match {0}; scope the query to a view and row")]
    Ambiguous(String),
    #[error("UI target {0} is invisible, disabled, or outside the viewport")]
    Unavailable(String),
    #[error("click did not reach {0}; hit target was {1}")]
    Missed(String, String),
}

/// Drives a component on the test thread with an explicit clock for DSL timers.
pub struct UiDriver<C, T = FixedText> {
    component: C,
    text: T,
    input: Interaction,
    frame: PreparedFrame,
    session: WindowSession,
    rows: RowLayoutCache,
    scroll_requests: ScrollRequests,
    focus_requests: xrack_runtime::FocusRequests,
    scene_touches: xrack_layout::SceneTouches,
    focus_observers: FocusObservers,
    hover_observers: xrack_layout::HoverObservers,
    hover_point: Option<Point>,
    now: Instant,
    pointers: pointer::PointerStream,
    application_state: Option<ApplicationState>,
    reveal_editor: bool,
}

impl<C: Component> UiDriver<C> {
    /// Use deterministic text metrics and a viewport in logical pixels.
    pub fn headless(component: C, viewport: Size) -> Self {
        Self::new(component, FixedText, viewport)
    }
}

impl<C: Component, T: TextMeasurer> UiDriver<C, T> {
    pub fn new(component: C, text: T, viewport: Size) -> Self {
        let geometry = WindowGeometry {
            size: [viewport.width.into(), viewport.height.into()],
            ..Default::default()
        };
        Self::with_window(component, text, geometry, None, None)
    }

    fn with_window(
        mut component: C,
        mut text: T,
        geometry: WindowGeometry,
        floating: Option<Rect>,
        application_state: Option<ApplicationState>,
    ) -> Self {
        let mut session = WindowSession::default();
        if let Some(state) = application_state {
            component.publish_application_state(state, false);
        }
        session.publish_geometry(&component, geometry);
        let mut input = Interaction::default();
        input.set_floating_keyboard(floating);
        let mut rows = RowLayoutCache::default();
        let frame = session.prepare_component(
            &component,
            component.render_shared(),
            &input,
            text.typography_revision(),
            |scene, viewport, _| {
                prepare_scene_with_row_cache(
                    &component, scene, viewport, &mut text, &input, &mut rows,
                )
            },
        );
        input.reconcile_frame(&frame, None);
        let now = Instant::now();
        session.sync_observers(&frame, &input, now);
        let mut driver = Self {
            component,
            text,
            input,
            frame,
            session,
            rows,
            scroll_requests: ScrollRequests::default(),
            focus_requests: xrack_runtime::FocusRequests::default(),
            scene_touches: Default::default(),
            focus_observers: FocusObservers::default(),
            hover_observers: Default::default(),
            hover_point: None,
            now,
            pointers: Default::default(),
            application_state,
            reveal_editor: false,
        };
        driver.settle_lifecycle();
        driver.sync_timers();
        driver
    }

    fn settle_lifecycle(&mut self) {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let settled = xrack_runtime::settle_scene(|pass| {
            if pass != 0 {
                self.prepare();
            }
            self.session.observers.sync_frame(&self.frame);
            self.session
                .observers
                .sync_text(&self.frame, &self.input, &mut self.text);
            let delivered = self
                .session
                .dispatch_component_events(&mut self.component, self.frame.scene());
            self.apply_input_requests();
            delivered && !self.component.scene_dirty() && self.focus_requests.is_empty()
        });
        if !settled && self.component.scene_dirty() {
            // Publish the latest values even if a feedback loop used up the
            // budget. Leave notification delivery pending for the next tick.
            self.prepare();
        }
    }

    /// Match the desktop and embedded command order. In particular the next
    /// command in a toolbar callback must see the preceding edit's new value.
    fn apply_input_requests(&mut self) {
        use xrack_layout::FrameRequestOutcome;
        for request in self.focus_requests.drain_commands() {
            let changed = match self.frame.apply_input_request(
                &mut self.component,
                &mut self.input,
                &mut self.scene_touches,
                request,
            ) {
                FrameRequestOutcome::Skipped => continue,
                FrameRequestOutcome::TextEdited { focused } => {
                    self.reveal_editor |= focused;
                    true
                }
                FrameRequestOutcome::SceneTouch => true,
                FrameRequestOutcome::Focus { command, scrolled } => {
                    if let Some(command) = command {
                        let scene = self.frame.scene();
                        match command {
                            TextCommand::Undo | TextCommand::Redo => {
                                self.input.replay_text_edit(
                                    &mut self.component,
                                    scene,
                                    command == TextCommand::Redo,
                                );
                            }
                            _ => self.input.apply_text_selection(scene, command),
                        }
                    }
                    scrolled || command.is_some()
                }
            };
            if changed && self.component.scene_dirty() {
                self.prepare();
            }
        }
    }

    /// Whether a chain of synchronous lifecycle handlers exceeded this
    /// update's budget. Calling finish_loader_frame resumes it.
    pub fn has_pending_commit(&self) -> bool {
        self.session.has_pending_commit()
    }

    fn prepare_and_settle(&mut self) {
        self.prepare();
        self.settle_lifecycle();
    }

    /// Cumulative row measurements and reuse across preparations.
    pub fn row_layout_stats(&self) -> xrack_layout::RowLayoutStats {
        self.rows.stats()
    }

    fn layout_frame(&mut self) -> PreparedFrame {
        self.session.prepare_component(
            &self.component,
            self.component.render_shared(),
            &self.input,
            self.text.typography_revision(),
            |scene, viewport, previous| {
                if self.text.typography_revision().is_none() {
                    // A custom measurer without an identity can change its metrics
                    // at any time. Never reuse placements across that boundary.
                    self.rows = RowLayoutCache::default();
                    return xrack_layout::prepare_scene_with_input(
                        &self.component,
                        scene,
                        viewport,
                        &mut self.text,
                        &self.input,
                    );
                }
                self.rows.use_recycled_layout(previous);
                let frame = prepare_scene_with_row_cache(
                    &self.component,
                    scene,
                    viewport,
                    &mut self.text,
                    &self.input,
                    &mut self.rows,
                );
                self.rows.use_recycled_layout(None);
                frame
            },
        )
    }

    fn prepare(&mut self) {
        self.frame = self.layout_frame();
        let (scene, layout) = self.frame.parts();
        let floating = self.input.floating_keyboard();
        let mut shifted = false;
        if floating.is_some() || self.input.keyboard_avoidance().is_some() {
            shifted = self
                .input
                .avoid_floating_keyboard(scene, layout, floating, None);
        }
        if std::mem::take(&mut self.reveal_editor) {
            shifted |= self.input.reveal_focused_editor(scene, layout);
        }
        if shifted {
            self.frame = self.layout_frame();
        }
        self.input.reconcile_frame(&self.frame, None);
        self.sync_timers();
    }

    fn sync_timers(&mut self) {
        self.session.sync_effects(Some(&self.frame), self.now);
    }

    /// Advance DSL timers and deliver due callbacks using the runtime's timer queue.
    /// Repeating timers coalesce missed ticks, just as in a desktop window.
    pub fn advance_time(&mut self, elapsed: Duration) {
        self.now += elapsed;
        for _ in 0..64 {
            let Some(delivery) = self.session.timers.next_due(self.now) else {
                if self
                    .pointers
                    .deadline()
                    .is_some_and(|deadline| deadline <= self.now)
                {
                    self.refresh();
                }
                return;
            };
            self.update(|_| {
                delivery.fire();
            });
        }
        assert!(
            self.session
                .timers
                .deadline()
                .is_none_or(|deadline| deadline > self.now),
            "DSL timer callbacks did not settle after 64 deliveries"
        );
    }

    /// Advance to the next active GameClock boundary, using the same clock
    /// fractions as a manual step in Live Preview. Returns false when no
    /// fixed clock can advance, for example when a game is paused.
    pub fn advance_tick(&mut self) -> bool {
        let Some(elapsed) = self.session.timers.next_game_step() else {
            return false;
        };
        // Include clocks that were created by input or restored from a save.
        self.session.timers.set_frame_baselines(self.now);
        self.advance_frame(elapsed);
        true
    }

    /// Advance the clock and deliver a frame to FrameAnimation and GameClock.
    pub fn advance_frame(&mut self, elapsed: Duration) {
        self.advance_time(elapsed);
        let mut deliveries = self
            .session
            .timers
            .frame_deliveries(self.now)
            .into_iter()
            .peekable();
        while let Some(delivery) = deliveries.next() {
            let _focus = self.focus_requests.enter();
            let _scroll = self.scroll_requests.enter();
            if self
                .session
                .timers
                .fire_frame_group(delivery, &mut deliveries, || {
                    self.focus_requests.is_empty()
                        && self.scroll_requests.is_empty()
                        && !self.input.has_pending_swipe_events()
                })
            {
                self.refresh();
            }
        }
    }

    fn refresh(&mut self) {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.prepare_and_settle();
        let scrolled = self
            .input
            .take_scroll_events(self.frame.scene(), self.frame.layout());
        if self.input.apply_pending_scroll_requests(
            self.frame.scene(),
            self.frame.layout(),
            self.scroll_requests.drain_pending(),
            |_, _| None,
        ) {
            self.prepare_and_settle();
        }
        self.session
            .sync_observers(&self.frame, &self.input, self.now);
        for event in scrolled {
            event.apply(&mut self.component, self.frame.scene());
        }
        if self.component.scene_dirty() {
            self.prepare_and_settle();
        }
        self.apply_input_requests();
        if self.sync_direct_pointers() {
            self.prepare_and_settle();
        }
        // Pointer and tab navigation can finish a text edit before the
        // next key event. Deliver the same committed frame as a native host.
        self.focus_observers
            .publish_frame(&mut self.input, &mut self.component, &self.frame, true);
        self.session
            .observers
            .sync_text(&self.frame, &self.input, &mut self.text);
        let events = self.hover_observers.sync(
            &self.input,
            self.frame.scene(),
            self.frame.layout(),
            self.hover_point,
        );
        for event in events {
            event.apply(&mut self.component, self.frame.scene());
        }
        if self.component.scene_dirty() {
            self.prepare_and_settle();
        }
    }

    /// Move a mouse without pressing it. Coordinates are logical window pixels.
    /// Passing None delivers a window leave and clears all hover observations.
    pub fn hover_at(&mut self, point: Option<Point>) {
        if let Some(point) = point {
            self.input
                .pointer_move(self.frame.scene(), self.frame.layout(), point);
        } else {
            self.input.pointer_leave();
        }
        self.hover_point = point;
        self.refresh();
    }

    pub fn finish_loader_frame(&mut self) -> bool {
        if !self.has_pending_commit() && !xrack_runtime::finish_loader_frame(self.frame.scene()) {
            return false;
        }
        self.refresh();
        true
    }

    /// Dispatch capture and bubble key events through the focused scene route.
    pub fn dispatch_focus_key(&mut self, event: &KeyEvent, pressed: bool) -> EventResult {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.focus_observers
            .publish_frame(&mut self.input, &mut self.component, &self.frame, true);
        let Some(route) = self
            .input
            .key_route(self.frame.scene(), self.frame.layout())
        else {
            return EventResult::Reject;
        };
        let (capture, bubble) = if pressed {
            (KeyPhase::CapturePressed, KeyPhase::Pressed)
        } else {
            (KeyPhase::CaptureReleased, KeyPhase::Released)
        };
        let mut result = EventResult::Reject;
        for phase in [capture, bubble] {
            result = route
                .dispatch(
                    &mut self.component,
                    self.frame.scene(),
                    self.frame.layout(),
                    phase,
                    event,
                )
                .unwrap_or(EventResult::Reject);
            if result == EventResult::Accept {
                break;
            }
        }
        self.refresh();
        result
    }

    /// Re-layout the existing component in a new logical viewport.
    pub fn resize(&mut self, viewport: Size) {
        self.input.set_floating_keyboard(None);
        self.session.publish_size(&self.component, viewport);
        self.refresh();
    }

    pub fn scroll(&mut self, id: &str, delta: Point) -> bool {
        self.batch(|batch| batch.scroll(id, delta))
    }

    fn apply_scroll(&mut self, point: Point, delta: Point) -> bool {
        self.input
            .pointer_move(self.frame.scene(), self.frame.layout(), point);
        self.input.scroll_wheel(self.frame.layout(), delta, false)
    }

    pub fn scroll_at(&mut self, point: Point, delta: Point) -> bool {
        let moved = self.apply_scroll(point, delta);
        if moved {
            self.refresh();
        }
        moved
    }

    pub fn scroll_to_top(&mut self) -> bool {
        let moved = self
            .input
            .scroll_to_top(self.frame.scene(), self.frame.layout());
        if moved {
            self.refresh();
        }
        moved
    }

    pub fn scroll_bar(&self, id: &str) -> Option<xrack_layout::ScrollBarGeometry> {
        let path = self.path(id);
        self.frame
            .layout()
            .at_path(&path)?
            .scroll_control_geometry(self.frame.scene().at_path(&path)?)
    }

    pub fn drag_scroll_bar(&mut self, id: &str, fraction: f32, touch: bool) -> bool {
        self.drag_scroll_bar_with(id, fraction, touch, |_| true)
    }

    /// Inspect the committed move before release. Returning false cancels the capture.
    pub fn drag_scroll_bar_with(
        &mut self,
        id: &str,
        fraction: f32,
        touch: bool,
        finish: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        let Some(bar) = self.scroll_bar(id) else {
            return false;
        };
        let start = Point {
            x: bar.thumb.x + bar.thumb.width * 0.5,
            y: bar.thumb.y + bar.thumb.height * 0.5,
        };
        // Drag past the end stops so rounding the grab point cannot miss an endpoint.
        let overrun = if fraction <= 0.0 {
            -1.0
        } else if fraction >= 1.0 {
            1.0
        } else {
            0.0
        };
        let mut end = start;
        match bar.orientation {
            xrack_runtime::Orientation::Horizontal => {
                end.x = bar.track.x
                    + bar.thumb.width * 0.5
                    + (bar.track.width - bar.thumb.width) * fraction
                    + overrun;
            }
            xrack_runtime::Orientation::Vertical => {
                end.y = bar.track.y
                    + bar.thumb.height * 0.5
                    + (bar.track.height - bar.thumb.height) * fraction
                    + overrun;
            }
        }
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let update = if touch {
            if self
                .input
                .touch_scroll_bar_press(self.frame.scene(), self.frame.layout(), start)
                .is_none()
            {
                return false;
            }
            self.input
                .touch_scroll_bar_drag(self.frame.scene(), self.frame.layout(), end)
        } else {
            self.input
                .pointer_move(self.frame.scene(), self.frame.layout(), start);
            if self
                .input
                .scroll_bar_press(self.frame.scene(), self.frame.layout())
                .is_none()
            {
                return false;
            }
            self.input
                .pointer_move(self.frame.scene(), self.frame.layout(), end);
            self.input
                .scroll_bar_drag(self.frame.scene(), self.frame.layout())
                .unwrap_or(ScrollBarUpdate::Unchanged)
        };
        let moved = self.apply_scroll_bar(update);
        if !finish(self) {
            if touch {
                self.input.finish_touch_scroll_bar();
            } else {
                self.input.finish_scroll_bar();
            }
            return moved;
        }
        let release = if touch {
            self.input
                .release_touch_scroll_bar(self.frame.scene(), self.frame.layout(), end)
        } else {
            self.input
                .release_scroll_bar(self.frame.scene(), self.frame.layout())
        };
        moved | release.is_some_and(|update| self.apply_scroll_bar(update))
    }

    pub fn scroll_bar_key(&mut self, key: NavigationKey) -> Option<bool> {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let update = self
            .input
            .scroll_bar_key(self.frame.scene(), self.frame.layout(), key)?;
        Some(self.apply_scroll_bar(update))
    }

    fn apply_scroll_bar(&mut self, update: ScrollBarUpdate) -> bool {
        let moved = update.apply(&mut self.component, self.frame.scene());
        if moved {
            self.refresh();
        }
        moved
    }

    pub fn drag_viewport_from(&mut self, id: &str, delta: Point) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let path = self.path(id);
        self.move_to(&path);
        let start = self.point_at(&path);
        let end = Point {
            x: start.x + delta.x,
            y: start.y + delta.y,
        };
        let now = self.now;
        self.input
            .pointer_press_in_scene(self.frame.scene(), self.frame.layout());
        self.input
            .arm_drag(self.frame.scene(), self.frame.layout(), start);
        self.input
            .arm_mouse_viewport_pan(self.frame.scene(), self.frame.layout(), start, now);
        let moved = self.input.move_scroll_gesture(
            self.frame.scene(),
            self.frame.layout(),
            end,
            now + Duration::from_millis(20),
        );
        let claimed = self.input.mouse_viewport_pan_claimed();
        if moved {
            self.refresh();
        }
        if claimed {
            self.input.end_scroll_gesture(
                self.frame.scene(),
                self.frame.layout(),
                end,
                now + Duration::from_millis(160),
            );
        } else {
            self.input.cancel_scroll_gesture();
            self.input
                .pointer_move(self.frame.scene(), self.frame.layout(), end);
            if let Some(target) = self.input.pointer_release_target() {
                self.component
                    .dispatch_at(self.frame.scene(), &target.path, "clicked");
            }
            self.refresh();
        }
        claimed
    }

    pub fn scene(&self) -> &Node {
        self.frame.scene()
    }
    /// The scene and layout published for the current input state.
    pub fn prepared_frame(&self) -> &PreparedFrame {
        &self.frame
    }
    pub fn component(&self) -> &C {
        &self.component
    }
    pub fn input(&self) -> &Interaction {
        &self.input
    }

    /// Resolve a unique ID among the materialized scene nodes.
    pub fn find_path(&self, id: &str) -> Result<Vec<usize>, TargetError> {
        find_path(self.frame.scene(), Vec::new(), id.to_owned(), |node| {
            node.element_id() == Some(id)
        })
    }

    /// Resolve a materialized row by its stable model key within the named view.
    /// Pass a child ID to select an element within that row.
    pub fn find_row_path(
        &self,
        view: &str,
        key: RowKey,
        child: Option<&str>,
    ) -> Result<Vec<usize>, TargetError> {
        let view_path = self.find_path(view)?;
        let view_node = self
            .frame
            .scene()
            .at_path(&view_path)
            .ok_or_else(|| TargetError::Missing(view.into()))?;
        let row = find_path(
            view_node,
            view_path,
            format!("{view} row {key:?}"),
            |node| node.row_key == Some(key),
        )?;
        match child {
            Some(id) => {
                let node = self
                    .frame
                    .scene()
                    .at_path(&row)
                    .ok_or_else(|| TargetError::Missing(id.into()))?;
                find_path(
                    node,
                    row,
                    format!("{view} row {key:?} child {id}"),
                    |node| node.element_id() == Some(id),
                )
            }
            None => Ok(row),
        }
    }

    /// Resolve a materialized table cell by model row key and logical column index.
    /// The column index is the index used by the table's selection API.
    pub fn find_table_cell_path(
        &self,
        view: &str,
        key: RowKey,
        column: usize,
    ) -> Result<Vec<usize>, TargetError> {
        let mut path = self.find_row_path(view, key, None)?;
        if self
            .frame
            .scene()
            .at_path(&path)
            .is_some_and(|node| node.kind == ItemKind::ListRow)
        {
            path.push(0);
        }
        if self
            .frame
            .scene()
            .at_path(&path)
            .is_some_and(|node| node.kind == ItemKind::TableRow && node.child_at(column).is_some())
        {
            path.push(column);
            return Ok(path);
        }
        Err(TargetError::Missing(format!(
            "{view} row {key:?} column {column}"
        )))
    }

    #[track_caller]
    pub fn path(&self, id: &str) -> Vec<usize> {
        self.find_path(id).unwrap_or_else(|error| panic!("{error}"))
    }

    /// Current logical extent, including viewport steps during a replay.
    pub fn viewport_size(&self) -> Size {
        self.frame.viewport()
    }

    /// Prepared layout for the current frame, usable with the native renderer.
    pub fn layout(&self) -> &LayoutNode {
        self.frame.layout()
    }

    #[track_caller]
    pub fn bounds(&self, id: &str) -> xrack_layout::Rect {
        self.frame
            .layout()
            .at_path(&self.path(id))
            .unwrap_or_else(|| panic!("UI target {id:?} has no layout"))
            .bounds
    }

    pub fn layout_at(&self, path: &[usize]) -> Option<&LayoutNode> {
        self.frame.layout().at_path(path)
    }

    #[track_caller]
    pub fn node(&self, id: &str) -> &Node {
        self.frame
            .scene()
            .at_path(&self.path(id))
            .unwrap_or_else(|| panic!("UI target {id:?} left the scene"))
    }

    pub fn focused(&self) -> Option<&str> {
        self.input.focused.as_ref()?.element_id()
    }

    pub fn can_hit(&mut self, id: &str) -> bool {
        let path = self.path(id);
        let Ok(point) = self.hit_point(&path) else {
            return false;
        };
        self.input
            .pointer_move(self.frame.scene(), self.frame.layout(), point);
        self.input
            .hovered
            .as_ref()
            .is_some_and(|target| target.path == path)
    }

    #[track_caller]
    fn move_to(&mut self, path: &[usize]) {
        let point = self.point_at(path);
        self.input
            .pointer_move(self.frame.scene(), self.frame.layout(), point);
    }

    #[track_caller]
    fn point_at(&self, path: &[usize]) -> Point {
        self.hit_point(path)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    fn hit_point(&self, path: &[usize]) -> Result<Point, TargetError> {
        let item = self
            .frame
            .item_at(path)
            .ok_or_else(|| TargetError::Missing(format!("{path:?}")))?;
        let (node, item) = (item.node, item.layout);
        let bounds = if let Some(header) = item.tab_header {
            header
        } else if node.group_checkable() {
            item.group_header(node)
        } else {
            item.bounds
        };
        let mut hit = item.visible_window_bounds(bounds);
        if let Some(keyboard) = self.input.floating_keyboard() {
            hit = mobile::unobstructed_part(hit, keyboard);
        }
        if hit.width <= 0.0 || hit.height <= 0.0 {
            return Err(TargetError::Unavailable(
                node.element_id()
                    .map_or_else(|| format!("{path:?}"), str::to_owned),
            ));
        }
        Ok(Point {
            x: hit.x + hit.width * 0.5,
            y: hit.y + hit.height * 0.5,
        })
    }

    #[track_caller]
    pub fn click(&mut self, id: &str) {
        self.click_at_path(&self.path(id));
    }

    #[track_caller]
    pub fn click_at_path(&mut self, path: &[usize]) {
        self.try_click_at_path(path)
            .unwrap_or_else(|error| panic!("{error}"));
    }

    pub fn try_click(&mut self, id: &str) -> Result<(), TargetError> {
        self.try_click_at_path(&self.find_path(id)?)
    }

    fn try_click_at_path(&mut self, path: &[usize]) -> Result<(), TargetError> {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.try_move_to(path)?;
        if self
            .input
            .menu_press(self.frame.scene(), self.frame.layout())
        {
            self.release_menu();
            return Ok(());
        }
        if self
            .input
            .choice_press(self.frame.scene(), self.frame.layout())
        {
            if let Some(action) = self
                .input
                .choice_release(self.frame.scene(), self.frame.layout())
            {
                self.apply_choice(action);
            }
            self.refresh();
            return Ok(());
        }
        if let Some(close) = self
            .input
            .popup_outside_press(self.frame.scene(), self.frame.layout())
        {
            assert!(
                self.component
                    .control_at(self.frame.scene(), &close.path, close.action)
            );
            self.refresh();
            self.try_move_to(path)?;
        }
        if let Some(update) = self
            .input
            .scroll_bar_press(self.frame.scene(), self.frame.layout())
        {
            self.apply_scroll_bar(update);
            if let Some(update) = self
                .input
                .release_scroll_bar(self.frame.scene(), self.frame.layout())
            {
                self.apply_scroll_bar(update);
            }
            return Ok(());
        }
        if self.input.dialog_pointer_press(self.frame.layout()) {
            if let Some(close) = self
                .input
                .dialog_pointer_release(self.frame.scene(), self.frame.layout())
            {
                self.component
                    .control_at(self.frame.scene(), &close.path, close.action);
                self.refresh();
                return Ok(());
            }
            // An inert backdrop or disabled child must not count as a click.
            let wanted = self.frame.scene().at_path(path).and_then(Node::element_id);
            return Err(TargetError::Missed(
                wanted.map_or_else(|| format!("{path:?}"), str::to_owned),
                "modal overlay".to_owned(),
            ));
        }
        self.input
            .pointer_press_in_scene(self.frame.scene(), self.frame.layout());
        // Resolve a hit on a control part before consuming the pressed target.
        if let Some(part) = self
            .input
            .control_part_release(self.frame.scene(), self.frame.layout())
            && part.path == path
        {
            self.component
                .control_at(self.frame.scene(), path, part.action);
            self.refresh();
            return Ok(());
        }
        let target = self.input.pointer_release_target();
        // Evaluate click-to-edit against the pre-selection snapshot. A
        // selected-click policy must distinguish the first click from the next.
        self.input.table_cell_click(
            self.frame.scene(),
            self.frame.layout(),
            target.as_ref(),
            self.now,
        );
        let wanted = self.frame.scene().at_path(path).and_then(Node::element_id);
        if let Some(target) = target.filter(|target| target.path == path) {
            self.activate_target(target);
            return Ok(());
        }
        let hit = self
            .input
            .hovered
            .as_ref()
            .and_then(|target| target.element_id());
        Err(TargetError::Missed(
            wanted.map_or_else(|| format!("{path:?}"), str::to_owned),
            hit.unwrap_or("no named control").to_owned(),
        ))
    }

    fn try_move_to(&mut self, path: &[usize]) -> Result<(), TargetError> {
        let point = self.hit_point(path)?;
        self.input
            .pointer_move(self.frame.scene(), self.frame.layout(), point);
        Ok(())
    }

    fn activate_target(&mut self, mut target: xrack_layout::Target) -> bool {
        if let Some(selection) = self.input.list_item_delegate_selection(
            self.frame.scene(),
            self.frame.layout(),
            &target,
        ) {
            let Some(row) = target.row_key else {
                return false;
            };
            assert!(self.component.control_at(
                self.frame.scene(),
                &selection.path,
                selection.action
            ));
            self.refresh();
            let Some(resolved) = self.input.resolve_item_delegate(
                self.frame.scene(),
                self.frame.layout(),
                &selection.path,
                row,
            ) else {
                return false;
            };
            target = resolved;
        }
        if let Some(selection) = self.input.table_delegate_selection(
            self.frame.scene(),
            self.frame.layout(),
            &target,
            RowSelection::Replace,
        ) {
            self.component
                .control_at(self.frame.scene(), &selection.path, selection.action);
            self.refresh();
            if self.frame.scene().row_key_at(&target.path) != target.row_key {
                return true;
            }
        }
        let action = self
            .input
            .dialog_button(self.frame.scene(), self.frame.layout(), &target)
            .or_else(|| {
                self.input.select_group_option_with_selection(
                    self.frame.scene(),
                    self.frame.layout(),
                    &target,
                    RowSelection::Replace,
                )
            });
        let changed = if let Some(action) = action {
            self.component
                .control_at(self.frame.scene(), &action.path, action.action)
        } else {
            self.input
                .open_menu_bar(self.frame.scene(), self.frame.layout(), target.clone())
                || self.input.open_choice_at_pointer(
                    self.frame.scene(),
                    self.frame.layout(),
                    target.clone(),
                )
                || self
                    .component
                    .dispatch_at(self.frame.scene(), &target.path, "clicked")
        };
        self.refresh();
        changed
    }

    /// Activate the focused control as with Enter or Space.
    pub fn activate(&mut self, key: ActivationKey) -> bool {
        if self.input.text_composition_active() {
            return true;
        }
        if self.input.menu_open() {
            self.menu_key(MenuKey::Accept);
            return true;
        }
        if self.input.choice_open()
            && (key == ActivationKey::Enter
                || self
                    .input
                    .focused
                    .as_ref()
                    .and_then(|target| target.node_in(self.frame.scene()))
                    .is_some_and(|node| {
                        node.kind == ItemKind::ComboBox && !xrack_runtime::combo_editable(node)
                    }))
        {
            self.choice_key(ChoiceKey::Accept);
            return true;
        }
        if key == ActivationKey::Enter
            && self
                .input
                .focused
                .as_ref()
                .is_some_and(|target| self.input.table_cell_editing(&target.path))
        {
            self.finish_table_edit();
            return true;
        }
        if key == ActivationKey::Enter
            && self
                .input
                .focused
                .as_ref()
                .and_then(|target| target.node_in(self.frame.scene()))
                .is_some_and(|node| node.return_key() != xrack_runtime::ReturnKey::Auto)
        {
            return self.submit_editor();
        }
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.input.key_press_with_scene(self.frame.scene(), key);
        let Some(target) = self.input.key_release_with_scene(self.frame.scene(), key) else {
            return false;
        };
        let target = self
            .input
            .current_item_delegate(self.frame.scene(), self.frame.layout(), &target)
            .unwrap_or(target);
        self.activate_target(target)
    }

    pub fn tab(&mut self) {
        self.tab_with_direction(false);
    }

    /// Apply the same paste destination and validation as a native clipboard read.
    pub fn paste_table(&mut self, text: &str) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let scene = self.frame.scene();
        let Some(apply) = self
            .input
            .table_paste_target(scene, self.frame.layout())
            .and_then(|target| target.prepare(&self.component, scene))
        else {
            return false;
        };
        let changed = apply(text);
        self.refresh();
        changed
    }

    /// Apply a table fill or a tree/list selection key through the shared input router.
    pub fn selection_key(&mut self, key: &str, modifiers: xrack_runtime::KeyModifiers) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let scene = self.frame.scene();
        let layout = self.frame.layout();
        let changed = if let Some((target, direction)) =
            self.input.table_fill_key(scene, layout, key, modifiers)
        {
            target.fill(&self.component, scene, direction)
        } else if let Some(action) = self
            .input
            .selection_key_action(scene, layout, key, modifiers)
        {
            self.component
                .control_at(scene, &action.path, action.action)
        } else {
            return false;
        };
        self.refresh();
        changed
    }

    /// Replay one committed table transaction at the current focus.
    pub fn replay_table_edit(&mut self, redo: bool) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let scene = self.frame.scene();
        let Some(path) = self
            .input
            .table_edit_history_target(scene, self.frame.layout())
        else {
            return false;
        };
        let changed = self.component.replay_table_edit_at(scene, path, redo);
        self.refresh();
        changed
    }

    pub fn begin_table_edit(&mut self) -> bool {
        self.input
            .begin_table_edit(self.frame.scene(), self.frame.layout())
    }

    /// Commit an active cell editor using normal validation and model writes.
    pub fn finish_table_edit(&mut self) -> TableEditCommit {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let result = self
            .input
            .finish_table_edit(&mut self.component, self.frame.scene());
        self.refresh();
        result
    }

    pub fn tab_with_direction(&mut self, backward: bool) {
        if self.input.text_composition_active() {
            return;
        }
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        if let Some(origin) = self.input.tab_edit_origin(self.frame.scene()) {
            use xrack_layout::TableEditCommit;
            let result = self
                .input
                .finish_table_edit(&mut self.component, self.frame.scene());
            if result == TableEditCommit::Kept {
                return;
            }
            self.refresh();
            if matches!(
                result,
                TableEditCommit::Changed | TableEditCommit::Unchanged
            ) && let Some(target) = self.input.next_table_edit_target(
                &self.component,
                self.frame.scene(),
                self.frame.layout(),
                &origin,
                backward,
            ) {
                if self.input.apply_scroll_requests(
                    self.frame.scene(),
                    self.frame.layout(),
                    [target.scroll_request()],
                ) {
                    self.prepare_and_settle();
                }
                if self.input.begin_table_edit_target(
                    self.frame.scene(),
                    self.frame.layout(),
                    &target,
                ) {
                    self.refresh();
                    return;
                }
            }
        }
        // focus_next reports scrolling. Focus changes also need delivery
        // when both editors are already visible in the same viewport.
        self.input.dismiss_choice();
        self.input.dismiss_menu();
        self.input
            .focus_next(self.frame.scene(), self.frame.layout(), backward);
        self.refresh();
    }

    /// Send a complete key press, including the release of any range adjustment.
    pub fn navigate(&mut self, key: NavigationKey) -> bool {
        self.navigate_with(key, xrack_runtime::KeyModifiers::default())
    }

    pub fn navigate_with(
        &mut self,
        key: NavigationKey,
        modifiers: xrack_runtime::KeyModifiers,
    ) -> bool {
        if self.input.text_composition_active() {
            return true;
        }
        if self.input.menu_open() {
            self.menu_key(match key {
                NavigationKey::Home => MenuKey::Home,
                NavigationKey::End => MenuKey::End,
                NavigationKey::Up => MenuKey::Up,
                NavigationKey::Down => MenuKey::Down,
                NavigationKey::Left => MenuKey::Left,
                NavigationKey::Right => MenuKey::Right,
                NavigationKey::PageUp | NavigationKey::PageDown => return false,
            });
            return true;
        }
        if self.input.choice_open() {
            self.choice_key(match key {
                NavigationKey::Home => ChoiceKey::Home,
                NavigationKey::End => ChoiceKey::End,
                NavigationKey::Up => ChoiceKey::Up,
                NavigationKey::Down => ChoiceKey::Down,
                NavigationKey::PageUp => ChoiceKey::PageUp,
                NavigationKey::PageDown => ChoiceKey::PageDown,
                NavigationKey::Left | NavigationKey::Right => return false,
            });
            return true;
        }
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let Some(action) = self.input.navigate(
            self.frame.scene(),
            self.frame.layout(),
            key,
            modifiers,
            true,
        ) else {
            return false;
        };
        let range = matches!(action, xrack_layout::NavigationAction::Range(_));
        action.apply(&mut self.component, self.frame.scene());
        self.refresh();
        if range
            && let Some(release) = self.input.navigate(
                self.frame.scene(),
                self.frame.layout(),
                key,
                modifiers,
                false,
            )
        {
            release.apply(&mut self.component, self.frame.scene());
            self.refresh();
        }
        true
    }

    pub fn back(&mut self) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let Some(action) = self
            .input
            .stack_back(self.frame.scene(), self.frame.layout())
        else {
            return false;
        };
        let moved = self
            .component
            .control_at(self.frame.scene(), &action.path, action.action);
        self.refresh();
        moved
    }

    pub fn menus(&self) -> Vec<MenuPanel<'_>> {
        self.input
            .menu_panels(self.frame.scene(), self.frame.layout())
    }

    pub fn context_menu(&mut self, id: &str) -> bool {
        let path = self.path(id);
        self.move_to(&path);
        self.input
            .open_context_menu(self.frame.scene(), self.frame.layout(), false)
    }

    pub fn keyboard_context_menu(&mut self) -> bool {
        self.input
            .open_context_menu(self.frame.scene(), self.frame.layout(), true)
    }

    pub fn menu_key(&mut self, key: MenuKey) {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        if let Some(action) = self
            .input
            .menu_key(self.frame.scene(), self.frame.layout(), key)
        {
            self.apply_menu_action(action);
        }
        self.refresh();
    }

    pub fn menu_shortcut(&mut self, key: MenuShortcut) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let Some(action) = self
            .input
            .menu_shortcut(self.frame.scene(), self.frame.layout(), key)
        else {
            return false;
        };
        self.input
            .close_menu(self.frame.scene(), self.frame.layout());
        self.apply_menu_action(action);
        self.refresh();
        true
    }

    #[track_caller]
    pub fn click_menu_row(&mut self, label: &str) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let rect = {
            let panels = self.menus();
            let panel = panels
                .last()
                .unwrap_or_else(|| panic!("menu is closed while locating {label:?}"));
            let slot = panel
                .rows
                .iter()
                .position(|row| row.label == label)
                .unwrap_or_else(|| panic!("no visible menu row has label {label:?}"));
            panel.row_bounds(slot)
        };
        self.input.pointer_move(
            self.frame.scene(),
            self.frame.layout(),
            Point {
                x: rect.x + rect.width * 0.5,
                y: rect.y + rect.height * 0.5,
            },
        );
        assert!(
            self.input
                .menu_press(self.frame.scene(), self.frame.layout())
        );
        self.release_menu()
    }

    fn release_menu(&mut self) -> bool {
        let activated = self
            .input
            .menu_release(self.frame.scene(), self.frame.layout())
            .is_some_and(|action| {
                self.apply_menu_action(action);
                true
            });
        self.refresh();
        activated
    }

    fn apply_menu_action(&mut self, input: xrack_layout::ControlInput) {
        match input.action {
            ControlAction::TextCommand(command @ TextCommand::SelectAll) => {
                self.input.apply_text_selection(self.frame.scene(), command);
            }
            ControlAction::TextCommand(command @ (TextCommand::Undo | TextCommand::Redo)) => {
                assert!(self.input.replay_text_edit(
                    &mut self.component,
                    self.frame.scene(),
                    command == TextCommand::Redo
                ));
            }
            action => assert!(
                self.component
                    .control_at(self.frame.scene(), &input.path, action)
            ),
        }
    }

    pub fn choice_key(&mut self, key: ChoiceKey) {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        assert!(self.input.choice_open(), "choice popup is closed");
        if let Some(action) = self
            .input
            .choice_key(self.frame.scene(), self.frame.layout(), key)
        {
            self.apply_choice(action);
        }
        self.refresh();
    }

    fn apply_choice(&mut self, input: xrack_layout::ControlInput) {
        let scene = self.frame.scene();
        if let ControlAction::Select(index) = input.action
            && scene
                .at_path(&input.path)
                .is_some_and(|node| node.kind == ItemKind::SearchField)
        {
            self.input
                .select_search_suggestion(&mut self.component, scene, index, self.now);
        } else {
            // Accepting an unchanged value can legitimately report no change.
            self.component.control_at(scene, &input.path, input.action);
        }
    }

    /// Dismiss only the topmost interaction, just like a single Escape key.
    pub fn try_escape(&mut self) -> bool {
        self.input.cancel_shortcut_sequence();
        self.input.reset_list_typeahead();
        if self
            .input
            .cancel_text_composition_in(self.frame.scene(), None)
            || self.input.dismiss_tooltip()
        {
            self.refresh();
            return true;
        }
        if self.input.menu_open() {
            self.menu_key(MenuKey::Escape);
            return true;
        }
        if self.input.choice_open() {
            self.choice_key(ChoiceKey::Escape);
            return true;
        }
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        if self.input.cancel_table_edit() || self.input.dismiss_combo_completion(self.frame.scene())
        {
            self.refresh();
            return true;
        }
        let scene = self.frame.scene();
        let layout = self.frame.layout();
        let Some(action) = self
            .input
            .dismiss_focused_swipe(scene, layout)
            .or_else(|| self.input.dialog_escape(scene, layout))
        else {
            return false;
        };
        let changed = self
            .component
            .control_at(scene, &action.path, action.action);
        self.refresh();
        changed
    }

    /// Require one interaction to handle Escape. Use `try_escape` to test rejection.
    #[track_caller]
    pub fn escape(&mut self) {
        assert!(self.try_escape(), "no active interaction handled Escape");
    }

    /// Replace all text in the focused editor through the normal edit pipeline.
    #[track_caller]
    pub fn fill_focused(&mut self, text: &str) {
        assert!(
            self.edit_focused(EditAction::ReplaceAll(text)),
            "focused control {:?} did not accept text input",
            self.focused()
        );
    }

    /// Start an IME session in the focused built-in or custom editor.
    pub fn begin_composition(&mut self, id: u64) -> bool {
        let started = self.input.begin_text_composition(self.frame.scene(), id);
        self.refresh();
        started && self.input.text_composition_active()
    }

    /// Replace the marked text without committing it to the bound value.
    pub fn update_composition(&mut self, id: u64, text: &str) -> bool {
        let updated = self
            .input
            .update_text_composition(self.frame.scene(), id, text.to_owned());
        self.refresh();
        updated
    }

    /// Commit one IME edit, or cancel it with an empty string. Stale sessions do nothing.
    pub fn finish_composition(&mut self, id: u64, text: &str) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let (ended, insert) = self
            .input
            .resolve_text_composition(self.frame.scene(), id, text);
        if insert {
            self.input.edit_text(
                &mut self.component,
                self.frame.scene(),
                EditAction::Insert(text),
                EditSource::Ime,
                self.now,
            );
        }
        self.refresh();
        ended
    }

    /// Send an edit to the focused control or active table cell editor.
    pub fn edit_focused(&mut self, action: EditAction<'_>) -> bool {
        self.edit_focused_from(action, EditSource::Atomic)
    }

    fn edit_focused_from(&mut self, action: EditAction<'_>, source: EditSource) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let changed = self.input.edit_text(
            &mut self.component,
            self.frame.scene(),
            action,
            source,
            self.now,
        );
        self.refresh();
        changed
    }
}

fn find_path(
    node: &Node,
    mut path: Vec<usize>,
    description: String,
    matches: impl Fn(&Node) -> bool,
) -> Result<Vec<usize>, TargetError> {
    fn visit(
        node: &Node,
        path: &mut Vec<usize>,
        matches: &impl Fn(&Node) -> bool,
        found: &mut Option<Vec<usize>>,
    ) -> bool {
        if matches(node) && found.replace(path.clone()).is_some() {
            return false;
        }
        for (index, child) in node.materialized_children() {
            path.push(index);
            if !visit(child, path, matches, found) {
                return false;
            }
            path.pop();
        }
        true
    }

    let mut found = None;
    if !visit(node, &mut path, &matches, &mut found) {
        return Err(TargetError::Ambiguous(description));
    }
    found.ok_or(TargetError::Missing(description))
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::SceneDelegateCommit;

    #[derive(Default)]
    struct Probe {
        dirty: Rc<Cell<bool>>,
        delivered: Rc<Cell<usize>>,
        count: usize,
    }
    impl Component for Probe {
        fn render(&self) -> Node {
            self.dirty.set(false);
            let mut root = Node::new(ItemKind::Window, None);
            for expected in self.delivered.get()..self.count.min(self.delivered.get() + 2) {
                let dirty = self.dirty.clone();
                let delivered = self.delivered.clone();
                root.push_scene_delegate_commit(SceneDelegateCommit::delivery(move || {
                    if delivered.get() != expected {
                        return false;
                    }
                    delivered.set(expected + 1);
                    dirty.set(true);
                    true
                }));
            }
            root
        }
        fn scene_dirty(&self) -> bool {
            self.dirty.get()
        }
        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    #[test]
    fn dirty_callback_resumes_delivery_on_the_reprepared_scene() {
        let mut driver = UiDriver::headless(
            Probe {
                count: 2,
                ..Default::default()
            },
            Size::new(50., 50.),
        );
        assert_eq!(driver.component().delivered.get(), 2);
        driver.update(|probe| probe.count = 4);
        assert_eq!(driver.component().delivered.get(), 4);
        assert!(!driver.component().scene_dirty());
        assert!(!driver.finish_loader_frame());
    }

    #[test]
    fn a_dirty_layout_without_a_dispatch_does_not_schedule_loader_frames() {
        struct UnstableLayout;
        impl Component for UnstableLayout {
            fn render(&self) -> Node {
                Node::new(ItemKind::Window, None)
            }
            fn scene_dirty(&self) -> bool {
                true
            }
            fn dispatch(&mut self, _: &str, _: &str) -> bool {
                false
            }
        }

        let mut driver = UiDriver::headless(UnstableLayout, Size::new(50., 50.));
        assert!(!driver.has_pending_commit());
        assert!(!driver.finish_loader_frame());
    }

    #[test]
    fn a_long_chain_yields_and_resumes_without_dropping_or_replaying_commits() {
        let mut driver = UiDriver::headless(
            Probe {
                count: 20,
                ..Default::default()
            },
            Size::new(50., 50.),
        );
        assert!(driver.has_pending_commit());
        assert_eq!(driver.component().delivered.get(), 8);
        assert!(driver.finish_loader_frame());
        assert_eq!(driver.component().delivered.get(), 16);
        assert!(driver.finish_loader_frame());
        assert_eq!(driver.component().delivered.get(), 20);
        assert!(!driver.has_pending_commit());
        assert!(!driver.finish_loader_frame());
    }
}
