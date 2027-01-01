//! Common viewport configuration for the native and offscreen comparisons.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use tracing_subscriber::{filter::filter_fn, prelude::*};
use xrack_runtime::{Component, InputRoute, ItemKind, Node, TimerQueue, Value, WindowStatus};

pub fn city_step_millis(scene: &Node) -> Result<u64, &'static str> {
    let registrations = scene.timers();
    if registrations.len() != 1 {
        return Err("expected one active city replay timer");
    }
    let now = Instant::now();
    let mut queue = TimerQueue::default();
    queue.sync(now, &registrations);
    queue
        .deadline()
        .and_then(|deadline| u64::try_from(deadline.duration_since(now).as_millis()).ok())
        .filter(|period| *period > 0)
        .ok_or("missing city replay interval")
}

pub fn scene_viewport<'a>(scene: &'a Node, id: &str) -> Option<&'a Node> {
    if scene.element_id() == Some(id) && scene.kind == ItemKind::SceneView3D {
        Some(scene)
    } else {
        scene
            .children
            .iter()
            .find_map(|child| scene_viewport(child, id))
    }
}

pub fn viewport_mut<'a>(scene: &'a mut Node, id: &str) -> Option<&'a mut Node> {
    if scene.element_id() == Some(id) && scene.kind == ItemKind::SceneView3D {
        return Some(scene);
    }
    // Searching mutably would detach every visited sibling's scene snapshot,
    // even though the lighting override only updates the selected viewport.
    let index = scene
        .children
        .iter()
        .position(|child| scene_viewport(child, id).is_some())?;
    viewport_mut(&mut scene.children_mut()[index], id)
}

pub fn configure_common_lighting(view: &mut Node) {
    // Match the camera projection and GLBs. Use a common lighting profile so
    // renderer-specific fog and shadow filtering do not skew this comparison.
    for name in [
        "shadows",
        "environment",
        "environment-intensity",
        "environment-yaw",
        "scene-tone-map",
        "ambient-color",
        "fog-density",
        "fog-near",
        "fog-far",
    ] {
        view.remove_input(name);
    }
    view.write_input("shadows", false);
    view.write_input("ambient-intensity", 0.0);
    view.write_input("render-mode", "offscreen".to_owned());
}

pub fn initialize_presentation_trace(
    enabled: bool,
) -> Result<xrack_platform_winit::FrameProfileOptions, String> {
    if enabled {
        tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(std::io::stderr)
                    .with_ansi(false)
                    .without_time()
                    .with_filter(filter_fn(|event| {
                        event.target() == xrack_runtime::ui_trace::TARGET
                    })),
            )
            .try_init()
            .map_err(|error| error.to_string())?;
    }
    let presentation = if enabled {
        xrack_platform_winit::PresentationProfile::Presented
    } else {
        xrack_platform_winit::PresentationProfile::Disabled
    };
    Ok(xrack_platform_winit::FrameProfileOptions {
        presentation,
        ..Default::default()
    })
}

/// Use the same viewport lighting as the exported Qt replay while keeping
/// the component and its real window timer on the normal path.
pub struct MatchedCityReplay<C> {
    app: C,
    read_tick: fn(&C) -> Option<i64>,
    scenes: RefCell<Option<(Rc<Node>, Rc<Node>)>>,
    last_tick: Cell<Option<i64>>,
}

impl<C> MatchedCityReplay<C> {
    pub fn new(app: C, read_tick: fn(&C) -> Option<i64>) -> Self {
        Self {
            app,
            read_tick,
            scenes: RefCell::new(None),
            last_tick: Cell::new(None),
        }
    }
}

impl<C: Component> Component for MatchedCityReplay<C> {
    xrack_runtime::component_capabilities!(WindowController);

    fn render(&self) -> Node {
        self.render_shared().as_ref().clone()
    }

    fn render_shared(&self) -> Rc<Node> {
        let source = self.app.render_shared();
        let mut scenes = self.scenes.borrow_mut();
        if let Some((previous, prepared)) = &*scenes
            && Rc::ptr_eq(previous, &source)
        {
            return prepared.clone();
        }
        let mut prepared = source.as_ref().clone();
        if let Some(viewport) = viewport_mut(&mut prepared, "viewport") {
            configure_common_lighting(viewport);
        }
        if let Some(tick) = (self.read_tick)(&self.app)
            && self.last_tick.replace(Some(tick)) != Some(tick)
        {
            eprintln!("pilot_tick={tick}");
        }
        let prepared = Rc::new(prepared);
        *scenes = Some((source, prepared.clone()));
        prepared
    }

    fn scene_dirty(&self) -> bool {
        self.app.scene_dirty()
    }

    fn dispatch(&mut self, id: &str, event: &str) -> bool {
        self.app.dispatch(id, event)
    }

    fn route_input(&mut self, scene: &Node, path: &[usize], input: InputRoute<'_>) -> bool {
        self.app.route_input(scene, path, input)
    }
}
impl<C: Component> ::xrack_runtime::capabilities::WindowController for MatchedCityReplay<C> {
    fn publish_window_status(&self, status: WindowStatus) {
        self.app.publish_window_status(status);
    }
}
