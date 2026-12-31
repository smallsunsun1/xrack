use crate::Property;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackNavigation<'a> {
    Push(&'a str),
    PushWithArgument(&'a str, &'a str),
    Pop,
    Replace(&'a str),
    ReplaceWithArgument(&'a str, &'a str),
    PopTo(&'a str),
    PopToWithArgument(&'a str, &'a str),
    Reset(&'a str),
    ResetWithArgument(&'a str, &'a str),
    PushPages(&'a [String]),
    PushPagesWithArguments(&'a [String], &'a [String]),
    ResetTo(&'a [String]),
    ResetToWithArguments(&'a [String], &'a [String]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum StackNavigationMethod {
    Push,
    Pop,
    Replace,
    PopTo,
    Reset,
    PushPages,
    ResetTo,
}

#[doc(hidden)]
pub enum StackNavigationArgument<'a> {
    None,
    Route(&'a str),
    RouteWithArgument(&'a str, &'a str),
    Path(&'a [String]),
    PathWithArguments(&'a [String], &'a [String]),
}

impl StackNavigationMethod {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "push" => Self::Push,
            "pop" => Self::Pop,
            "replace" => Self::Replace,
            "pop-to" => Self::PopTo,
            "reset" => Self::Reset,
            "push-pages" => Self::PushPages,
            "reset-to" => Self::ResetTo,
            _ => return None,
        })
    }

    pub fn uses_path(self) -> bool {
        matches!(self, Self::PushPages | Self::ResetTo)
    }

    pub fn action(self, argument: StackNavigationArgument<'_>) -> Option<StackNavigation<'_>> {
        use StackNavigationArgument::{Path, PathWithArguments, Route, RouteWithArgument};
        Some(match (self, argument) {
            (Self::Push, Route(route)) => StackNavigation::Push(route),
            (Self::Pop, StackNavigationArgument::None) => StackNavigation::Pop,
            (Self::Replace, Route(route)) => StackNavigation::Replace(route),
            (Self::PopTo, Route(route)) => StackNavigation::PopTo(route),
            (Self::PopTo, RouteWithArgument(route, arg)) => {
                StackNavigation::PopToWithArgument(route, arg)
            }
            (Self::Reset, Route(route)) => StackNavigation::Reset(route),
            (Self::PushPages, Path(path)) => StackNavigation::PushPages(path),
            (Self::ResetTo, Path(path)) => StackNavigation::ResetTo(path),
            (Self::Push, RouteWithArgument(page, arg)) => {
                StackNavigation::PushWithArgument(page, arg)
            }
            (Self::Replace, RouteWithArgument(page, arg)) => {
                StackNavigation::ReplaceWithArgument(page, arg)
            }
            (Self::Reset, RouteWithArgument(page, arg)) => {
                StackNavigation::ResetWithArgument(page, arg)
            }
            (Self::PushPages, PathWithArguments(path, args)) => {
                StackNavigation::PushPagesWithArguments(path, args)
            }
            (Self::ResetTo, PathWithArguments(path, args)) => {
                StackNavigation::ResetToWithArguments(path, args)
            }
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackSnapshot {
    routes: Vec<Cow<'static, str>>,
    arguments: Vec<String>,
    revision: u64,
    // A covered entry being painted or asked to leave. The committed stack
    // and its top stay the same throughout that operation.
    context: Option<usize>,
}

impl StackSnapshot {
    #[expect(
        clippy::expect_used,
        reason = "navigation revision IDs must stay unique even if the counter reaches its limit"
    )]
    fn new(routes: Vec<Cow<'static, str>>, arguments: Vec<String>) -> Self {
        debug_assert_eq!(routes.len(), arguments.len());
        let revision = NEXT_REVISION
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .expect("navigation revision exhausted");
        Self {
            routes,
            arguments,
            revision,
            context: None,
        }
    }

    pub fn routes(&self) -> &[Cow<'static, str>] {
        &self.routes
    }

    /// Positional page arguments in the same order as `routes()`.
    pub fn arguments(&self) -> &[String] {
        &self.arguments
    }

    pub fn current_argument(&self) -> &str {
        self.arguments.last().map_or("", String::as_str)
    }

    /// Inactive pages retain their argument until removed from the path.
    pub fn page_argument(&self, route: &str) -> &str {
        self.index_of(route)
            .map_or("", |index| &self.arguments[index])
    }

    /// Index within the entries for one page, ignoring intervening routes.
    pub fn page_entry_index(&self, route: &str) -> i64 {
        self.index_of(route).map_or(-1, |slot| {
            self.routes[..slot]
                .iter()
                .filter(|page| *page == route)
                .count() as i64
        })
    }

    fn page_entries<'a>(&'a self, route: &'a str) -> impl Iterator<Item = &'a str> {
        self.routes
            .iter()
            .zip(&self.arguments)
            .filter_map(move |(page, argument)| (page == route).then_some(argument.as_str()))
    }

    pub fn route_arguments(&self) -> crate::VecModel<String> {
        self.arguments.clone().into()
    }

    pub fn same_current_entry(&self, other: &Self) -> bool {
        self.current() == other.current() && self.current_argument() == other.current_argument()
    }

    /// A detached model of the committed routes, from the root to the active page.
    pub fn route_path(&self) -> crate::VecModel<String> {
        let routes: Vec<_> = self.routes.iter().map(ToString::to_string).collect();
        routes.into()
    }

    pub fn current(&self) -> Option<&str> {
        self.routes.last().map(Cow::as_ref)
    }

    pub fn index_of(&self, route: &str) -> Option<usize> {
        self.context
            .filter(|&index| self.routes[index] == route)
            .or_else(|| self.routes.iter().rposition(|page| page == route))
    }

    /// Find a specific entry, even if a later entry uses the same page.
    pub fn entry_index(&self, route: &str, argument: &str) -> Option<usize> {
        self.routes
            .iter()
            .zip(&self.arguments)
            .position(|(page, arg)| page == route && arg == argument)
    }

    pub(crate) fn with_entry<R>(
        &self,
        property: &Property<Arc<Self>>,
        index: usize,
        run: impl FnOnce() -> R,
    ) -> R {
        if self.index_of(&self.routes[index]) == Some(index) {
            return run();
        }
        let mut view = self.clone();
        view.context = Some(index);
        property.with_projected_value(Arc::new(view), run)
    }

    pub fn depth(&self) -> usize {
        self.routes.len()
    }

    #[doc(hidden)]
    pub fn current_page(&self) -> String {
        self.current().unwrap_or_default().to_owned()
    }

    #[doc(hidden)]
    pub fn can_go_back(&self) -> bool {
        self.depth() > 1
    }

    #[doc(hidden)]
    pub fn page_active(&self, route: &str) -> bool {
        self.index_of(route)
            .is_some_and(|index| index + 1 == self.depth())
    }

    #[doc(hidden)]
    pub fn page_index(&self, route: &str) -> i64 {
        self.index_of(route).map_or(-1, |index| index as i64)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// The route changes associated with a single successful navigation command.
#[doc(hidden)]
pub struct StackChange<'a> {
    pub before: &'a StackSnapshot,
    pub after: &'a StackSnapshot,
}

#[doc(hidden)]
pub enum StackEvent<'a> {
    Deactivated(&'a str),
    Removed(&'a str),
    Activated(&'a str),
    Changed { current: &'a str, depth: i64 },
}

impl StackChange<'_> {
    fn removing(&self, index: usize) -> bool {
        self.after
            .entry_index(&self.before.routes[index], &self.before.arguments[index])
            .is_none()
    }

    pub fn deactivated(&self) -> Option<&str> {
        self.before
            .current()
            .filter(|_| !self.before.same_current_entry(self.after))
    }

    pub fn activated(&self) -> Option<&str> {
        self.after
            .current()
            .filter(|_| !self.before.same_current_entry(self.after))
    }

    pub fn removed(&self) -> impl Iterator<Item = &str> + '_ {
        (0..self.before.depth())
            .rev()
            .filter(|&index| self.removing(index))
            .map(|index| self.before.routes[index].as_ref())
    }

    pub fn try_notify<E>(
        &self,
        mut notify: impl FnMut(StackEvent<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        if let Some(route) = self.deactivated() {
            notify(StackEvent::Deactivated(route))?;
        }
        for route in self.removed() {
            notify(StackEvent::Removed(route))?;
        }
        if let Some(route) = self.activated() {
            notify(StackEvent::Activated(route))?;
        }
        notify(StackEvent::Changed {
            current: self.after.current().unwrap_or(""),
            depth: self.after.depth() as i64,
        })
    }

    pub fn notify(&self, mut notify: impl FnMut(StackEvent<'_>)) {
        self.try_notify(|event| {
            notify(event);
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap_or_else(|error| match error {})
    }
}

#[derive(Default)]
#[doc(hidden)]
pub struct StackState {
    snapshot: Rc<Property<Arc<StackSnapshot>>>,
    entry_models: RefCell<BTreeMap<String, EntryModel>>,
    notifying: Cell<bool>,
    preview: crate::SwipePreviewHandle,
}

/// Each argument has a stable row for as long as the entry exists. Removing
/// and pushing it again must not resurrect the previous delegate's state.
#[derive(Default)]
struct EntryModel {
    revision: u64,
    rows: crate::VecModel<String>,
}

impl EntryModel {
    fn sync(&mut self, stack: &StackSnapshot, route: &str) {
        if self.revision == stack.revision() {
            return;
        }
        let mut old = self.rows.snapshot_untracked();
        let mut count = 0;
        for (index, argument) in stack.page_entries(route).enumerate() {
            count += 1;
            if old.get(index).is_some_and(|value| value == argument) {
                continue;
            }
            if let Some(offset) = old[index..].iter().position(|value| value == argument) {
                let value = old.remove(index + offset);
                old.insert(index, value);
                self.rows.move_row(index + offset, index);
            } else {
                old.insert(index, argument.to_owned());
                self.rows.insert(index, argument.to_owned());
            }
        }
        for index in (count..old.len()).rev() {
            self.rows.remove(index);
        }
        self.revision = stack.revision();
    }
}

struct NavigationGuard<'a>(&'a Cell<bool>);

impl Drop for NavigationGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl StackState {
    /// A stable, read-only model for keyed component delegates.
    pub fn page_entries(&self, snapshot: &StackSnapshot, route: &str) -> crate::VecModel<String> {
        let mut models = self.entry_models.borrow_mut();
        let entries = models.entry(route.to_owned()).or_default();
        entries.sync(snapshot, route);
        entries.rows.read_only()
    }

    fn commit(&self, next: Arc<StackSnapshot>) {
        self.snapshot.set(next.clone());
        for (route, entries) in self.entry_models.borrow_mut().iter_mut() {
            entries.sync(&next, route);
        }
    }

    /// Copy only an explicitly navigated path, without invoking transition hooks.
    /// The replacement must never accept commands carrying an old revision.
    #[doc(hidden)]
    pub fn restore_navigation(&self, previous: &Self, pages: &[String]) {
        if let Some(committed) = previous.snapshot.explicit_value()
            && committed
                .routes
                .iter()
                .all(|route| pages.iter().any(|page| page == route))
        {
            self.commit(Arc::new(StackSnapshot::new(
                committed.routes.clone(),
                committed.arguments.clone(),
            )));
        }
    }

    /// Only mounted stacks with a predecessor need to observe Back requests.
    pub fn attach(&self, node: &mut crate::Node, snapshot: Arc<StackSnapshot>) {
        node.set_swipe_preview_handle(
            snapshot
                .can_go_back()
                .then(|| self.preview.for_stack(&self.snapshot)),
        );
        node.stack_view_mut().snapshot = Some(snapshot);
    }

    pub fn snapshot(
        &self,
        pages: &[&'static str],
        initial: impl FnOnce() -> String,
    ) -> Arc<StackSnapshot> {
        self.try_snapshot(pages, || Ok::<_, std::convert::Infallible>(initial()))
            .unwrap_or_else(|error| match error {})
    }

    pub fn try_snapshot<R, E>(
        &self,
        pages: &[R],
        initial: impl FnOnce() -> Result<String, E>,
    ) -> Result<Arc<StackSnapshot>, E>
    where
        R: Clone + AsRef<str> + Into<Cow<'static, str>>,
    {
        self.snapshot.try_get(|| {
            let initial = initial()?;
            let route = pages
                .iter()
                .find(|page| page.as_ref() == initial)
                .or_else(|| pages.first())
                .cloned()
                .map(Into::into);
            let arguments = vec![String::new(); usize::from(route.is_some())];
            Ok(Arc::new(StackSnapshot::new(
                route.into_iter().collect(),
                arguments,
            )))
        })
    }

    pub fn navigate(
        &self,
        pages: &[&'static str],
        initial: impl FnOnce() -> String,
        expected: Option<u64>,
        action: StackNavigation<'_>,
        changed: impl FnOnce(&StackSnapshot),
    ) -> bool {
        self.navigate_guarded(
            pages,
            initial,
            expected,
            action,
            |_, _, _| true,
            |change| {
                changed(change.after);
            },
        )
    }

    pub fn navigate_guarded(
        &self,
        pages: &[&'static str],
        initial: impl FnOnce() -> String,
        expected: Option<u64>,
        action: StackNavigation<'_>,
        mut can_leave: impl FnMut(&str, &str, bool) -> bool,
        changed: impl FnOnce(StackChange<'_>),
    ) -> bool {
        self.try_navigate_guarded(
            pages,
            || Ok::<_, std::convert::Infallible>(initial()),
            expected,
            action,
            |route, destination, removing| Ok(can_leave(route, destination, removing)),
            |change| {
                changed(change);
                Ok(())
            },
        )
        .unwrap_or_else(|error| match error {})
    }

    pub fn try_navigate_guarded<R, E>(
        &self,
        pages: &[R],
        initial: impl FnOnce() -> Result<String, E>,
        expected: Option<u64>,
        action: StackNavigation<'_>,
        mut can_leave: impl FnMut(&str, &str, bool) -> Result<bool, E>,
        changed: impl FnOnce(StackChange<'_>) -> Result<(), E>,
    ) -> Result<bool, E>
    where
        R: Clone + AsRef<str> + Into<Cow<'static, str>>,
    {
        if self.notifying.replace(true) {
            return Ok(false);
        }
        let _guard = NavigationGuard(&self.notifying);
        let current = self.try_snapshot(pages, initial)?;
        if current.context.is_some()
            || expected.is_some_and(|revision| revision != current.revision())
        {
            return Ok(false);
        }
        // Keep the existing prefix and stage the rest in isolation. A guard
        // must see the entire old path until all route and argument checks pass.
        use StackNavigation::*;
        let keep = match action {
            Push(_) | PushWithArgument(..) | PushPages(_) | PushPagesWithArguments(..) => {
                current.depth()
            }
            Replace(_) | ReplaceWithArgument(..) => current.depth().saturating_sub(1),
            Reset(_) | ResetWithArgument(..) | ResetTo(_) | ResetToWithArguments(..) => 0,
            Pop if current.can_go_back() => current.depth() - 1,
            Pop => return Ok(false),
            PopTo(route) | PopToWithArgument(route, _) => {
                let index = match action {
                    PopToWithArgument(_, argument) => current.entry_index(route, argument),
                    _ => current.index_of(route),
                };
                let Some(index) = index else {
                    return Ok(false);
                };
                index + 1
            }
        };
        let mut routes = current.routes[..keep].to_vec();
        let mut arguments = current.arguments[..keep].to_vec();
        let mut append = |route: &str, argument: &str| {
            let Some(page) = pages.iter().find(|page| page.as_ref() == route) else {
                return false;
            };
            if routes
                .iter()
                .zip(&arguments)
                .any(|(page, arg)| page == route && arg == argument)
            {
                return false;
            }
            routes.push(page.clone().into());
            arguments.push(argument.to_owned());
            true
        };
        let valid = match action {
            Pop | PopTo(_) | PopToWithArgument(..) => true,
            Push(page) | Replace(page) | Reset(page) => append(page, ""),
            PushWithArgument(page, arg)
            | ReplaceWithArgument(page, arg)
            | ResetWithArgument(page, arg) => append(page, arg),
            PushPages(path) | ResetTo(path) => {
                !path.is_empty() && path.iter().all(|page| append(page, ""))
            }
            PushPagesWithArguments(path, args) | ResetToWithArguments(path, args) => {
                !path.is_empty()
                    && path.len() == args.len()
                    && path.iter().zip(args).all(|(page, arg)| append(page, arg))
            }
        };
        if !valid || (routes == current.routes && arguments == current.arguments) {
            return Ok(false);
        }
        let next = Arc::new(StackSnapshot::new(routes, arguments));
        let change = StackChange {
            before: &current,
            after: &next,
        };
        let destination = next.current().unwrap_or("");
        for index in (0..current.depth()).rev() {
            let removing = change.removing(index);
            if !removing && !(index + 1 == current.depth() && !current.same_current_entry(&next)) {
                continue;
            }
            let route = current.routes[index].as_ref();
            if !current.with_entry(&self.snapshot, index, || {
                can_leave(route, destination, removing)
            })? {
                return Ok(false);
            }
        }
        // An effectful guard can change an input to the still-implicit initial route.
        if !self
            .snapshot
            .matches_current(|latest| Arc::ptr_eq(latest, &current))
        {
            return Ok(false);
        }
        self.commit(next.clone());
        changed(change)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_arguments_are_atomic_across_retarget_back_and_reload() {
        use StackNavigation::*;
        let pages = ["home", "order", "line"];
        let stack = StackState::default();
        let snapshot = || stack.snapshot(&pages, String::new);
        let navigate = |action| stack.navigate(&pages, String::new, None, action, |_| {});
        assert_eq!(snapshot().arguments(), [""]);
        assert!(navigate(PushWithArgument("order", "57")));
        let first = snapshot();
        assert!(!navigate(PushWithArgument("order", "57")));
        assert!(!navigate(ReplaceWithArgument("order", "57")));
        assert!(!stack.navigate_guarded(
            &pages,
            String::new,
            None,
            ReplaceWithArgument("order", "81"),
            |page, destination, removing| {
                assert_eq!((page, destination, removing), ("order", "order", true));
                assert_eq!(snapshot().current_argument(), "57");
                false
            },
            |_| unreachable!()
        ));
        assert!(Arc::ptr_eq(&snapshot(), &first));
        assert!(navigate(ReplaceWithArgument("order", "81")));
        assert!(!stack.navigate(
            &pages,
            String::new,
            Some(first.revision()),
            Pop,
            |_| unreachable!()
        ));
        assert_eq!(snapshot().current_argument(), "81");
        let tail = ["line".into()];
        let values = ["货品/42".into()];
        assert!(navigate(PushPagesWithArguments(&tail, &values)));
        assert_eq!(snapshot().arguments(), ["", "81", "货品/42"]);
        assert_eq!(snapshot().page_argument("order"), "81");
        let restored = StackState::default();
        restored.restore_navigation(&stack, &pages.map(str::to_owned));
        assert_ne!(
            snapshot().revision(),
            restored.snapshot(&pages, String::new).revision()
        );
        assert!(restored.navigate(&pages, String::new, None, Pop, |stack| {
            assert_eq!(stack.current_argument(), "81");
            assert_eq!(stack.page_argument("line"), "");
        }));
        assert!(navigate(PopTo("order")));
        assert_eq!(snapshot().arguments(), ["", "81"]);
        assert!(navigate(ResetWithArgument("home", "recent")));
        assert_eq!(snapshot().arguments(), ["recent"]);
    }

    #[test]
    fn repeated_pages_match_the_entry_and_check_every_removed_guard_once() {
        use StackNavigation::*;
        let pages = ["home", "order", "note"];
        let stack = StackState::default();
        let snapshot = || stack.snapshot(&pages, String::new);
        let go = |action| stack.navigate(&pages, String::new, None, action, |_| {});
        let path = ["order", "note", "order", "order"].map(str::to_owned);
        let args = ["57", "N", "81", "99"].map(str::to_owned);
        assert!(go(PushPagesWithArguments(&path, &args)));
        let before = snapshot();
        assert_eq!(before.page_index("order"), 4);
        assert_eq!(before.page_argument("order"), "99");
        assert!(!go(PushWithArgument("order", "57")));
        assert!(!go(PopToWithArgument("order", "missing")));
        let mut guards = Vec::new();
        assert!(!stack.navigate_guarded(
            &pages,
            String::new,
            None,
            Reset("home"),
            |page, destination, removing| {
                let state = snapshot();
                guards.push((state.page_argument(page).to_owned(), state.page_index(page)));
                assert_eq!(state.current_argument(), "99");
                assert_eq!(destination, "home");
                assert!(removing);
                state.page_argument(page) != "57"
            },
            |_| unreachable!()
        ));
        assert_eq!(
            guards,
            [
                ("99".into(), 4),
                ("81".into(), 3),
                ("N".into(), 2),
                ("57".into(), 1)
            ]
        );
        assert!(Arc::ptr_eq(&before, &snapshot()));
        assert!(go(Pop));
        assert_eq!(snapshot().current_argument(), "81");
        assert!(!go(PopTo("order")));
        assert!(go(PopToWithArgument("order", "57")));
        assert_eq!(snapshot().arguments(), ["", "57"]);
        assert!(go(PushWithArgument("order", "81")));
        assert!(go(ReplaceWithArgument("order", "99")));
        assert_eq!(snapshot().arguments(), ["", "57", "99"]);
    }

    #[test]
    fn page_entries_keep_keys_across_reordering_and_retire_popped_rows_even_without_a_render() {
        use StackNavigation::*;
        let pages = ["home", "order", "note"];
        let state = StackState::default();
        let go = |action| state.navigate(&pages, String::new, None, action, |_| {});
        let snapshot = || state.snapshot(&pages, String::new);
        let rows = state.page_entries(&snapshot(), "order");
        assert!(rows.is_read_only());
        assert!(go(PushWithArgument("order", "57")));
        let first = rows.row_key(0).unwrap();
        assert!(go(Push("note")));
        assert!(go(PushWithArgument("order", "81")));
        assert_eq!(snapshot().page_index("order"), 3);
        assert_eq!(snapshot().page_entry_index("order"), 1);
        let second = rows.row_key(1).unwrap();
        rows.push("external".into());
        assert_eq!(rows.snapshot(), ["57", "81"]);
        let path = ["home", "order", "order"].map(str::to_owned);
        let args = ["", "81", "57"].map(str::to_owned);
        assert!(go(ResetToWithArguments(&path, &args)));
        assert_eq!(rows.row_key(0), Some(second));
        assert_eq!(rows.row_key(1), Some(first));
        assert!(go(Pop));
        assert!(go(PushWithArgument("order", "57")));
        assert_ne!(rows.row_key(1), Some(first));
        assert_eq!(rows.row_key(0), Some(second));
    }

    #[test]
    fn projected_bindings_do_not_replace_the_active_cache_on_error_or_cancel() {
        let pages = ["order"];
        let stack = StackState::default();
        let snapshot = || stack.snapshot(&pages, String::new);
        assert!(stack.navigate(
            &pages,
            String::new,
            None,
            StackNavigation::PushWithArgument("order", "new"),
            |_| {}
        ));
        let state = snapshot();
        let title = Property::default();
        let reads = Cell::new(0);
        let label = || {
            title.get_shared(|| {
                reads.set(reads.get() + 1);
                format!("Order: {}", snapshot().page_argument("order"))
            })
        };
        let active = label();
        assert_eq!(active.as_str(), "Order: new");
        let result: Result<(), &str> = state.with_entry(&stack.snapshot, 0, || {
            assert_eq!(label().as_str(), "Order: ");
            assert!(!snapshot().page_active("order"));
            Err("abandoned")
        });
        assert_eq!(result, Err("abandoned"));
        assert!(Rc::ptr_eq(&label(), &active));
        assert_eq!(reads.get(), 2);
        assert!(Arc::ptr_eq(&snapshot(), &state));
    }

    #[test]
    fn argument_mismatch_and_hidden_page_veto_preserve_the_entire_path() {
        use StackNavigation::*;
        let pages = ["home", "order", "line"];
        let stack = StackState::default();
        let ids = pages.map(str::to_owned);
        let args = ["", "57", "10"].map(str::to_owned);
        assert!(stack.navigate(
            &pages,
            String::new,
            None,
            ResetToWithArguments(&ids, &args),
            |_| {}
        ));
        let before = stack.snapshot(&pages, String::new);
        for action in [
            ResetToWithArguments(&ids, &args[..1]),
            ResetToWithArguments(&ids[..2], &args),
            ResetToWithArguments(&ids, &args),
            PushPagesWithArguments(&ids, &[]),
        ] {
            assert!(!stack.navigate_guarded(
                &pages,
                String::new,
                None,
                action,
                |_, _, _| unreachable!(),
                |_| unreachable!()
            ));
        }
        let replacement = ["", "81", "10"].map(str::to_owned);
        assert!(!stack.navigate_guarded(
            &pages,
            String::new,
            None,
            ResetToWithArguments(&ids, &replacement),
            |page, destination, removing| {
                assert_eq!((page, destination, removing), ("order", "line", true));
                false
            },
            |_| unreachable!()
        ));
        assert!(Arc::ptr_eq(&before, &stack.snapshot(&pages, String::new)));
    }

    #[test]
    fn owned_routes_recover_from_initialization_and_guard_errors() {
        let pages = ["home".to_owned(), "editor".to_owned()];
        let state = StackState::default();
        assert!(matches!(
            state.try_snapshot(&pages, || Err("initial route")),
            Err("initial route")
        ));
        let initial = || Ok::<_, &str>("home".to_owned());
        let before = state.try_snapshot(&pages, initial).unwrap();
        assert!(matches!(
            state.try_navigate_guarded(
                &pages,
                initial,
                Some(before.revision()),
                StackNavigation::Push("editor"),
                |_, _, _| Err("guard failed"),
                |_| unreachable!(),
            ),
            Err("guard failed")
        ));
        assert!(Arc::ptr_eq(
            &before,
            &state.try_snapshot(&pages, initial).unwrap()
        ));
        assert!(
            state
                .try_navigate_guarded(
                    &pages,
                    initial,
                    Some(before.revision()),
                    StackNavigation::Push("editor"),
                    |_, _, _| Ok(true),
                    |_| Ok(()),
                )
                .unwrap()
        );
        assert_eq!(
            state.try_snapshot(&pages, initial).unwrap().routes(),
            ["home", "editor"]
        );
    }

    #[test]
    fn navigation_rejects_stale_actions_and_reentrant_notifications() {
        let stack = StackState::default();
        let pages = ["home", "detail", "preview"];
        let initial = || "home".to_owned();
        let initial_revision = stack.snapshot(&pages, initial).revision();
        let calls = Cell::new(0);
        assert!(stack.navigate(
            &pages,
            initial,
            Some(initial_revision),
            StackNavigation::Push("detail"),
            |snapshot| {
                assert_eq!(snapshot.routes(), ["home", "detail"]);
                calls.set(calls.get() + 1);
                assert!(!stack.navigate(
                    &pages,
                    initial,
                    None,
                    StackNavigation::Pop,
                    |_| unreachable!(),
                ));
            },
        ));
        assert!(!stack.navigate(
            &pages,
            initial,
            Some(initial_revision),
            StackNavigation::Pop,
            |_| unreachable!(),
        ));
        assert!(!stack.navigate(
            &pages,
            initial,
            None,
            StackNavigation::Push("home"),
            |_| unreachable!(),
        ));
        assert!(stack.navigate(
            &pages,
            initial,
            None,
            StackNavigation::Replace("preview"),
            |_| calls.set(calls.get() + 1),
        ));
        assert_eq!(
            stack.snapshot(&pages, initial).routes(),
            ["home", "preview"]
        );
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn guarded_navigation_keeps_its_revision_when_a_hidden_route_vetoes() {
        let stack = StackState::default();
        let pages = ["home", "editor", "preview", "other"];
        let initial = || "home".to_owned();
        let open = ["home", "editor", "preview"].map(str::to_owned);
        assert!(stack.navigate(
            &pages,
            initial,
            None,
            StackNavigation::ResetTo(&open),
            |_| {}
        ));
        let before = stack.snapshot(&pages, initial);
        let mut guards = Vec::new();
        assert!(!stack.navigate_guarded(
            &pages,
            initial,
            Some(before.revision()),
            StackNavigation::Reset("home"),
            |route, destination, removing| {
                assert_eq!(destination, "home");
                assert!(removing);
                guards.push(route.to_owned());
                route != "editor"
            },
            |_| panic!("a veto must not emit a change"),
        ));
        assert_eq!(guards, ["preview", "editor"]);
        assert!(Arc::ptr_eq(&before, &stack.snapshot(&pages, initial)));

        let keep_top = ["home", "other", "preview"].map(str::to_owned);
        assert!(stack.navigate_guarded(
            &pages,
            initial,
            Some(before.revision()),
            StackNavigation::ResetTo(&keep_top),
            |route, destination, removing| {
                assert_eq!((route, destination, removing), ("editor", "preview", true));
                true
            },
            |change| {
                assert_eq!(change.deactivated(), None);
                assert_eq!(change.activated(), None);
                assert_eq!(change.removed().collect::<Vec<_>>(), ["editor"]);
                assert_eq!(
                    stack.snapshot(&pages, initial).routes(),
                    ["home", "other", "preview"]
                );
            },
        ));
    }

    #[test]
    fn a_guard_cannot_commit_against_an_initial_route_it_invalidated() {
        let stack = StackState::default();
        let seed = Property::default();
        let pages = ["home", "editor", "preview"];
        let initial = || seed.get(|| "home".to_owned());
        assert!(!stack.navigate_guarded(
            &pages,
            initial,
            None,
            StackNavigation::Push("preview"),
            |route, _, _| {
                assert_eq!(route, "home");
                seed.set("editor".to_owned());
                assert_eq!(stack.snapshot(&pages, initial).current(), Some("editor"));
                true
            },
            |_| panic!("the route checked before the guard is stale"),
        ));
        assert_eq!(stack.snapshot(&pages, initial).routes(), ["editor"]);
    }

    #[test]
    fn navigation_paths_commit_atomically_and_notify_once() {
        let stack = StackState::default();
        let pages = ["home", "detail", "preview", "summary"];
        let initial = || "home".to_owned();
        let before = stack.snapshot(&pages, initial);
        let bad = ["detail", "missing"].map(str::to_owned);
        assert!(!stack.navigate(
            &pages,
            initial,
            None,
            StackNavigation::PushPages(&bad),
            |_| unreachable!()
        ));
        let duplicate = ["detail", "home", "detail"].map(str::to_owned);
        assert!(!stack.navigate(
            &pages,
            initial,
            None,
            StackNavigation::ResetTo(&duplicate),
            |_| unreachable!()
        ));
        assert!(Arc::ptr_eq(&before, &stack.snapshot(&pages, initial)));

        let calls = Cell::new(0);
        let path = ["detail", "preview"].map(str::to_owned);
        assert!(stack.navigate(
            &pages,
            initial,
            None,
            StackNavigation::PushPages(&path),
            |next| {
                assert_eq!(next.routes(), ["home", "detail", "preview"]);
                calls.set(calls.get() + 1);
            }
        ));
        let reset = ["home", "summary"].map(str::to_owned);
        assert!(stack.navigate(
            &pages,
            initial,
            None,
            StackNavigation::ResetTo(&reset),
            |next| {
                assert_eq!(next.routes(), ["home", "summary"]);
                calls.set(calls.get() + 1);
            }
        ));
        assert_eq!(calls.get(), 2);
    }
}
