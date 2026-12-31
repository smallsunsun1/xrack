//! Build exactly one graph using the renderer's setup pool. Only the
//! retained executor crosses the handoff. Submission stays with its owner.
use super::*;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
    time::Instant,
};

enum Status {
    Waiting(Option<Waker>),
    Complete(Box<Result<OverlapArena, String>>, u64),
    Taken,
}

/// A cancellable preparation request. Dropping the handle discards the
/// result even if an in-progress driver compilation has to run to completion.
pub struct GraphSetup(Arc<Mutex<Status>>);

impl GraphSetup {
    fn receive(&mut self, waker: Option<&Waker>) -> Poll<Result<OverlapArena, String>> {
        let Ok(mut state) = self.0.lock() else {
            return Poll::Ready(Err("graph setup lock failed".into()));
        };
        if let Status::Waiting(pending) = &mut *state {
            if let Some(waker) = waker
                && pending.as_ref().is_none_or(|old| !old.will_wake(waker))
            {
                *pending = Some(waker.clone());
            }
            return Poll::Pending;
        }
        let status = std::mem::replace(&mut *state, Status::Taken);
        drop(state);
        match status {
            Status::Complete(result, elapsed) => {
                event(
                    || serde_json::json!({"type":"graph_setup","cpu_ns":elapsed,"success":result.is_ok()}),
                );
                Poll::Ready(*result)
            }
            _ => Poll::Ready(Err("graph setup result already consumed".into())),
        }
    }
    /// Consume a ready result without blocking the presentation thread.
    pub fn try_take(&mut self) -> Result<Option<OverlapArena>, String> {
        match self.receive(None) {
            Poll::Pending => Ok(None),
            Poll::Ready(result) => result.map(Some),
        }
    }
}

impl Future for GraphSetup {
    type Output = Result<OverlapArena, String>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.receive(Some(cx.waker()))
    }
}

impl crate::Renderer {
    /// Begin setup immediately. Await this handle or use try_take, then
    /// supply imports on the caller's thread before submitting.
    pub fn prepare_graph_async(
        &self,
        graph: FrameGraph,
        budget: GraphBudget,
    ) -> Result<GraphSetup, String> {
        let pool = workers::pool().ok_or("no RDG worker available")?;
        let handle = GraphSetup(Arc::new(Mutex::new(Status::Waiting(None))));
        let target = Arc::downgrade(&handle.0);
        let lane = self.compute.clone();
        pool.spawn_fifo(move || {
            if target.strong_count() == 0 {
                return;
            }
            let start = Instant::now();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                OverlapArena::compile(&lane, &graph, budget, None)
            }))
            .unwrap_or_else(|_| Err("graph preparation worker panicked".into()));
            let elapsed = start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
            let Some(target) = target.upgrade() else {
                return;
            };
            let Ok(mut state) = target.lock() else { return };
            let prior = std::mem::replace(&mut *state, Status::Complete(Box::new(result), elapsed));
            drop(state);
            if let Status::Waiting(Some(waker)) = prior {
                waker.wake();
            }
        });
        Ok(handle)
    }
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_background_setup_keeps_graph_ownership_and_reports_budget_errors() -> Result<(), String> {
    let r = super::tests::renderer()?;
    if workers::pool().is_none() {
        return Ok(());
    }
    let mut g = FrameGraph::default();
    let src = g.resource("source", Kind::Buffer { bytes: 128 }, false);
    g.upload_buffer("write", src, 0, vec![13; 128])?;
    g.read_buffer("download", src, 0..128)?;
    let old = r.prepare_graph_async(g.clone(), GraphBudget::default())?;
    drop(old);
    // Submit a distinct replacement while the canceled work may still
    // be compiling. Only the new transfer is allowed to reach the queue.
    let mut g = FrameGraph::default();
    let src = g.resource("replacement", Kind::Buffer { bytes: 128 }, false);
    g.upload_buffer("write", src, 0, vec![29; 128])?;
    let read = g.read_buffer("download", src, 0..128)?;
    let request = r.prepare_graph_async(g.clone(), GraphBudget::default())?;
    let rejected = r.prepare_graph_async(
        g.clone(),
        GraphBudget {
            total: Some(127),
            ..Default::default()
        },
    )?;
    let mut exec = pollster::block_on(request)?;
    assert!(pollster::block_on(rejected).is_err());
    exec.submit_managed(QueuePolicy::Serial)?;
    let results = exec.take_readback().ok_or("missing download")?.wait()?;
    assert_eq!(results[&read], vec![29; 128]);
    let mut request = r.prepare_graph_async(g, GraphBudget::default())?;
    let exec = match request.try_take()? {
        Some(exec) => exec,
        None => pollster::block_on(&mut request)?,
    };
    assert!(request.try_take().is_err());
    assert!(exec.submitted_timing().is_none());
    Ok(())
}
