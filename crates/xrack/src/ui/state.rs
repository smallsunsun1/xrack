use std::{cell::RefCell, rc::Rc};
use xrack_runtime::ChangeSignal;

struct Data<T> {
    value: RefCell<T>,
    changed: ChangeSignal,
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
        self.0.changed.notify();
        result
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
