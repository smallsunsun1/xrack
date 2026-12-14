use std::{
    cell::{OnceCell, RefCell},
    rc::{Rc, Weak},
};
use xrack_runtime::ChangeSignal;

struct Data<T> {
    value: RefCell<T>,
    changed: ChangeSignal,
    // Keep ordinary State writes allocation-free when no fields are selected.
    selections: OnceCell<Box<Selections>>,
}

/// UI-thread state. Reads participate in the runtime's dependency tracker.
/// Cloning the handle never clones the value, so a world need not be Clone.
pub struct State<T>(Rc<Data<T>>);

impl<T> Clone for State<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> State<T> {
    pub fn new(value: T) -> Self {
        Self(Rc::new(Data {
            value: RefCell::new(value),
            changed: ChangeSignal::default(),
            selections: OnceCell::new(),
        }))
    }
    pub fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.0.changed.track();
        f(&self.0.value.borrow())
    }
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.read(T::clone)
    }
    pub fn set(&self, value: T) {
        self.update(|v| *v = value);
    }
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let result = f(&mut self.0.value.borrow_mut());
        // Commit every selected value before waking any observers. A whole-state
        // binding may read several selections from the same write.
        let changed = self.0.selections.get().map(|fields| fields.refresh());
        self.0.changed.notify();
        for field in changed.into_iter().flatten() {
            field.signal().notify();
        }
        result
    }
    /// Observe a field or a small derived value. Keep the handle outside the
    /// view and call its get() or read() inside. Only unequal results wake it.
    ///
    /// The projection must be pure and depend only on its argument. It runs
    /// on first read and after a write while the selection is observed.
    /// Return a snapshot rather than a handle to interior-mutable data.
    pub fn select<U: PartialEq + 'static>(
        &self,
        project: impl Fn(&T) -> U + 'static,
    ) -> Selection<U>
    where
        T: 'static,
    {
        let source = self.clone();
        let selected = Rc::new(Projection {
            // Only the selection signal participates in the caller's dependency graph.
            compute: Box::new(move || project(&source.0.value.borrow())),
            value: RefCell::new(OnceCell::new()),
            changed: ChangeSignal::default(),
        });
        let weak = Rc::downgrade(&selected);
        self.0.selections.get_or_init(Box::default).register(weak);
        Selection(selected)
    }

    pub fn action(&self, f: impl Fn(&mut T) + 'static) -> impl Fn() + 'static
    where
        T: 'static,
    {
        let state = self.clone();
        move || state.update(&f)
    }
    pub fn handler<A>(&self, f: impl Fn(&mut T, A) + 'static) -> impl Fn(A) + 'static
    where
        T: 'static,
    {
        let state = self.clone();
        move |arg| state.update(|value| f(value, arg))
    }
}

/// A read-only, shared selection of UI state. Clones reuse one projection.
/// Neither the source nor the result needs to be Clone for read().
#[must_use = "keep the selection handle and read it inside a view"]
pub struct Selection<U>(Rc<Projection<U>>);

impl<U> Clone for Selection<U> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<U> Selection<U> {
    /// Borrow the selected value for the duration of the callback. Finish the
    /// read before editing the source, as with State::read.
    pub fn read<R>(&self, f: impl FnOnce(&U) -> R) -> R {
        self.0.changed.track();
        let current = self.0.value.borrow();
        f(current.get_or_init(&self.0.compute))
    }

    pub fn get(&self) -> U
    where
        U: Clone,
    {
        self.read(U::clone)
    }
}

struct Projection<U> {
    compute: Box<dyn Fn() -> U>,
    value: RefCell<OnceCell<U>>,
    changed: ChangeSignal,
}

trait Observe {
    fn refresh(&self) -> bool;
    fn signal(&self) -> &ChangeSignal;
}

impl<U: PartialEq> Observe for Projection<U> {
    fn refresh(&self) -> bool {
        if !self.changed.has_observers() {
            // An inactive branch must see the latest source on its next read.
            self.value.take();
            return false;
        }
        let next = (self.compute)();
        if self.value.borrow().get() == Some(&next) {
            return false;
        }
        self.value.replace(OnceCell::from(next));
        true
    }

    fn signal(&self) -> &ChangeSignal {
        &self.changed
    }
}

#[derive(Default)]
struct Selections(RefCell<Vec<Weak<dyn Observe>>>);

impl Selections {
    fn register(&self, field: Weak<dyn Observe>) {
        let mut fields = self.0.borrow_mut();
        if fields.len() == fields.capacity() {
            fields.retain(|field| field.strong_count() != 0);
        }
        fields.push(field);
    }

    fn refresh(&self) -> Vec<Rc<dyn Observe>> {
        let mut changed = Vec::new();
        self.0.borrow_mut().retain(|weak| {
            let Some(field) = weak.upgrade() else {
                return false;
            };
            if field.refresh() {
                changed.push(field);
            }
            true
        });
        changed
    }
}
