//! Independently reusable runs of local paint commands. There is no part
//! table on an ordinary scene node or on a drawing that never opts in.
#[cfg(test)]
mod tests;
use super::{CustomItemDrawing, CustomItemRect, PaintNode, PaintNodeContext};
use std::{any::Any, cell::OnceCell, marker::PhantomData, rc::Rc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintPartStats {
    pub recorded: usize,
    pub reused: usize,
    pub removed: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PaintPartError {
    #[error("a local paint key was used twice in one recording")]
    Duplicate,
    #[error("a paint part must contain ordinary drawing commands")]
    Nested,
}

#[derive(PartialEq, Clone, Copy)]
struct Environment {
    bounds: CustomItemRect,
    scale: f32,
    enabled: bool,
}

trait Recorded {
    fn key(&self) -> &dyn Any;
    fn matches(&self, env: Environment, inputs: &dyn Any) -> bool;
    fn node(&self) -> &PaintNode;
    fn prepared(&self) -> &OnceCell<Box<dyn Any>>;
}

struct Run<K, T> {
    key: K,
    inputs: T,
    env: Environment,
    node: PaintNode,
    prepared: OnceCell<Box<dyn Any>>,
}

impl<K: 'static, T: PartialEq + 'static> Recorded for Run<K, T> {
    fn key(&self) -> &dyn Any {
        &self.key
    }
    fn matches(&self, env: Environment, inputs: &dyn Any) -> bool {
        self.env == env && inputs.downcast_ref::<T>() == Some(&self.inputs)
    }
    fn node(&self) -> &PaintNode {
        &self.node
    }
    fn prepared(&self) -> &OnceCell<Box<dyn Any>> {
        &self.prepared
    }
}

/// One immutable run owned by the mount. The type of the key is part of
/// its identity. The order of the enclosing list is the current paint order.
#[doc(hidden)]
#[derive(Clone)]
pub struct PaintPart(Rc<dyn Recorded>);

impl PaintPart {
    fn has_key<K: Eq + 'static>(&self, key: &K) -> bool {
        self.0.key().downcast_ref::<K>() == Some(key)
    }
    pub fn commands(&self) -> &PaintNode {
        self.0.node()
    }
    /// Like PaintGeometry::prepared, this holds only device-independent
    /// CPU data. A different representation falls back to normal replay.
    pub fn prepared<T: 'static>(&self, build: impl FnOnce() -> T) -> Option<&T> {
        self.0
            .prepared()
            .get_or_init(|| Box::new(build()))
            .downcast_ref()
    }
    pub fn cached<T: 'static>(&self) -> Option<&T> {
        self.0.prepared().get()?.downcast_ref()
    }
    pub fn same_content(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A frame can keep this cheap, device-independent snapshot as a baseline
/// even when the mount has started recording a new revision.
#[doc(hidden)]
#[derive(Clone)]
pub struct PaintPartList {
    parts: Rc<[PaintPart]>,
    stats: PaintPartStats,
}

impl PaintPartList {
    pub fn parts(&self) -> &[PaintPart] {
        &self.parts
    }
    pub fn stats(&self) -> PaintPartStats {
        self.stats
    }
    pub fn same_content(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.parts, &other.parts)
            || self.parts.len() == other.parts.len()
                && self
                    .parts
                    .iter()
                    .zip(other.parts.iter())
                    .all(|(a, b)| a.same_content(b))
    }
}

/// Record a small number of independently changing command runs. Dropping
/// the recorder without finishing leaves the previous drawings intact.
#[must_use = "finish the recording after visiting all visible parts"]
pub struct PaintParts<'a, K> {
    target: &'a mut PaintNode,
    next: Vec<PaintPart>,
    env: Environment,
    error: Option<PaintPartError>,
    replaced: usize,
    reused: usize,
    marker: PhantomData<K>,
}

impl PaintNodeContext<'_> {
    /// Bounds, enabled state and display scale are tracked automatically.
    /// The caller supplies every other dependency of each drawing closure.
    pub fn parts<'a, K: Eq + 'static>(self, node: &'a mut PaintNode) -> PaintParts<'a, K> {
        node.begin_parts(self.bounds, self.scale, self.enabled)
    }
}

impl PaintNode {
    #[doc(hidden)]
    pub fn retained_parts(&self) -> Option<&PaintPartList> {
        match self.drawings() {
            [CustomItemDrawing::Parts(parts)] => Some(parts),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn begin_parts<K: Eq + 'static>(
        &mut self,
        bounds: CustomItemRect,
        scale: f32,
        enabled: bool,
    ) -> PaintParts<'_, K> {
        let size = self.retained_parts().map_or(3, |p| p.parts.len());
        // A complete recording explicitly commits below. A failed or skipped
        // recording must not turn the skipped suffix into a deletion.
        self.retry = true;
        PaintParts {
            target: self,
            next: Vec::with_capacity(size),
            env: Environment {
                bounds,
                scale,
                enabled,
            },
            error: None,
            replaced: 0,
            reused: 0,
            marker: PhantomData,
        }
    }

    #[doc(hidden)]
    pub fn needs_recording(&self) -> bool {
        self.retry
    }
}

impl<K: Eq + 'static> PaintParts<'_, K> {
    /// Returns true if the input changed and the closure ran. Prefer an
    /// enum key per series or overlay, not a key per point in the series.
    pub fn retain_part<T: PartialEq + 'static>(
        &mut self,
        key: K,
        inputs: T,
        draw: impl FnOnce(&mut PaintNode),
    ) -> bool {
        if self.error.is_some() {
            return false;
        }
        if self.next.iter().any(|p| p.has_key(&key)) {
            self.error = Some(PaintPartError::Duplicate);
            return false;
        }
        let old = self
            .target
            .retained_parts()
            .and_then(|p| p.parts().iter().find(|p| p.has_key(&key)));
        if let Some(previous) = old {
            if previous.0.matches(self.env, &inputs) {
                self.next.push(previous.clone());
                self.reused += 1;
                return false;
            }
            self.replaced += 1;
        }
        let mut node = PaintNode::default();
        // Reserve only for a replaced run. Growing summaries bind the
        // estimate so a former peak never dictates every later allocation.
        if let Some(previous) = old {
            node.drawings
                .reserve_exact(previous.commands().len().min(4096));
        }
        draw(&mut node);
        if node.retry
            || node
                .drawings()
                .iter()
                .any(|d| matches!(d, CustomItemDrawing::Parts(_)))
        {
            self.error = Some(PaintPartError::Nested);
            return false;
        }
        self.next.push(PaintPart(Rc::new(Run {
            key,
            inputs,
            env: self.env,
            node,
            prepared: OnceCell::new(),
        })));
        true
    }

    /// Publish in this recording's order. Omitted keys now disappear.
    pub fn finish(self) -> Result<PaintPartStats, PaintPartError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let old = self.target.retained_parts();
        let previous = old.map_or(&[][..], PaintPartList::parts);
        let reused = self.reused;
        let stats = PaintPartStats {
            recorded: self.next.len() - reused,
            reused,
            removed: previous.len() - reused - self.replaced,
        };
        let ordered = if let Some(old) = old
            && previous.len() == self.next.len()
            && previous
                .iter()
                .zip(&self.next)
                .all(|(a, b)| a.same_content(b))
        {
            old.parts.clone()
        } else {
            self.next.into()
        };
        self.target.clear();
        self.target.push(CustomItemDrawing::Parts(PaintPartList {
            parts: ordered,
            stats,
        }));
        self.target.retry = false;
        Ok(stats)
    }
}
