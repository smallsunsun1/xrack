//! Ordered UI updates. Mutations run immediately. Only publication of the
//! prepared scene is deferred, and only until the next geometry dependency.
use super::{Component, Node, Point, TextMeasurer, UiDriver};

/// Scoped by [UiDriver::batch]. Use [UiBatch::read] to observe the new frame
/// before computing another edit. No callbacks are replayed on commit.
pub struct UiBatch<'a, C, T> {
    driver: &'a mut UiDriver<C, T>,
    pending: bool,
}

impl<C: Component, T: TextMeasurer> UiDriver<C, T> {
    /// Coalesce independent edits. Reads and hit tests commit preceding work.
    /// The last write is published before this method returns, including
    /// when the closure returns a Result::Err. This is not a rollback API.
    pub fn batch<R>(&mut self, edit: impl FnOnce(&mut UiBatch<'_, C, T>) -> R) -> R {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let mut batch = UiBatch {
            driver: self,
            pending: false,
        };
        let result = edit(&mut batch);
        batch.flush();
        result
    }

    /// Update one component and publish its frame synchronously.
    pub fn update(&mut self, update: impl FnOnce(&mut C)) {
        self.batch(|batch| batch.update(update));
    }
}

impl<C: Component, T: TextMeasurer> UiBatch<'_, C, T> {
    /// Writes run in order, so subsequent writes see the new model values.
    pub fn update<R>(&mut self, edit: impl FnOnce(&mut C) -> R) -> R {
        self.pending = true;
        edit(&mut self.driver.component)
    }

    pub fn flush(&mut self) {
        if std::mem::take(&mut self.pending) {
            self.driver.refresh();
        }
    }

    /// A read barrier for the scene, layout, hit testing and focus state.
    pub fn read(&mut self) -> &UiDriver<C, T> {
        self.flush();
        self.driver
    }

    pub fn node(&mut self, id: &str) -> &Node {
        self.read().node(id)
    }

    /// Resolve the target against current geometry. A subsequent independent
    /// model write can share the scroll's refresh.
    pub fn scroll(&mut self, id: &str, delta: Point) -> bool {
        self.flush();
        let point = self.driver.point_at(&self.driver.path(id));
        self.pending = self.driver.apply_scroll(point, delta);
        self.pending
    }
}
