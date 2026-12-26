//! Source-linked activations and their relationships to submitted UI frames.
use crate::{Node, RowKey, frame_profile::micros, ui_trace};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::VecDeque,
    io::{self, Write},
    rc::{Rc, Weak},
    sync::{Arc, Mutex},
};
use web_time::Instant;

const MAX_PENDING: usize = 64;
const MAX_LINKS: usize = 1024;
const MAX_TIMINGS: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceLocation {
    pub file: Cow<'static, str>,
    pub line: usize,
    pub column: usize,
}

thread_local! {
    static STATEMENT: std::cell::Cell<Option<&'static SourceLocation>> = const { std::cell::Cell::new(None) };
}

/// Source for a native panic hook or Rust debugger during a generated
/// handler. Release components omit the statement probes.
pub fn current_statement() -> Option<&'static SourceLocation> {
    STATEMENT.get()
}

#[doc(hidden)]
#[must_use]
pub struct StatementGuard(
    Option<&'static SourceLocation>,
    std::marker::PhantomData<Rc<()>>,
);
impl Drop for StatementGuard {
    fn drop(&mut self) {
        STATEMENT.set(self.0);
    }
}

/// A stable native breakpoint for debug/test builds. Nested callbacks
/// restore their callers, including on early return and panic unwind.
#[doc(hidden)]
#[inline(never)]
pub fn enter_statement(location: &'static SourceLocation) -> StatementGuard {
    let guard = StatementGuard(STATEMENT.replace(Some(location)), std::marker::PhantomData);
    crate::update_profile::statement(location);
    guard
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionSource {
    pub component: Cow<'static, str>,
    pub element: SourceLocation,
    pub handler: Option<SourceLocation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionSourceRef {
    Compiled(&'static ActionSource),
    Loaded(Rc<ActionSource>),
}

impl ActionSourceRef {
    pub fn source(&self) -> &ActionSource {
        match self {
            Self::Compiled(source) => source,
            Self::Loaded(source) => source,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Mouse,
    Touch,
    Keyboard,
    Accessibility,
    Repeat,
}

impl Origin {
    fn label(self) -> &'static str {
        match self {
            Self::Mouse => "mouse",
            Self::Touch => "touch",
            Self::Keyboard => "keyboard",
            Self::Accessibility => "accessibility",
            Self::Repeat => "repeat",
        }
    }
}

/// Timestamp carried from the native input event to the callback dispatch.
pub struct Activation {
    pub origin: Origin,
    pub input_at: Option<Instant>,
}

impl From<Origin> for Activation {
    fn from(origin: Origin) -> Self {
        Self {
            origin,
            input_at: None,
        }
    }
}

#[derive(Clone, Copy)]
pub enum TimingKind {
    Background,
    UiWrite,
}

impl TimingKind {
    fn label(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::UiWrite => "write",
        }
    }
}

#[derive(Default)]
struct Timeline(Mutex<VecDeque<TimingEvent>>);

struct TimingEvent {
    action: Option<u64>,
    frame: Option<u64>,
    kind: &'static str,
    name: &'static str,
    start_us: u64,
    end_us: u64,
}

impl Timeline {
    fn push(&self, event: TimingEvent) {
        let mut events = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if events.len() == MAX_TIMINGS {
            events.pop_front();
        }
        events.push_back(event);
    }
}

/// A timing handle for work caused by an activation, including work on a worker thread.
#[derive(Clone)]
pub struct ActionTiming {
    timeline: std::sync::Weak<Timeline>,
    epoch: Instant,
    action: u64,
}

impl ActionTiming {
    pub fn measure(&self, kind: TimingKind, name: &'static str) -> TimingSpan {
        TimingSpan {
            timing: self.clone(),
            kind,
            name,
            started: Instant::now(),
        }
    }
}

#[must_use = "keep the span until the operation finishes"]
pub struct TimingSpan {
    timing: ActionTiming,
    kind: TimingKind,
    name: &'static str,
    started: Instant,
}

impl Drop for TimingSpan {
    fn drop(&mut self) {
        if let Some(timeline) = self.timing.timeline.upgrade() {
            timeline.push(TimingEvent {
                action: Some(self.timing.action),
                frame: None,
                kind: self.kind.label(),
                name: self.name,
                start_us: micros(self.started.duration_since(self.timing.epoch)),
                end_us: micros(self.timing.epoch.elapsed()),
            });
        }
    }
}

/// A Send handle for a platform callback announcing a drawable's actual presentation.
#[doc(hidden)]
pub struct PresentedFrameTiming {
    timeline: std::sync::Weak<Timeline>,
    epoch: Instant,
    frame: u64,
}

impl PresentedFrameTiming {
    pub fn time_at(&self, instant: Instant) -> u64 {
        micros(instant.duration_since(self.epoch))
    }

    pub fn record(&self, at_us: u64) {
        if let Some(timeline) = self.timeline.upgrade() {
            timeline.push(TimingEvent {
                action: None,
                frame: Some(self.frame),
                kind: "presented",
                name: "Metal drawable",
                start_us: at_us,
                end_us: at_us,
            });
        }
    }
}

#[derive(Clone)]
pub struct Recorder(Rc<Recording>);

struct Recording {
    window: u64,
    started: Instant,
    state: RefCell<State>,
    timeline: Arc<Timeline>,
}

#[derive(Default)]
struct State {
    next_id: u64,
    pending: Vec<(Action, Phase)>,
    links: VecDeque<Link>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Activation {
        at: u64,
        duration: u64,
        input_at: Option<u64>,
    },
    Result {
        at: u64,
    },
}

struct Link {
    frame: u64,
    action: Action,
    phase: Phase,
}

#[derive(Clone)]
struct Action {
    id: u64,
    origin: Origin,
    generation: u64,
    source: Option<ActionSourceRef>,
    element_id: String,
    kind: &'static str,
    mounted_item: Option<u64>,
    row: Option<RowKey>,
}

#[derive(Clone)]
pub struct ActionContext {
    recording: Weak<Recording>,
    action: Rc<Action>,
}

thread_local! {
    static CURRENT: RefCell<Option<ActionContext>> = const { RefCell::new(None) };
}

pub fn current() -> Option<ActionContext> {
    CURRENT.with(|current| current.borrow().clone())
}

/// Capture the active click's clock and identity before starting background work.
pub fn timing() -> Option<ActionTiming> {
    let context = current()?;
    let recording = context.recording.upgrade()?;
    Some(ActionTiming {
        timeline: Arc::downgrade(&recording.timeline),
        epoch: recording.started,
        action: context.action.id,
    })
}

/// Associate a committed asynchronous UI result with its initiating activation.
/// `spawn_local` restores the activation context for each poll.
pub fn mark_update() {
    if let Some(context) = current()
        && let Some(recording) = context.recording.upgrade()
    {
        let at = micros(recording.started.elapsed());
        recording.push(&context.action, Phase::Result { at });
        tracing::debug!(
            target: ui_trace::TARGET, event = "action_result",
            window_id = recording.window, action_id = context.action.id, at_us = at,
        );
    }
}

impl ActionContext {
    #[doc(hidden)]
    pub fn in_scope<T>(&self, work: impl FnOnce() -> T) -> T {
        struct Restore(Option<ActionContext>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT.with(|current| current.replace(self.0.take()));
            }
        }

        let previous = CURRENT.with(|current| current.replace(Some(self.clone())));
        let _restore = Restore(previous);
        work()
    }
}

impl Recording {
    fn push(&self, action: &Action, phase: Phase) {
        let mut state = self.state.borrow_mut();
        let duplicates_result = matches!(phase, Phase::Result { .. })
            && state.pending.iter().any(|(prior, phase)| {
                prior.id == action.id && matches!(phase, Phase::Result { .. })
            });
        if state.pending.len() < MAX_PENDING && !duplicates_result {
            state.pending.push((action.clone(), phase));
        }
    }
}

impl Recorder {
    pub fn new(window: u64, started: Instant) -> Self {
        Self(Rc::new(Recording {
            window,
            started,
            state: RefCell::default(),
            timeline: Arc::default(),
        }))
    }

    pub fn dispatch_click(
        &self,
        node: &Node,
        row: Option<RowKey>,
        activation: impl Into<Activation>,
        generation: u64,
        dispatch: impl FnOnce() -> bool,
    ) -> bool {
        let Activation { origin, input_at } = activation.into();
        let id = {
            let mut state = self.0.state.borrow_mut();
            state.next_id += 1;
            state.next_id
        };
        let action = Rc::new(Action {
            id,
            origin,
            generation,
            source: node.action_source().cloned(),
            element_id: node.element_id().unwrap_or_default().to_owned(),
            kind: node.kind.name(),
            mounted_item: node.mounted_item().map(|item| item.id().raw()),
            row,
        });
        let source = action.source.as_ref().map(ActionSourceRef::source);
        let handler = source.and_then(|source| source.handler.as_ref());
        let span = tracing::debug_span!(
            target: ui_trace::TARGET, "ui_click",
            window_id = self.0.window, action_id = id, generation,
            origin = origin.label(), component = source.map(|source| source.component.as_ref()),
            element = action.element_id, kind = action.kind, mounted_item = action.mounted_item,
            row_key = ?row,
            source_file = source.map(|source| source.element.file.as_ref()),
            source_line = source.map(|source| source.element.line),
            source_column = source.map(|source| source.element.column),
            handler_file = handler.map(|value| value.file.as_ref()),
            handler_line = handler.map(|value| value.line), handler_column = handler.map(|value| value.column),
        );
        let started = Instant::now();
        let at = micros(started.duration_since(self.0.started));
        let context = ActionContext {
            recording: Rc::downgrade(&self.0),
            action,
        };
        let handled = context.in_scope(|| span.in_scope(dispatch));
        let duration = micros(started.elapsed());
        if handled {
            self.0.push(
                &context.action,
                Phase::Activation {
                    at,
                    duration,
                    input_at: input_at
                        .filter(|input| *input <= started)
                        .and_then(|input| input.checked_duration_since(self.0.started))
                        .map(micros),
                },
            );
        }
        tracing::debug!(
            target: ui_trace::TARGET, parent: &span, event = "action_dispatched",
            handled, duration_us = duration, at_us = at,
        );
        handled
    }

    pub fn submit(&self, frame: u64) {
        let mut state = self.0.state.borrow_mut();
        for (action, phase) in std::mem::take(&mut state.pending) {
            if state.links.len() == MAX_LINKS {
                state.links.pop_front();
            }
            tracing::debug!(
                target: ui_trace::TARGET, event = "action_frame",
                window_id = self.0.window, action_id = action.id, frame,
                phase = match phase { Phase::Activation { .. } => "click", Phase::Result { .. } => "result" },
            );
            state.links.push_back(Link {
                frame,
                action,
                phase,
            });
        }
    }

    pub fn write_csv(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(
            out,
            "frame,action,phase,at_us,callback_us,origin,generation,component,element,kind,mounted_item,row_key,source_file,source_line,source_column,handler_file,handler_line,handler_column,input_at_us"
        )?;
        for link in &self.0.state.borrow().links {
            link.write_csv(&mut out)?;
        }
        Ok(())
    }

    pub fn presented_frame(&self, frame: u64) -> PresentedFrameTiming {
        PresentedFrameTiming {
            timeline: Arc::downgrade(&self.0.timeline),
            epoch: self.0.started,
            frame,
        }
    }

    pub fn write_timeline_csv(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(out, "action,frame,kind,name,start_us,end_us")?;
        let events = self
            .0
            .timeline
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for event in &*events {
            if let Some(action) = event.action {
                write!(out, "{action}")?;
            }
            write!(out, ",")?;
            if let Some(frame) = event.frame {
                write!(out, "{frame}")?;
            }
            write!(out, ",{},", event.kind)?;
            csv_text(&mut out, event.name)?;
            writeln!(out, ",{},{}", event.start_us, event.end_us)?;
        }
        Ok(())
    }
}

impl Link {
    fn write_csv(&self, out: &mut impl Write) -> io::Result<()> {
        let action = &self.action;
        let (phase, at, duration, input_at) = match self.phase {
            Phase::Activation {
                at,
                duration,
                input_at,
            } => ("click", at, Some(duration), input_at),
            Phase::Result { at } => ("result", at, None, None),
        };
        write!(out, "{},{},{},{},", self.frame, action.id, phase, at)?;
        if let Some(duration) = duration {
            write!(out, "{duration}")?;
        }
        write!(out, ",{},{},", action.origin.label(), action.generation)?;
        let source = action.source.as_ref().map(ActionSourceRef::source);
        csv_text(out, source.map_or("", |source| source.component.as_ref()))?;
        write!(out, ",")?;
        csv_text(out, &action.element_id)?;
        write!(out, ",{},", action.kind)?;
        if let Some(item) = action.mounted_item {
            write!(out, "{item}")?;
        }
        write!(out, ",")?;
        if let Some(row) = action.row {
            write!(out, "{}:{}:{}", row.model, row.row, row.scope)?;
        }
        write!(out, ",")?;
        csv_location(out, source.map(|source| &source.element))?;
        write!(out, ",")?;
        csv_location(out, source.and_then(|source| source.handler.as_ref()))?;
        write!(out, ",")?;
        if let Some(input_at) = input_at {
            write!(out, "{input_at}")?;
        }
        writeln!(out)
    }
}

fn csv_location(out: &mut impl Write, location: Option<&SourceLocation>) -> io::Result<()> {
    if let Some(location) = location {
        csv_text(out, &location.file)?;
        write!(out, ",{},{}", location.line, location.column)
    } else {
        write!(out, ",,")
    }
}

fn csv_text(out: &mut impl Write, text: &str) -> io::Result<()> {
    write!(out, "\"{}\"", text.replace('"', "\"\""))
}
