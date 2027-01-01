//! Settle one UI update without advancing the host clock or deferred loads.
//! Each retry starts with a fresh scene and geometry pair.
use crate::WindowSession;
use xrack_runtime::{Component, Node};

/// The clock, fonts, native editor, and window commands belong to the host.
/// The driver owns the order and retry budget of a synchronous frame.
#[doc(hidden)]
pub trait FrameHost {
    type Ui: Component;
    fn refresh_frame(&mut self);
    /// A scroll or keyboard correction can change layout before observers run.
    fn adjust_frame(&mut self) -> bool {
        false
    }
    fn observe_frame(&mut self) {}
    fn delivery(&mut self) -> (&mut WindowSession, &mut Self::Ui, &Node);
    /// Return true if commands changed geometry or require a fresh snapshot.
    fn after_delivery(&mut self, _first: bool) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct FrameOutcome {
    pub passes: usize,
    pub settled: bool,
    pub pending_events: bool,
}

pub struct FrameDriver;

impl FrameDriver {
    pub const MAX_PASSES: usize = 8;

    /// The first frame has already been prepared. Deliver lifecycle events
    /// only for a clean scene. A dirty observer may request another pass,
    /// but it must not manufacture a pending loader notification.
    pub fn settle(host: &mut impl FrameHost) -> FrameOutcome {
        for pass in 0..Self::MAX_PASSES {
            if pass > 0 {
                host.refresh_frame();
            }
            if host.adjust_frame() {
                host.refresh_frame();
            }
            host.observe_frame();
            let (session, component, scene) = host.delivery();
            let delivered = session.dispatch_component_events(component, scene);
            let changed = host.after_delivery(pass == 0);
            let (_, component, _) = host.delivery();
            if delivered && !changed && !component.scene_dirty() {
                return FrameOutcome {
                    passes: pass + 1,
                    settled: true,
                    pending_events: false,
                };
            }
        }
        // Keep paint and hit testing in sync with the last mutation. Do
        // not deliver more callbacks until a new host update starts.
        host.refresh_frame();
        let (session, _, _) = host.delivery();
        FrameOutcome {
            passes: Self::MAX_PASSES,
            settled: false,
            pending_events: session.has_pending_commit(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use xrack_runtime::ItemKind;

    #[derive(Default)]
    struct View(Cell<bool>);
    impl Component for View {
        fn render(&self) -> Node {
            Node::new(ItemKind::Window, None)
        }
        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
        fn scene_dirty(&self) -> bool {
            self.0.get()
        }
    }
    struct Host {
        session: WindowSession,
        component: View,
        scene: Node,
        trace: Vec<&'static str>,
        unstable: bool,
    }
    impl Host {
        fn new(unstable: bool) -> Self {
            let component = View::default();
            Self {
                session: WindowSession::default(),
                scene: component.render(),
                component,
                trace: vec![],
                unstable,
            }
        }
    }
    impl FrameHost for Host {
        type Ui = View;
        fn refresh_frame(&mut self) {
            self.trace.push("prepare");
            self.component.0.set(false);
            self.scene = self.component.render();
        }
        fn adjust_frame(&mut self) -> bool {
            let first = self.trace.is_empty();
            self.trace.push("adjust");
            first
        }
        fn observe_frame(&mut self) {
            self.trace.push("observe");
        }
        fn delivery(&mut self) -> (&mut WindowSession, &mut View, &Node) {
            (&mut self.session, &mut self.component, &self.scene)
        }
        fn after_delivery(&mut self, first: bool) -> bool {
            self.trace.push(if first { "once" } else { "retry" });
            self.component.0.set(self.unstable || first);
            false
        }
    }
    #[test]
    fn layout_corrections_precede_observers_and_input_is_delivered_once() {
        let mut host = Host::new(false);
        assert_eq!(
            FrameDriver::settle(&mut host),
            FrameOutcome {
                passes: 2,
                settled: true,
                pending_events: false
            }
        );
        assert_eq!(
            host.trace,
            [
                "adjust", "prepare", "observe", "once", "prepare", "adjust", "observe", "retry"
            ]
        );
    }
    #[test]
    fn exhausted_layout_feedback_publishes_without_spurious_pending_events() {
        let mut host = Host::new(true);
        let result = FrameDriver::settle(&mut host);
        assert_eq!(result.passes, FrameDriver::MAX_PASSES);
        assert!(!result.settled && !result.pending_events);
        assert!(!host.component.scene_dirty());
        assert_eq!(host.trace.last(), Some(&"prepare"));
    }
}
