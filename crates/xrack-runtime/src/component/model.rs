use crate::{ChangeSignal, RowKey, RowLifetime};
use std::{
    cell::{Cell, OnceCell, RefCell},
    cmp::Ordering as Comparison,
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::{Deref, Range},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

static NEXT_MODEL: AtomicU64 = AtomicU64::new(1);

#[expect(
    clippy::expect_used,
    reason = "model IDs must stay unique even if the counter reaches its limit"
)]
pub(crate) fn next_model_id() -> u64 {
    NEXT_MODEL
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .expect("model identity exhausted")
}

enum RowValue<T> {
    Owned(T),
    Snapshot(Rc<T>),
}

impl<T> Deref for RowValue<T> {
    type Target = T;

    fn deref(&self) -> &T {
        match self {
            Self::Owned(value) => value,
            Self::Snapshot(value) => value,
        }
    }
}

struct Entry<T> {
    id: u64,
    value: RowValue<T>,
    projection: OnceCell<Rc<T>>,
}

impl<T> Entry<T> {
    fn new(id: u64, value: T) -> Self {
        Self {
            id,
            value: RowValue::Owned(value),
            projection: OnceCell::new(),
        }
    }
}

impl<T: Clone> Entry<T> {
    fn projected(&self) -> Self {
        let value = match &self.value {
            RowValue::Owned(value) => self
                .projection
                .get_or_init(|| {
                    crate::update_profile::model_work(0, 1);
                    Rc::new(value.clone())
                })
                .clone(),
            RowValue::Snapshot(value) => value.clone(),
        };
        Self {
            id: self.id,
            value: RowValue::Snapshot(value),
            projection: OnceCell::new(),
        }
    }

    fn into_value(self) -> T {
        match self.value {
            RowValue::Owned(value) => value,
            RowValue::Snapshot(value) => Rc::unwrap_or_clone(value),
        }
    }
}

struct ModelRow<'a, T> {
    id: u64,
    value: &'a T,
}

enum ModelRows<T> {
    Entries(Vec<Entry<T>>),
    Packed(PackedRows<T>),
}

struct PackedRows<T> {
    bytes: Arc<Vec<u8>>,
    decode: fn(&u8) -> &T,
    widen: fn(u8) -> T,
    encode: fn(&T) -> Option<u8>,
    exceptions: BTreeMap<usize, T>,
}

impl<T> PackedRows<T> {
    fn row(&self, index: usize) -> Option<ModelRow<'_, T>> {
        let byte = self.bytes.get(index)?;
        let value = self
            .exceptions
            .get(&index)
            .unwrap_or_else(|| (self.decode)(byte));
        Some(ModelRow {
            id: index as u64,
            value,
        })
    }

    fn needs_byte_write(&self, index: usize, value: &T) -> bool {
        (self.encode)(value).is_some_and(|byte| self.bytes[index] != byte)
    }

    fn make_writable(&mut self) -> Option<&mut Vec<u8>> {
        if Arc::get_mut(&mut self.bytes).is_none() {
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(self.bytes.len()).ok()?;
            bytes.extend_from_slice(&self.bytes);
            self.bytes = Arc::new(bytes);
        }
        Arc::get_mut(&mut self.bytes)
    }

    fn prepare_swap(&mut self, index: usize, next: &T) -> bool
    where
        T: PartialEq,
    {
        if !self.row(index).is_some_and(|row| row.value != next) {
            return false;
        }
        !self.needs_byte_write(index, next) || self.make_writable().is_some()
    }

    #[expect(
        clippy::expect_used,
        reason = "the packed row and its writable backing were prepared before notification"
    )]
    fn swap_prepared(&mut self, index: usize, next: &mut T) -> ModelRow<'_, T> {
        let byte = self.bytes[index];
        if let Some(encoded) = (self.encode)(next) {
            if encoded != byte {
                Arc::get_mut(&mut self.bytes).expect("prepared packed bytes")[index] = encoded;
            }
            *next = self
                .exceptions
                .remove(&index)
                .unwrap_or_else(|| (self.widen)(byte));
        } else {
            let value = self
                .exceptions
                .entry(index)
                .or_insert_with(|| (self.widen)(byte));
            std::mem::swap(next, value);
        }
        self.row(index).expect("prepared packed row")
    }
}

impl<T> ModelRows<T> {
    fn len(&self) -> usize {
        match self {
            Self::Entries(rows) => rows.len(),
            Self::Packed(rows) => rows.bytes.len(),
        }
    }

    fn get(&self, index: usize) -> Option<ModelRow<'_, T>> {
        match self {
            Self::Entries(rows) => rows.get(index).map(|row| ModelRow {
                id: row.id,
                value: &*row.value,
            }),
            Self::Packed(rows) => rows.row(index),
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "model iteration only visits existing rows"
    )]
    fn iter(&self) -> impl Iterator<Item = ModelRow<'_, T>> {
        let (entries, packed) = match self {
            Self::Entries(entries) => (entries.as_slice(), None),
            Self::Packed(rows) => (&[][..], Some(rows)),
        };
        entries
            .iter()
            .map(|row| ModelRow {
                id: row.id,
                value: &*row.value,
            })
            .chain(packed.into_iter().flat_map(|rows| {
                (0..rows.bytes.len()).map(|index| rows.row(index).expect("existing packed row"))
            }))
    }

    /// Structural list operations keep ordinary model semantics and preserve
    /// every row ID. The byte editing path never needs to expand the entries.
    fn entries_mut(&mut self) -> Option<&mut Vec<Entry<T>>> {
        if let Self::Packed(packed) = self {
            let mut rows = Vec::new();
            rows.try_reserve_exact(packed.bytes.len().saturating_add(1))
                .ok()?;
            for (index, &byte) in packed.bytes.iter().enumerate() {
                let value = packed
                    .exceptions
                    .remove(&index)
                    .unwrap_or_else(|| (packed.widen)(byte));
                rows.push(Entry::new(index as u64, value));
            }
            *self = Self::Entries(rows);
        }
        match self {
            Self::Entries(rows) => Some(rows),
            Self::Packed(_) => None,
        }
    }

    fn projected(&self, index: usize) -> Option<Entry<T>>
    where
        T: Clone,
    {
        match self {
            Self::Entries(rows) => rows.get(index).map(Entry::projected),
            Self::Packed(rows) => rows.row(index).map(|row| Entry {
                id: row.id,
                value: RowValue::Snapshot(Rc::new(row.value.clone())),
                projection: OnceCell::new(),
            }),
        }
    }
}

#[derive(Default)]
struct RowSignals {
    positions: TrackedRows<usize>,
    keys: Option<Box<TrackedRows<u64>>>,
}

struct TrackedRows<Key> {
    signals: BTreeMap<Key, ChangeSignal>,
    next_prune: usize,
}

impl<Key> Default for TrackedRows<Key> {
    fn default() -> Self {
        Self {
            signals: BTreeMap::new(),
            next_prune: 0,
        }
    }
}

impl<Key: Ord> TrackedRows<Key> {
    fn track(&mut self, key: Key) {
        if self.signals.len() >= self.next_prune && !self.signals.contains_key(&key) {
            self.signals.retain(|_, signal| signal.has_observers());
            self.next_prune = (self.signals.len() * 2).max(64);
        }
        self.signals.entry(key).or_default().track();
    }
}

type ProjectionDiff<T> = dyn Fn(usize, &T, &T) -> bool;
pub(crate) type RowObserver<T> = dyn Fn(RowKey, Option<&T>);
pub(crate) type RowKeyObserver = dyn Fn(RowKey);

enum ModelRowObserver<T> {
    Contents(Weak<RowObserver<T>>),
    Key(Weak<RowKeyObserver>),
}

struct RowProjection<T> {
    signal: Weak<ChangeSignal>,
    limit: usize,
    changed: Box<ProjectionDiff<T>>,
}

type TextField<T> = dyn Fn(&T) -> Option<&str>;

#[derive(Default)]
struct TextBucket {
    indices: BTreeSet<usize>,
    changed: ChangeSignal,
    folded: String,
}

struct TextColumn<T> {
    read: Box<TextField<T>>,
    keys: Vec<Option<String>>,
    buckets: BTreeMap<String, TextBucket>,
}

impl<T> TextColumn<T> {
    fn new(read: impl Fn(&T) -> Option<&str> + 'static, rows: &ModelRows<T>) -> Self {
        let mut column = Self {
            read: Box::new(read),
            keys: Vec::new(),
            buckets: BTreeMap::new(),
        };
        column.replace_suffix(0, rows);
        column
    }

    fn remove(&mut self, index: usize, key: &str) {
        if let Some(bucket) = self.buckets.get_mut(key) {
            bucket.indices.remove(&index);
            bucket.changed.notify();
            if bucket.indices.is_empty() && !bucket.changed.has_observers() {
                self.buckets.remove(key);
            }
        }
    }

    fn insert(&mut self, index: usize, key: &str) {
        let bucket = self.buckets.entry(key.to_owned()).or_default();
        if bucket.indices.is_empty() {
            bucket.folded = key.to_lowercase();
        }
        bucket.indices.insert(index);
        bucket.changed.notify();
    }

    fn replace_suffix(&mut self, start: usize, rows: &ModelRows<T>) {
        let start = start.min(self.keys.len()).min(rows.len());
        for (offset, key) in self.keys.split_off(start).into_iter().enumerate() {
            if let Some(key) = key {
                self.remove(start + offset, &key);
            }
        }
        crate::update_profile::model_work(rows.len() - start, 0);
        for (index, row) in rows.iter().enumerate().skip(start) {
            let key = (self.read)(row.value).map(str::to_owned);
            if let Some(key) = &key {
                self.insert(index, key);
            }
            self.keys.push(key);
        }
    }

    fn update(&mut self, index: usize, value: &T) {
        let new = (self.read)(value);
        if self.keys[index].as_deref() == new {
            // The selected row's other fields may have changed.
            if let Some(bucket) = new.and_then(|key| self.buckets.get(key)) {
                bucket.changed.notify();
            }
            return;
        }
        let old = std::mem::replace(&mut self.keys[index], new.map(str::to_owned));
        if let Some(old) = old {
            self.remove(index, &old);
        }
        if let Some(new) = new {
            self.insert(index, new);
        }
    }
}

// A repeated target (e.g. the current opponent) only needs a single hint.
#[derive(Default)]
struct LookupHint {
    path: String,
    revision: u64,
    position: Option<usize>,
    scanned: usize,
}

type StampedTranslation = ((u64, u64), Rc<crate::TranslationSample>);

struct ModelData<T> {
    translation: RefCell<Option<StampedTranslation>>,
    id: u64,
    origin: Option<VecModel<T>>,
    rows: RefCell<ModelRows<T>>,
    next_row: Cell<u64>,
    revision: Cell<u64>,
    edit_revision: Cell<u64>,
    lifetimes: RefCell<BTreeMap<u64, Rc<()>>>,
    count: ChangeSignal,
    structure: ChangeSignal,
    values: ChangeSignal,
    snapshot_edits: OnceCell<ChangeSignal>,
    row_signals: RefCell<RowSignals>,
    projections: RefCell<Vec<RowProjection<T>>>,
    row_observers: RefCell<Vec<ModelRowObserver<T>>>,
    text_columns: RefCell<BTreeMap<String, TextColumn<T>>>,
    lookup_hint: Cell<Option<Box<LookupHint>>>,
}

/// A shared UI-thread model with separately tracked row and length reads.
/// Cloning the handle shares its data and subscriptions.
pub struct VecModel<T>(Rc<ModelData<T>>, Option<fn(&T) -> T>);

/// Generated records and enum payloads can contain further live models.
#[doc(hidden)]
pub trait ReadOnlyRecord: Clone {
    fn make_read_only(&mut self);

    fn read_only_record(&self) -> Self {
        let mut row = self.clone();
        row.make_read_only();
        row
    }
}

impl<T> fmt::Debug for VecModel<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VecModel")
            .field("id", &self.0.id)
            .finish_non_exhaustive()
    }
}

impl<T> Clone for VecModel<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), self.1)
    }
}

impl<T> From<Vec<T>> for VecModel<T> {
    fn from(rows: Vec<T>) -> Self {
        Self::from_rows(ModelRows::Entries(
            rows.into_iter()
                .enumerate()
                .map(|(id, value)| Entry::new(id as u64, value))
                .collect(),
        ))
    }
}

impl<T> VecModel<T> {
    /// Share row identities and subscriptions without granting write access.
    /// As for projections, edits through this handle are rejected.
    pub fn read_only(&self) -> Self
    where
        T: Clone,
    {
        Self(self.0.clone(), self.1.or(Some(T::clone)))
    }

    /// Convert nested handles lazily when a row crosses the host boundary.
    #[doc(hidden)]
    pub fn read_only_records(&self) -> Self
    where
        T: ReadOnlyRecord,
    {
        Self(self.0.clone(), Some(T::read_only_record))
    }

    pub fn is_read_only(&self) -> bool {
        self.1.is_some() || self.0.origin.is_some()
    }

    fn with_row<R>(&self, row: &T, read: impl FnOnce(&T) -> R) -> R {
        match self.1 {
            Some(expose) => read(&expose(row)),
            None => read(row),
        }
    }

    fn from_rows(rows: ModelRows<T>) -> Self {
        let id = next_model_id();
        let next_row = rows.len() as u64;
        Self(
            Rc::new(ModelData {
                translation: Default::default(),
                id,
                origin: None,
                rows: RefCell::new(rows),
                next_row: Cell::new(next_row),
                revision: Cell::default(),
                edit_revision: Cell::default(),
                lifetimes: RefCell::default(),
                count: ChangeSignal::default(),
                structure: ChangeSignal::default(),
                values: ChangeSignal::default(),
                snapshot_edits: OnceCell::new(),
                row_signals: RefCell::default(),
                projections: RefCell::default(),
                row_observers: RefCell::default(),
                text_columns: RefCell::default(),
                lookup_hint: Cell::default(),
            }),
            None,
        )
    }
}

impl VecModel<i64> {
    pub(crate) fn from_packed_bytes(bytes: Arc<Vec<u8>>) -> Self {
        static INTS: [i64; 256] = {
            let mut values = [0; 256];
            let mut index = 0;
            while index < values.len() {
                values[index] = index as i64;
                index += 1;
            }
            values
        };
        Self::from_rows(ModelRows::Packed(PackedRows {
            bytes,
            decode: |byte| &INTS[usize::from(*byte)],
            widen: i64::from,
            encode: |integer| u8::try_from(*integer).ok(),
            exceptions: BTreeMap::new(),
        }))
    }

    /// A packed model returns shared immutable bytes only while all values
    /// are valid RGBA channels. Ordinary integer models use the row visitor.
    pub(crate) fn packed_bytes(&self) -> Option<Option<Arc<Vec<u8>>>> {
        match &*self.0.rows.borrow() {
            ModelRows::Entries(_) => None,
            ModelRows::Packed(rows) => Some(rows.exceptions.is_empty().then(|| rows.bytes.clone())),
        }
    }
}

impl<T> Default for VecModel<T> {
    fn default() -> Self {
        Self::from(Vec::new())
    }
}

impl<T> PartialEq for VecModel<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Eq for VecModel<T> {}

impl<T> VecModel<T> {
    pub(crate) fn is_shared(&self) -> bool {
        Rc::strong_count(&self.0) > 1
    }

    #[expect(
        clippy::expect_used,
        reason = "a new row must never reuse a row identity"
    )]
    fn entry(&self, value: T) -> Entry<T> {
        let id = self.0.next_row.get();
        self.0
            .next_row
            .set(id.checked_add(1).expect("model row identity exhausted"));
        Entry::new(id, value)
    }

    /// A stable identity that survives edits, inserts, removes of other rows, and sorting.
    pub fn row_key(&self, index: usize) -> Option<RowKey> {
        self.0.structure.track();
        self.row_key_untracked(index)
    }

    pub(crate) fn row_key_untracked(&self, index: usize) -> Option<RowKey> {
        self.0.rows.borrow().get(index).map(|entry| RowKey {
            model: self.0.id,
            row: entry.id,
            scope: 0,
        })
    }

    /// Find a record's current index by its stable identity.
    pub fn row_index(&self, key: RowKey) -> Option<usize> {
        self.0.structure.track();
        self.row_index_untracked(key)
    }

    pub(crate) fn row_index_untracked(&self, key: RowKey) -> Option<usize> {
        if key.model != self.0.id {
            return None;
        }
        self.0
            .rows
            .borrow()
            .iter()
            .position(|entry| entry.id == key.row)
    }

    pub(crate) fn visit_row_keys(&self, range: Range<usize>, mut visit: impl FnMut(RowKey)) {
        self.0.structure.track();
        let rows = self.0.rows.borrow();
        for index in range {
            if let Some(entry) = rows.get(index) {
                visit(RowKey {
                    model: self.0.id,
                    row: entry.id,
                    scope: 0,
                });
            }
        }
    }

    pub(crate) fn visit_row_data(&self, count: usize, visit: impl FnMut(usize, RowKey, &T)) {
        self.0.values.track();
        self.visit_rows_untracked(count, visit);
    }

    /// Borrow the rows after the caller has established the appropriate dependencies.
    pub(crate) fn visit_rows_untracked(
        &self,
        count: usize,
        mut visit: impl FnMut(usize, RowKey, &T),
    ) {
        for (index, entry) in self.0.rows.borrow().iter().take(count).enumerate() {
            let key = RowKey {
                model: self.0.id,
                row: entry.id,
                scope: 0,
            };
            self.with_row(entry.value, |value| visit(index, key, value));
        }
    }

    /// Locate a row after the caller has established the appropriate dependencies.
    pub(crate) fn position_untracked(
        &self,
        range: std::ops::Range<usize>,
        mut predicate: impl FnMut(&T) -> bool,
    ) -> Option<usize> {
        let rows = self.0.rows.borrow();
        if range.end > rows.len() {
            return None;
        }
        range
            .into_iter()
            .find(|&index| rows.get(index).is_some_and(|entry| predicate(entry.value)))
    }

    /// Check an editor's field against the identified row without watching other fields.
    #[doc(hidden)]
    pub fn row_matches(&self, index: usize, key: RowKey, matches: impl FnOnce(&T) -> bool) -> bool {
        key.model == self.0.id
            && self
                .0
                .rows
                .borrow()
                .get(index)
                .is_some_and(|entry| entry.id == key.row && self.with_row(entry.value, matches))
    }

    pub(crate) fn project_row_untracked<R>(
        &self,
        index: usize,
        project: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        self.0
            .rows
            .borrow()
            .get(index)
            .map(|entry| self.with_row(entry.value, project))
    }

    /// Subscribe to changes in the projected value of existing rows. The caller also tracks
    /// structure changes and keeps the returned signal alive for as long as it uses the projection.
    pub(crate) fn observe_projection<P: PartialEq>(
        &self,
        limit: usize,
        project: impl Fn(&T) -> P + 'static,
    ) -> Rc<ChangeSignal> {
        self.observe_projection_changes(limit, move |_, before, after| {
            project(before) != project(after)
        })
    }

    pub(crate) fn observe_projection_changes(
        &self,
        limit: usize,
        changed: impl Fn(usize, &T, &T) -> bool + 'static,
    ) -> Rc<ChangeSignal> {
        let signal = Rc::new(ChangeSignal::default());
        let mut projections = self.0.projections.borrow_mut();
        projections.retain(|projection| projection.signal.strong_count() != 0);
        projections.push(RowProjection {
            signal: Rc::downgrade(&signal),
            limit,
            changed: Box::new(changed),
        });
        signal
    }

    /// Observe row contents by stable key. Observers run while the model may be borrowed.
    pub(crate) fn observe_rows(&self, observer: &Rc<RowObserver<T>>) {
        self.register_row_observer(ModelRowObserver::Contents(Rc::downgrade(observer)));
    }

    pub(crate) fn observe_row_keys(&self, observer: &Rc<RowKeyObserver>) {
        self.register_row_observer(ModelRowObserver::Key(Rc::downgrade(observer)));
    }

    fn register_row_observer(&self, observer: ModelRowObserver<T>) {
        let mut observers = self.0.row_observers.borrow_mut();
        observers.retain(|observer| match observer {
            ModelRowObserver::Contents(contents) => contents.strong_count() != 0,
            ModelRowObserver::Key(key) => key.strong_count() != 0,
        });
        observers.push(observer);
    }

    fn row_changed(&self, id: u64, value: Option<&T>) {
        if let Some(keys) = &mut self.0.row_signals.borrow_mut().keys {
            if value.is_none() {
                if let Some(signal) = keys.signals.remove(&id) {
                    signal.notify();
                }
            } else if let Some(signal) = keys.signals.get(&id) {
                signal.notify();
            }
        }
        let key = RowKey {
            model: self.0.id,
            row: id,
            scope: 0,
        };
        self.0
            .row_observers
            .borrow_mut()
            .retain(|observer| match observer {
                ModelRowObserver::Contents(contents) => contents.upgrade().is_some_and(|notify| {
                    notify(key, value);
                    true
                }),
                ModelRowObserver::Key(observer) => observer.upgrade().is_some_and(|notify| {
                    notify(key);
                    true
                }),
            });
    }

    pub(crate) fn row_lifetime(&self, key: RowKey) -> RowLifetime {
        if let Some(origin) = &self.0.origin {
            return origin.row_lifetime(key);
        }
        let mut lifetimes = self.0.lifetimes.borrow_mut();
        RowLifetime(Some(Rc::downgrade(lifetimes.entry(key.row).or_default())))
    }

    pub(crate) fn structure_stamp(&self) -> (u64, u64) {
        self.0.structure.track();
        self.structure_stamp_untracked()
    }

    pub(crate) fn structure_stamp_untracked(&self) -> (u64, u64) {
        (self.0.id, self.0.revision.get())
    }

    /// Identify the exact model contents and order seen by an asynchronous edit.
    #[doc(hidden)]
    pub fn edit_stamp(&self) -> (u64, u64) {
        (self.0.id, self.0.edit_revision.get())
    }

    /// Publish after the corresponding row update, before scene collection.
    /// Changes to the model invalidate this hint without a second notification.
    pub fn set_translation_sample(&self, sample: Option<crate::TranslationSample>) {
        if self.is_read_only() {
            return;
        }
        self.0.translation.replace(
            sample
                .filter(|s| {
                    (0.0..=1.0).contains(&s.fraction)
                        && s.endpoints.len() == self.0.rows.borrow().len()
                })
                .map(|s| (self.edit_stamp(), Rc::new(s))),
        );
    }
    pub(crate) fn sampled_translation(&self) -> Option<Rc<crate::TranslationSample>> {
        let slot = self.0.translation.borrow();
        let (stamp, sample) = slot.as_ref()?;
        (*stamp == self.edit_stamp()).then(|| sample.clone())
    }

    pub(crate) fn weak_storage(&self) -> Weak<dyn std::any::Any>
    where
        T: 'static,
    {
        let storage: Rc<dyn std::any::Any> = self.0.clone();
        Rc::downgrade(&storage)
    }

    pub(crate) fn row_cache_identity(&self) -> (u64, Option<u64>) {
        // Read-only projections share the source model's row keys but each
        // snapshot has its own immutable contents and observer list.
        (
            self.0.id,
            self.0.origin.as_ref().map(|_| self.0.edit_revision.get()),
        )
    }

    /// A by-value projection should observe subsequent edits to nested
    /// lists that outlive it, without subscribing to temporary list lifetimes.
    pub(crate) fn snapshot_stamp(&self) -> (u64, u64) {
        if ChangeSignal::is_tracking() {
            self.0
                .snapshot_edits
                .get_or_init(ChangeSignal::changes_only)
                .track();
        }
        self.edit_stamp()
    }

    pub(crate) fn contents_stamp(&self) -> (u64, u64) {
        self.0.values.track();
        self.edit_stamp()
    }

    pub(crate) fn remember_revision(&self, revision: u64) -> Box<dyn Fn() -> bool>
    where
        T: 'static,
    {
        let model = Rc::downgrade(&self.0);
        Box::new(move || {
            model.upgrade().is_some_and(|model| {
                model.values.track();
                model.edit_revision.get() == revision
            })
        })
    }

    pub fn len(&self) -> usize {
        self.0.count.track();
        self.0.rows.borrow().len()
    }

    /// A DSL expression may hand us the only owner of a sampled list. Its
    /// source was observed when the snapshot was made. Subscribing to this
    /// temporary would dirty the current binding when the list is dropped.
    #[doc(hidden)]
    pub fn into_len(self) -> usize {
        if self.is_shared() {
            self.len()
        } else {
            self.0.rows.borrow().len()
        }
    }

    /// Inspect a bounded page without recording reactive dependencies.
    #[doc(hidden)]
    pub fn inspect_rows<R>(
        &self,
        offset: usize,
        limit: usize,
        mut map: impl FnMut(&T) -> R,
    ) -> (usize, Vec<R>) {
        let rows = self.0.rows.borrow();
        let items = (offset..rows.len())
            .take(limit)
            .filter_map(|index| rows.get(index).map(|row| row.value))
            .map(|row| self.with_row(row, &mut map))
            .collect();
        (rows.len(), items)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn push(&self, value: T) {
        if self.is_read_only() {
            return;
        }
        let index = {
            let mut rows = self.0.rows.borrow_mut();
            let index = rows.len();
            let Some(rows) = rows.entries_mut() else {
                return;
            };
            let entry = self.entry(value);
            self.row_changed(entry.id, Some(&entry.value));
            rows.push(entry);
            index
        };
        self.structure_changed(index, true);
    }

    /// Insert at a model index. An index beyond the end leaves the model unchanged.
    pub fn insert(&self, index: usize, value: T) -> bool {
        if self.is_read_only() {
            return false;
        }
        {
            let mut rows = self.0.rows.borrow_mut();
            if index > rows.len() {
                return false;
            }
            let Some(rows) = rows.entries_mut() else {
                return false;
            };
            let entry = self.entry(value);
            self.row_changed(entry.id, Some(&entry.value));
            rows.insert(index, entry);
        }
        self.structure_changed(index, true);
        true
    }

    pub fn remove(&self, index: usize) -> Option<T> {
        if self.is_read_only() {
            return None;
        }
        let removed = {
            let mut rows = self.0.rows.borrow_mut();
            if index >= rows.len() {
                return None;
            }
            rows.entries_mut()?.remove(index)
        };
        self.row_changed(removed.id, None);
        self.0.lifetimes.borrow_mut().remove(&removed.id);
        self.structure_changed(index, true);
        match removed.value {
            RowValue::Owned(value) => Some(value),
            RowValue::Snapshot(_) => None,
        }
    }

    /// Keep matching rows in source order and notify one structure change.
    /// Projected models are read-only.
    pub fn retain(&self, mut keep: impl FnMut(&T) -> bool) -> usize {
        if self.is_read_only() {
            return 0;
        }
        let remove = {
            let rows = self.0.rows.borrow();
            crate::update_profile::model_work(rows.len(), 0);
            rows.iter()
                .map(|entry| !keep(entry.value))
                .collect::<Vec<_>>()
        };
        let Some(first) = remove.iter().position(|&remove| remove) else {
            return 0;
        };
        let mut flags = remove.into_iter().skip(first);
        let removed = {
            let mut rows = self.0.rows.borrow_mut();
            let Some(rows) = rows.entries_mut() else {
                return 0;
            };
            rows.extract_if(first.., |_| flags.next().unwrap_or(false))
                .collect::<Vec<_>>()
        };
        for entry in &removed {
            self.0.lifetimes.borrow_mut().remove(&entry.id);
            self.row_changed(entry.id, None);
        }
        self.structure_changed(first, true);
        removed.len()
    }

    /// Remove every row in a single structure update, keeping the model handle.
    pub fn clear(&self) {
        if self.is_read_only() {
            return;
        }
        let removed = self.0.rows.replace(ModelRows::Entries(Vec::new()));
        if removed.len() == 0 {
            return;
        }
        for entry in removed.iter() {
            self.row_changed(entry.id, None);
        }
        self.0.lifetimes.borrow_mut().clear();
        self.structure_changed(0, true);
    }

    pub(crate) fn sorted_indices_untracked(
        &self,
        limit: usize,
        compare: impl FnMut(&T, &T) -> Comparison,
    ) -> Vec<usize> {
        self.projected_indices_untracked(limit, None, |_| true, Some(compare))
    }

    pub(crate) fn projected_indices_untracked(
        &self,
        limit: usize,
        base_order: Option<&[usize]>,
        include: impl Fn(&T) -> bool,
        compare: Option<impl FnMut(&T, &T) -> Comparison>,
    ) -> Vec<usize> {
        let rows = self.0.rows.borrow();
        // Never pass an unrestricted nested model to a host predicate or comparator.
        let exposed = self
            .1
            .map(|expose| rows.iter().map(|row| expose(row.value)).collect::<Vec<_>>());
        let value = |index| match &exposed {
            Some(values) => values.get(index),
            None => rows.get(index).map(|row| row.value),
        };
        let mut order: Vec<_> = (0..rows.len().min(limit))
            .map(|index| base_order.map_or(index, |order| order[index]))
            .filter(|&index| value(index).is_some_and(&include))
            .collect();
        if let Some(mut compare) = compare {
            order.sort_by(|&a, &b| match (value(a), value(b)) {
                (Some(a), Some(b)) => compare(a, b),
                _ => Comparison::Equal,
            });
        }
        order
    }

    /// Move a row to its final index without changing its key or lifetime.
    pub fn move_row(&self, from: usize, to: usize) -> bool {
        if self.is_read_only() {
            return false;
        }
        if from == to || from.max(to) >= self.len() {
            return false;
        }
        {
            let mut rows = self.0.rows.borrow_mut();
            let Some(rows) = rows.entries_mut() else {
                return false;
            };
            if from < to {
                rows[from..=to].rotate_left(1);
            } else {
                rows[to..=from].rotate_right(1);
            }
        }
        self.structure_changed(from.min(to), false);
        true
    }

    /// Stably reorder rows, retaining their keys and delegate lifetimes.
    pub fn sort_by(&self, compare: impl FnMut(&T, &T) -> Comparison) -> bool {
        if self.is_read_only() {
            return false;
        }
        let order = self.sorted_indices_untracked(usize::MAX, compare);
        let Some(first_changed) = order.iter().enumerate().position(|(new, old)| new != *old)
        else {
            return false;
        };
        {
            let mut rows = self.0.rows.borrow_mut();
            let Some(rows) = rows.entries_mut() else {
                return false;
            };
            let mut source: Vec<_> = rows.drain(first_changed..).map(Some).collect();
            #[expect(
                clippy::expect_used,
                reason = "the sort permutation contains each existing row index exactly once"
            )]
            rows.extend(order.into_iter().skip(first_changed).map(|index| {
                source[index - first_changed]
                    .take()
                    .expect("sort permutation contains each row once")
            }));
        }
        self.structure_changed(first_changed, false);
        true
    }

    fn structure_changed(&self, index: usize, count_changed: bool) {
        if !self.0.text_columns.borrow().is_empty() {
            let rows = self.0.rows.borrow();
            for column in self.0.text_columns.borrow_mut().values_mut() {
                column.replace_suffix(index, &rows);
            }
        }
        self.0.revision.set(self.0.revision.get().wrapping_add(1));
        // Notify readers before discarding signals for indices whose rows have shifted.
        let shifted = self
            .0
            .row_signals
            .borrow_mut()
            .positions
            .signals
            .split_off(&index);
        for signal in shifted.into_values() {
            signal.notify();
        }
        if count_changed {
            self.0.count.notify();
        }
        self.0.structure.notify();
        self.values_changed();
    }

    fn values_changed(&self) {
        self.0
            .edit_revision
            .set(self.0.edit_revision.get().wrapping_add(1));
        self.0.values.notify();
        if let Some(signal) = self.0.snapshot_edits.get() {
            signal.notify();
        }
    }
}

impl<T> VecModel<T> {
    /// Track the record's content and removal independently from its position.
    pub(crate) fn project_row_by_key<R>(
        &self,
        key: RowKey,
        hint: usize,
        project: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        if key.model != self.0.id {
            return None;
        }
        let rows = self.0.rows.borrow();
        let row = rows
            .get(hint)
            .filter(|row| row.id == key.row)
            .or_else(|| rows.iter().find(|row| row.id == key.row))?;
        if ChangeSignal::is_tracking() {
            self.0
                .row_signals
                .borrow_mut()
                .keys
                .get_or_insert_with(Box::default)
                .track(key.row);
        }
        Some(self.with_row(row.value, project))
    }

    pub(crate) fn project_row<R>(&self, index: usize, project: impl FnOnce(&T) -> R) -> Option<R> {
        self.map_row(index, |value| self.with_row(value, project))
    }

    fn map_row<R>(&self, index: usize, project: impl FnOnce(&T) -> R) -> Option<R> {
        let rows = self.0.rows.borrow();
        if let Some(entry) = rows.get(index) {
            if ChangeSignal::is_tracking() {
                self.0.row_signals.borrow_mut().positions.track(index);
            }
            Some(project(entry.value))
        } else {
            self.0.count.track();
            None
        }
    }
}

impl<T: Clone> VecModel<T> {
    pub(crate) fn visit_row_snapshots(&self, mut visit: impl FnMut(usize, RowKey, Rc<T>)) {
        self.0.values.track();
        let rows = self.0.rows.borrow();
        for (index, entry) in (0..rows.len()).filter_map(|i| rows.projected(i).map(|row| (i, row)))
        {
            let RowValue::Snapshot(snapshot) = entry.value else {
                unreachable!("a projected entry shares its immutable snapshot");
            };
            visit(
                index,
                RowKey {
                    model: self.0.id,
                    row: entry.id,
                    scope: 0,
                },
                snapshot,
            );
        }
    }

    /// A read-only projection that retains source keys and tracks predicate reads.
    pub fn filtered(&self, include: impl Fn(&T) -> bool) -> Self {
        self.project(include, None::<fn(&T, &T) -> Comparison>)
    }

    /// Evaluate a predicate against a snapshot and retain source row identities.
    #[doc(hidden)]
    pub fn try_filter_rows<E>(
        &self,
        mut include: impl FnMut(T) -> Result<bool, E>,
    ) -> Result<Self, E> {
        let mut indices = Vec::new();
        for (index, row) in self.snapshot().into_iter().enumerate() {
            if include(row)? {
                indices.push(index);
            }
        }
        Ok(self.project_indices(indices))
    }

    /// A read-only model projection. Reads track the source values and the rows keep their keys.
    fn project(
        &self,
        include: impl Fn(&T) -> bool,
        compare: Option<impl FnMut(&T, &T) -> Comparison>,
    ) -> Self {
        self.0.values.track();
        let indices = self.projected_indices_untracked(usize::MAX, None, include, compare);
        crate::update_profile::model_work(self.0.rows.borrow().len(), 0);
        self.project_indices(indices)
    }

    #[expect(
        clippy::expect_used,
        reason = "each projection needs a distinct snapshot revision"
    )]
    fn project_indices(&self, indices: Vec<usize>) -> Self {
        let rows = self.0.rows.borrow();
        let revision = NEXT_MODEL
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                (value < i64::MAX as u64).then(|| value + 1)
            })
            .expect("model projection revision exhausted")
            | (1 << 63);
        Self(
            Rc::new(ModelData {
                translation: Default::default(),
                id: self.0.id,
                origin: Some(self.0.origin.as_ref().unwrap_or(self).clone()),
                rows: RefCell::new(ModelRows::Entries(
                    indices
                        .into_iter()
                        .filter_map(|index| rows.projected(index))
                        .collect(),
                )),
                next_row: Cell::default(),
                revision: Cell::new(revision),
                edit_revision: Cell::new(revision),
                lifetimes: RefCell::default(),
                count: ChangeSignal::default(),
                structure: ChangeSignal::default(),
                values: ChangeSignal::default(),
                snapshot_edits: OnceCell::new(),
                row_signals: RefCell::default(),
                projections: RefCell::default(),
                row_observers: RefCell::default(),
                text_columns: RefCell::default(),
                lookup_hint: Cell::default(),
            }),
            self.1,
        )
    }

    #[doc(hidden)]
    pub fn filter_text(&self, query: &str, field: impl Fn(&T) -> Option<&str>) -> Self {
        let query = query.trim().to_lowercase();
        self.project(
            |row| field(row).is_some_and(|text| text.to_lowercase().contains(&query)),
            None::<fn(&T, &T) -> Comparison>,
        )
    }

    /// Project rows whose field exactly equals a key. The field spelling
    /// identifies the same generated accessor for the life of the model.
    #[doc(hidden)]
    pub fn lookup_text(
        &self,
        field: &str,
        key: &str,
        read: impl Fn(&T) -> Option<&str> + 'static,
    ) -> Self {
        if self.1.is_some() {
            return self.project(
                |row| read(row) == Some(key),
                None::<fn(&T, &T) -> Comparison>,
            );
        }
        let indices = {
            let mut columns = self.0.text_columns.borrow_mut();
            let column = columns
                .entry(field.to_owned())
                .or_insert_with(|| TextColumn::new(read, &self.0.rows.borrow()));
            if !column.buckets.contains_key(key) {
                column.buckets.retain(|_, bucket| {
                    !bucket.indices.is_empty() || bucket.changed.has_observers()
                });
            }
            let bucket = column.buckets.entry(key.to_owned()).or_default();
            bucket.changed.track();
            bucket.indices.iter().copied().collect()
        };
        self.project_indices(indices)
    }

    #[doc(hidden)]
    pub fn filter_text_indexed(
        &self,
        field: &str,
        query: &str,
        read: impl Fn(&T) -> Option<&str> + 'static,
    ) -> Self {
        if self.1.is_some() {
            return self.filter_text(query, read);
        }
        self.0.values.track();
        let query = query.trim().to_lowercase();
        let mut indices: Vec<usize> = {
            let mut columns = self.0.text_columns.borrow_mut();
            let column = columns
                .entry(field.to_owned())
                .or_insert_with(|| TextColumn::new(read, &self.0.rows.borrow()));
            column
                .buckets
                .values()
                .filter(|bucket| bucket.folded.contains(&query))
                .flat_map(|bucket| bucket.indices.iter().copied())
                .collect()
        };
        indices.sort_unstable();
        self.project_indices(indices)
    }

    #[doc(hidden)]
    pub fn sorted_text_indexed(
        &self,
        field: &str,
        descending: bool,
        read: impl Fn(&T) -> Option<&str> + 'static,
    ) -> Self {
        if self.1.is_some() {
            return self.sorted(descending, |a, b| match (read(a), read(b)) {
                (Some(a), Some(b)) => a.cmp(b),
                _ => Comparison::Equal,
            });
        }
        self.0.values.track();
        let indices = {
            let mut columns = self.0.text_columns.borrow_mut();
            let column = columns
                .entry(field.to_owned())
                .or_insert_with(|| TextColumn::new(read, &self.0.rows.borrow()));
            if column.keys.iter().any(Option::is_none) {
                return self.project(
                    |_| true,
                    Some(|a: &T, b: &T| {
                        let order = match ((column.read)(a), (column.read)(b)) {
                            (Some(a), Some(b)) => a.cmp(b),
                            _ => Comparison::Equal,
                        };
                        if descending { order.reverse() } else { order }
                    }),
                );
            }
            let mut indices = Vec::with_capacity(column.keys.len());
            if descending {
                for bucket in column.buckets.values().rev() {
                    indices.extend(bucket.indices.iter().copied());
                }
            } else {
                for bucket in column.buckets.values() {
                    indices.extend(bucket.indices.iter().copied());
                }
            }
            indices
        };
        self.project_indices(indices)
    }

    #[doc(hidden)]
    pub fn sorted(&self, descending: bool, mut compare: impl FnMut(&T, &T) -> Comparison) -> Self {
        self.project(
            |_| true,
            Some(|a: &T, b: &T| {
                let order = compare(a, b);
                if descending { order.reverse() } else { order }
            }),
        )
    }

    pub fn row(&self, index: usize) -> Option<T> {
        self.map_row(index, self.1.unwrap_or(T::clone))
    }

    /// Resolve a DSL model index with the same dependency tracking as a row read.
    #[doc(hidden)]
    pub fn row_at(&self, index: i64) -> Option<T> {
        self.row(usize::try_from(index).ok()?)
    }

    /// Consume an expression result, preserving positional (or missing-row)
    /// dependencies only when another owner can still edit this model.
    #[doc(hidden)]
    pub fn into_row_at(self, index: i64) -> Option<T> {
        if self.is_shared() {
            self.row_at(index)
        } else {
            self.project_row_untracked(usize::try_from(index).ok()?, T::clone)
        }
    }

    /// Read and sum a numeric projection of the rows before an exclusive index.
    #[doc(hidden)]
    pub fn sum_prefix(&self, end: i64, sign: i64, field: impl Fn(&T) -> f64) -> f64 {
        let end = usize::try_from(end.max(0)).unwrap_or(usize::MAX);
        let include = |value: &f64| {
            value.is_finite() && (sign == 0 || sign > 0 && *value > 0.0 || sign < 0 && *value < 0.0)
        };
        if self.0.origin.is_some() {
            // Projection creation already observes the source model. The
            // read-only result has no independent changes to observe.
            return self
                .0
                .rows
                .borrow()
                .iter()
                .take(end)
                .map(|row| self.with_row(row.value, &field))
                .filter(include)
                .sum();
        }
        (0..self.len().min(end))
            .filter_map(|index| self.project_row(index, &field))
            .filter(include)
            .sum()
    }

    /// Compute a finite minimum or maximum of a numeric projection.
    #[doc(hidden)]
    pub fn numeric_bound(&self, upper: bool, field: impl Fn(&T) -> f64) -> f64 {
        if self.0.origin.is_none() {
            self.0.values.track();
        }
        self.0
            .rows
            .borrow()
            .iter()
            .map(|row| self.with_row(row.value, &field))
            .filter(|value| value.is_finite())
            .reduce(|left, right| {
                if upper {
                    left.max(right)
                } else {
                    left.min(right)
                }
            })
            .unwrap_or(f64::NAN)
    }

    /// Return the first finite projected value closest to a finite target.
    #[doc(hidden)]
    pub fn nearest_index(&self, target: f64, field: impl Fn(&T) -> f64) -> i64 {
        if !target.is_finite() {
            return -1;
        }
        if self.0.origin.is_none() {
            self.0.values.track();
        }
        self.0
            .rows
            .borrow()
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let value = self.with_row(row.value, &field);
                value.is_finite().then_some((index, (value - target).abs()))
            })
            .min_by(|left, right| left.1.total_cmp(&right.1))
            .map_or(-1, |(index, _)| index as i64)
    }

    /// First exact match for a compiled field path. Reuse the same column as
    /// lookup_text without creating a projection or collecting duplicate rows.
    #[doc(hidden)]
    pub fn first_text_index(
        &self,
        field: &str,
        key: &str,
        read: impl Fn(&T) -> Option<&str> + 'static,
    ) -> i64 {
        let matches = |row: &T| read(row) == Some(key);
        if self.is_read_only() {
            return self.first_index(matches);
        }
        let len = self.0.rows.borrow().len();
        let tracking = ChangeSignal::is_tracking();
        let scan = || {
            if tracking {
                self.first_index(matches)
            } else {
                self.position_untracked(0..len, matches)
                    .map_or(-1, |i| i as i64)
            }
        };
        if len < 32 || !self.is_shared() {
            return scan();
        }
        let mut columns = self.0.text_columns.borrow_mut();
        let column = if let Some(column) = columns.get(field) {
            column
        } else {
            let mut hint = self.0.lookup_hint.take().unwrap_or_default();
            let revision = self.0.edit_revision.get();
            if hint.path != field {
                field.clone_into(&mut hint.path);
                hint.position = None;
                hint.scanned = 0;
            }
            // Reactive readers must observe the whole prefix, including
            // earlier rows that could become the new first match.
            if !tracking
                && revision == hint.revision
                && let Some(i) = hint.position
                && self.position_untracked(i..i + 1, matches).is_some()
            {
                self.0.lookup_hint.set(Some(hint));
                return i as i64;
            }
            // Charge actual visited rows, not calls. A one-off scan or an
            // inexpensive match near the front should not build a column.
            if hint.scanned < len.saturating_mul(64) {
                drop(columns);
                let index = scan();
                hint.revision = revision;
                hint.position = usize::try_from(index).ok();
                let visited = hint.position.map_or(len, |i| i + 1);
                hint.scanned = hint.scanned.saturating_add(visited);
                self.0.lookup_hint.set(Some(hint));
                return index;
            }
            columns
                .entry(field.to_owned())
                .or_insert_with(|| TextColumn::new(read, &self.0.rows.borrow()))
        };
        let Some(bucket) = column.buckets.get(key) else {
            // Misses can be unbounded (e.g. despawned IDs). Don't retain them.
            self.0.values.track();
            return -1;
        };
        bucket.changed.track();
        bucket.indices.first().map_or(-1, |&index| index as i64)
    }

    /// Find the first row matching a projection.
    #[doc(hidden)]
    pub fn first_index(&self, field: impl Fn(&T) -> bool) -> i64 {
        if self.0.origin.is_some() {
            return self
                .0
                .rows
                .borrow()
                .iter()
                .position(|row| self.with_row(row.value, &field))
                .map_or(-1, |index| index as i64);
        }
        (0..self.len())
            .find(|&index| self.project_row(index, &field).unwrap_or(false))
            .map_or(-1, |index| index as i64)
    }

    pub fn snapshot(&self) -> Vec<T> {
        self.0.values.track();
        self.snapshot_untracked()
    }

    /// By-value fields can be temporary ABI projections. Track future edits
    /// without invalidating the reader when the projection itself is dropped.
    #[doc(hidden)]
    pub fn snapshot_field(&self) -> Vec<T> {
        self.snapshot_stamp();
        self.snapshot_untracked()
    }

    /// Project an owned snapshot in one pass. As with snapshot_field, avoid
    /// tracking the lifetime of a temporary model created by a record literal.
    pub(crate) fn try_project_snapshot<U>(&self, map: impl Fn(&T) -> Option<U>) -> Option<Vec<U>> {
        self.snapshot_stamp();
        let rows = self.0.rows.borrow();
        let mut projected = Vec::with_capacity(rows.len());
        for row in rows.iter() {
            projected.push(self.with_row(row.value, &map)?);
        }
        Some(projected)
    }

    /// Copy rows that the caller has already sampled from the live model.
    #[doc(hidden)]
    pub fn snapshot_untracked(&self) -> Vec<T> {
        let rows = self.0.rows.borrow();
        crate::update_profile::model_work(0, rows.len());
        let copy = self.1.unwrap_or(T::clone);
        rows.iter().map(|entry| copy(entry.value)).collect()
    }

    /// Transfer an owned model's rows at a by-value boundary. A local
    /// record and its cloned field may both disappear before the binding
    /// returns. Track edits through surviving owners, not their lifetime.
    #[doc(hidden)]
    pub fn into_snapshot(self) -> Vec<T> {
        if self.1.is_some() {
            return self.snapshot_field();
        }
        match Rc::try_unwrap(self.0) {
            Ok(data) => match data.rows.into_inner() {
                ModelRows::Entries(rows) => rows.into_iter().map(Entry::into_value).collect(),
                ModelRows::Packed(rows) => (0..rows.bytes.len())
                    .filter_map(|i| rows.row(i).map(|row| row.value.clone()))
                    .collect(),
            },
            Err(data) => Self(data, self.1).snapshot_field(),
        }
    }

    /// Consume temporary rows without observing their lifetime as a dependency.
    /// Shared models keep the same tracked reads as ordinary row iteration.
    pub(crate) fn into_rows(self, limit: usize) -> impl Iterator<Item = Option<T>> {
        let (owned, packed, shared) = if self.1.is_some() {
            (None, None, Some(self))
        } else {
            match Rc::try_unwrap(self.0) {
                Ok(data) => match data.rows.into_inner() {
                    ModelRows::Entries(rows) => (Some(rows), None, None),
                    ModelRows::Packed(rows) => (None, Some(rows), None),
                },
                Err(data) => (None, None, Some(Self(data, self.1))),
            }
        };
        let len = shared.as_ref().map_or(0, |model| model.len().min(limit));
        owned
            .into_iter()
            .flatten()
            .take(limit)
            .map(|row| Some(row.into_value()))
            .chain(packed.into_iter().flat_map(move |rows| {
                (0..rows.bytes.len().min(limit))
                    .map(move |index| rows.row(index).map(|row| row.value.clone()))
            }))
            .chain((0..len).map(move |index| shared.as_ref()?.row(index)))
    }
}

/// A typed mutation of an existing model.
#[doc(hidden)]
pub enum ModelEdit<T> {
    Append(T),
    Insert(i64, T),
    Set(i64, T),
    Remove(i64),
    Move(i64, i64),
    Clear,
}

impl<T> ModelEdit<T> {
    pub fn try_map<U, E>(self, map: impl FnOnce(T) -> Result<U, E>) -> Result<ModelEdit<U>, E> {
        use ModelEdit::*;
        Ok(match self {
            Append(value) => Append(map(value)?),
            Insert(index, value) => Insert(index, map(value)?),
            Set(index, value) => Set(index, map(value)?),
            Remove(index) => Remove(index),
            Move(from, to) => Move(from, to),
            Clear => Clear,
        })
    }
}

impl<T: PartialEq> ModelEdit<T> {
    pub fn apply(self, model: &VecModel<T>) {
        let index = |index| usize::try_from(index).ok();
        match self {
            Self::Append(value) => model.push(value),
            Self::Insert(at, value) => {
                if let Some(at) = index(at) {
                    model.insert(at, value);
                }
            }
            Self::Set(at, value) => {
                if let Some(at) = index(at) {
                    model.set_row(at, value);
                }
            }
            Self::Remove(at) => {
                if let Some(at) = index(at) {
                    model.remove(at);
                }
            }
            Self::Move(from, to) => {
                if let (Some(from), Some(to)) = (index(from), index(to)) {
                    model.move_row(from, to);
                }
            }
            Self::Clear => model.clear(),
        }
    }
}

impl VecModel<String> {
    #[doc(hidden)]
    pub fn join(&self, separator: &str) -> String {
        self.0.values.track();
        let rows = self.0.rows.borrow();
        crate::update_profile::model_work(0, rows.len());
        let mut text = String::new();
        for (index, row) in rows.iter().enumerate() {
            if index != 0 {
                text.push_str(separator);
            }
            text.push_str(row.value);
        }
        text
    }
}

impl<T: PartialEq> VecModel<T> {
    /// Commit a value against the row and value observed by an editor.
    pub fn set_row_if_current(&self, index: usize, key: RowKey, expected: &T, value: T) -> bool {
        self.update_row_if_key(index, key, |current| (current == expected).then_some(value))
    }

    /// Update an identified record from its latest value. Returning None declines the edit.
    pub fn update_row_if_key(
        &self,
        index: usize,
        key: RowKey,
        update: impl FnOnce(&T) -> Option<T>,
    ) -> bool {
        if self.is_read_only() {
            return false;
        }
        let next = {
            let rows = self.0.rows.borrow();
            let Some(entry) = rows
                .get(index)
                .filter(|entry| key.model == self.0.id && entry.id == key.row)
            else {
                return false;
            };
            update(entry.value)
        };
        next.is_some_and(|value| self.set_row(index, value))
    }

    /// Replace one row. Returns false for an invalid index or equal value.
    pub fn set_row(&self, index: usize, value: T) -> bool {
        if self.is_read_only() {
            return false;
        }
        let mut value = value;
        let mut retired = Vec::new();
        let changed = {
            let mut rows = self.0.rows.borrow_mut();
            self.swap_row(index, &mut rows, &mut value, &mut retired)
        };
        if changed {
            self.values_changed();
        }
        changed
    }

    /// Publish a sorted, duplicate-free batch. Invalid indices do not mutate
    /// any rows. Per-field dependencies still use the original row identities,
    /// while whole-model subscribers see one edit revision for the batch.
    #[doc(hidden)]
    pub fn set_sorted_rows(&self, values: Vec<(usize, T)>) -> usize {
        if values.is_empty() || values.windows(2).any(|p| p[0].0 >= p[1].0) {
            return 0;
        }
        self.write_rows(self.edit_stamp(), values)
    }

    pub(crate) fn replace_rows_if_current(
        &self,
        stamp: (u64, u64),
        values: Vec<(usize, T)>,
    ) -> bool {
        self.write_rows(stamp, values) != 0
    }

    fn write_rows(&self, stamp: (u64, u64), mut values: Vec<(usize, T)>) -> usize {
        if self.is_read_only() {
            return 0;
        }
        if self.edit_stamp() != stamp {
            return 0;
        }
        let mut rows = self.0.rows.borrow_mut();
        if values.iter().any(|(index, _)| *index >= rows.len()) {
            return 0;
        }
        if let ModelRows::Packed(packed) = &mut *rows
            && values
                .iter()
                .any(|(index, value)| packed.needs_byte_write(*index, value))
            && packed.make_writable().is_none()
        {
            return 0;
        }
        let mut changed = 0;
        let mut retired = Vec::new();
        for (index, value) in &mut values {
            changed += usize::from(self.swap_row(*index, &mut rows, value, &mut retired));
        }
        drop(rows);
        if changed != 0 {
            self.values_changed();
        }
        changed
    }

    fn swap_row(
        &self,
        index: usize,
        rows: &mut ModelRows<T>,
        next: &mut T,
        retired: &mut Vec<Rc<T>>,
    ) -> bool {
        let row = match rows {
            ModelRows::Entries(rows) => {
                let Some(entry) = rows.get_mut(index) else {
                    return false;
                };
                let RowValue::Owned(value) = &mut entry.value else {
                    return false;
                };
                if value == next {
                    return false;
                }
                self.notify_projected_change(index, value, next);
                std::mem::swap(value, next);
                retired.extend(entry.projection.take());
                ModelRow {
                    id: entry.id,
                    value,
                }
            }
            ModelRows::Packed(rows) => {
                if !rows.prepare_swap(index, next) {
                    return false;
                }
                let Some(row) = rows.row(index) else {
                    return false;
                };
                self.notify_projected_change(index, row.value, next);
                rows.swap_prepared(index, next)
            }
        };
        for column in self.0.text_columns.borrow_mut().values_mut() {
            column.update(index, row.value);
        }
        self.row_changed(row.id, Some(row.value));
        if let Some(signal) = self.0.row_signals.borrow().positions.signals.get(&index) {
            signal.notify();
        }
        true
    }

    fn notify_projected_change(&self, index: usize, before: &T, after: &T) {
        self.0.projections.borrow_mut().retain(|projection| {
            let Some(signal) = projection.signal.upgrade() else {
                return false;
            };
            if index < projection.limit && (projection.changed)(index, before, after) {
                signal.notify();
            }
            true
        });
    }

    /// Compare the current values, independently of handle identity.
    pub fn values_eq(&self, other: &Self) -> bool {
        self.compare_values(other, |model| model.0.values.track())
    }

    /// Compare expression operands, tracking only models that can outlive
    /// the comparison and be changed by another owner.
    #[doc(hidden)]
    pub fn values_eq_owned(self, other: Self) -> bool {
        self.compare_values(&other, |model| {
            if model.is_shared() {
                model.0.values.track();
            }
        })
    }

    fn compare_values(&self, other: &Self, track: impl Fn(&Self)) -> bool {
        if self == other {
            return true;
        }
        track(self);
        track(other);
        self.0.rows.borrow().iter().map(|row| row.value).eq(other
            .0
            .rows
            .borrow()
            .iter()
            .map(|row| row.value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Property;
    use std::cell::Cell;

    #[test]
    fn repeated_key_queries_share_the_live_column_and_preserve_model_order() {
        let roster = VecModel::from((0..128).map(|i| (i.to_string(), i)).collect::<Vec<_>>());
        let reads = Rc::new(Cell::new(0));
        let find = |id: &str| {
            let reads = Rc::clone(&reads);
            roster.clone().first_text_index("id", id, move |row| {
                reads.set(reads.get() + 1);
                Some(&row.0)
            })
        };
        for _ in 0..128 {
            assert_eq!(find("127"), 127);
        }
        assert!(roster.0.text_columns.borrow().is_empty());
        assert!(reads.get() <= 256);
        assert!(roster.set_row(1, ("127".into(), 22)));
        assert_eq!(find("127"), 1);
        assert!(roster.set_row(1, ("1".into(), 1)));
        assert_eq!(find("127"), 127);
        for _ in 0..64 {
            assert_eq!(find("126"), 126);
            assert_eq!(find("127"), 127);
        }
        assert_eq!(find("127"), 127);
        assert_eq!(roster.0.text_columns.borrow().len(), 1);
        let after_build = reads.get();
        for id in 0..256 {
            assert_eq!(find(&id.to_string()), if id < 128 { id } else { -1 });
        }
        assert_eq!(reads.get(), after_build);
        assert_eq!(roster.0.text_columns.borrow()["id"].buckets.len(), 128);

        let selected = Property::default();
        let lookup = || roster.row_at(find("127"));
        assert_eq!(selected.get(lookup), Some(("127".into(), 127)));
        assert!(roster.set_row(1, ("127".into(), 22)));
        assert!(selected.is_dirty());
        assert_eq!(selected.get(lookup), Some(("127".into(), 22)));
        assert!(roster.move_row(127, 0));
        assert_eq!(selected.get(lookup), Some(("127".into(), 127)));
        assert_eq!(roster.lookup_text("id", "127", |row| Some(&row.0)).len(), 2);
        assert_eq!(roster.0.text_columns.borrow().len(), 1);
        roster.remove(0);
        assert_eq!(selected.get(lookup), Some(("127".into(), 22)));
        assert!(roster.set_row(1, ("gone".into(), 22)));
        assert_eq!(selected.get(lookup), None);
        roster.push(("127".into(), 33));
        assert_eq!(selected.get(lookup), Some(("127".into(), 33)));
    }

    #[test]
    fn consuming_dsl_queries_observe_the_source_and_skip_temporary_rows() {
        let source = VecModel::from(vec![2, 5]);
        let selected = Property::default();
        let missing = Property::default();
        let count = Property::default();
        let sampled = Property::default();
        assert_eq!(selected.get(|| source.clone().into_row_at(0)), Some(2));
        assert_eq!(missing.get(|| source.clone().into_row_at(2)), None);
        assert_eq!(count.get(|| source.clone().into_len()), 2);
        let query = || {
            let data = source.clone().into_snapshot();
            (
                VecModel::from(data.clone()).into_len(),
                VecModel::from(data.clone()).into_row_at(1),
                VecModel::from(data).into_row_at(3),
            )
        };
        assert_eq!(sampled.get(query), (2, Some(5), None));
        assert!(!sampled.is_dirty());
        assert!(source.set_row(1, 8));
        assert!(!selected.is_dirty() && !count.is_dirty() && !missing.is_dirty());
        assert!(sampled.is_dirty());
        assert_eq!(sampled.get(query), (2, Some(8), None));
        assert!(!sampled.is_dirty());
        source.push(9);
        assert!(count.is_dirty() && missing.is_dirty());
        assert_eq!(missing.get(|| source.clone().into_row_at(2)), Some(9));
        assert!(source.set_row(0, 11));
        assert!(selected.is_dirty());
    }

    #[test]
    fn read_only_handles_reject_all_edits_and_keep_tracking_the_owner() {
        let source = VecModel::from(vec![20, 10]);
        let view = source.read_only().clone();
        let key = view.row_key(0).unwrap();
        let before = source.edit_stamp();
        let observed = Property::default();
        assert_eq!(observed.get(|| view.row(0)), Some(20));
        view.push(0);
        assert!(!view.insert(0, 0));
        assert_eq!(view.remove(0), None);
        assert_eq!(
            view.retain(|_| panic!("read-only retain called predicate")),
            0
        );
        assert!(!view.move_row(0, 1));
        assert!(!view.sort_by(Ord::cmp));
        assert!(!view.set_row(0, 30));
        assert!(!view.set_row_if_current(0, key, &20, 30));
        assert!(!view.update_row_if_key(0, key, |_| panic!("read-only update ran")));
        view.clear();
        assert_eq!(source.edit_stamp(), before);
        assert_eq!(source.snapshot(), [20, 10]);
        assert!(!observed.is_dirty());
        assert!(source.set_row(0, 30));
        assert!(observed.is_dirty());
        assert_eq!(view.row_key(0), Some(key));
        assert_eq!(observed.get(|| view.row(0)), Some(30));
    }

    #[test]
    fn row_key_subscribers_survive_reorder_and_see_edits_and_removal() {
        let values = VecModel::from(vec![10, 20]);
        let key = values.row_key(0).unwrap();
        let binding = crate::Property::default();
        let read = || binding.get(|| values.project_row_by_key(key, 0, |value| *value));

        assert_eq!(read(), Some(10));
        assert!(values.move_row(0, 1));
        assert!(!binding.is_dirty());
        assert_eq!(read(), Some(10));

        assert!(values.update_row_if_key(1, key, |value| Some(*value + 1)));
        assert!(binding.is_dirty());
        assert_eq!(read(), Some(11));

        assert_eq!(values.remove(1), Some(11));
        assert!(binding.is_dirty());
        assert_eq!(read(), None);
    }

    #[test]
    fn clear_notifies_count_and_expires_rows_without_replacing_the_model() {
        let model = VecModel::from(vec!["first", "second"]);
        let count = Property::default();
        let alias = model.clone();
        let first = model.row_key(0).unwrap();
        let lifetime = model.row_lifetime(first);
        let (identity, _) = model.structure_stamp();
        assert_eq!(count.get(|| alias.len()), 2);
        ModelEdit::Clear.apply(&model);
        assert_eq!(count.get(|| alias.len()), 0);
        assert_eq!(model.structure_stamp().0, identity);
        let empty = model.edit_stamp();
        ModelEdit::Clear.apply(&model);
        assert_eq!(model.edit_stamp(), empty);
        ModelEdit::Append("again").apply(&alias);
        assert_eq!(count.get(|| model.len()), 1);
        assert_ne!(model.row_key(0), Some(first));
        assert!(!lifetime.is_live(first, &model, identity));
    }

    #[test]
    fn moving_rows_keeps_keys_and_invalidates_shifted_index_reads() {
        let model = VecModel::from(vec!['a', 'b', 'c', 'd']);
        let key = model.row_key(1).unwrap();
        let lifetime = model.row_lifetime(key);
        let second = Property::default();
        let last = Property::default();
        assert_eq!(second.get(|| model.row(1)), Some('b'));
        assert_eq!(last.get(|| model.row(3)), Some('d'));
        let before = model.contents_stamp();
        assert!(!model.move_row(1, 1));
        assert!(!model.move_row(1, 4));
        assert_eq!(before, model.contents_stamp());
        assert!(model.move_row(1, 3));
        assert_eq!(model.snapshot(), ['a', 'c', 'd', 'b']);
        assert_eq!(model.row_key(3), Some(key));
        assert!(lifetime.is_live(key, &model, model.structure_stamp().0));
        assert_eq!(second.get(|| model.row(1)), Some('c'));
        assert_eq!(last.get(|| model.row(3)), Some('b'));
        assert!(model.move_row(3, 1));
        assert_eq!(model.row_key(1), Some(key));
    }

    #[test]
    fn sorting_retains_stable_keys_and_invalidates_only_affected_reads() {
        let model = VecModel::from(vec![(0, 'a'), (2, 'b'), (1, 'c'), (2, 'd')]);
        let keys: Vec<_> = (0..4).map(|index| model.row_key(index).unwrap()).collect();
        let lifetime = model.row_lifetime(keys[2]);
        let len = Property::default();
        let first = Property::default();
        let second = Property::default();
        let count_reads = Cell::new(0);
        let prefix_reads = Cell::new(0);
        let count = || {
            len.get(|| {
                count_reads.set(count_reads.get() + 1);
                model.len()
            })
        };
        let prefix = || {
            first.get(|| {
                prefix_reads.set(prefix_reads.get() + 1);
                model.row(0)
            })
        };
        let row = || second.get(|| model.row(1));
        assert_eq!(
            (count(), prefix(), row()),
            (4, Some((0, 'a')), Some((2, 'b')))
        );
        assert!(model.sort_by(|a, b| a.0.cmp(&b.0)));
        assert_eq!(
            (count(), prefix(), row()),
            (4, Some((0, 'a')), Some((1, 'c')))
        );
        assert_eq!((count_reads.get(), prefix_reads.get()), (1, 1));
        assert_eq!(model.snapshot(), [(0, 'a'), (1, 'c'), (2, 'b'), (2, 'd')]);
        assert_eq!(model.row_key(1), Some(keys[2]));
        assert_eq!(model.row_key(2), Some(keys[1]));
        assert_eq!(model.row_key(3), Some(keys[3]));
        assert!(lifetime.is_live(keys[2], &model, model.structure_stamp().0));
        assert!(!model.sort_by(|a, b| a.0.cmp(&b.0)));
    }

    #[test]
    fn watched_model_rows_survive_pruning_and_detect_shifts() {
        use crate::property::watch_reads;

        let model = VecModel::from((0..128).collect::<Vec<_>>());
        watch_reads(|reads| {
            for index in 0..100 {
                assert_eq!(model.row(index), Some(index));
            }
            assert!(model.set_row(120, 0));
            assert!(!reads.changed());
            assert!(model.set_row(0, 120));
            assert!(reads.changed());
        });
        watch_reads(|reads| {
            assert_eq!(model.row(1), Some(1));
            assert_eq!(model.remove(0), Some(120));
            assert!(reads.changed());
        });
    }

    #[test]
    fn consuming_snapshot_tracks_only_models_with_a_live_owner() {
        let temporary = Property::default();
        assert_eq!(
            temporary.get(|| VecModel::from(vec![1]).into_snapshot()),
            [1]
        );
        assert!(!temporary.is_dirty());

        let shared = VecModel::from(vec![2]);
        let snapshot = Property::default();
        let read = || snapshot.get(|| shared.clone().into_snapshot());
        assert_eq!(read(), [2]);
        assert!(!snapshot.is_dirty());
        assert!(shared.set_row(0, 3));
        assert!(snapshot.is_dirty());
        assert_eq!(read(), [3]);
    }

    #[test]
    fn temporary_record_snapshots_settle_and_live_fields_still_track_edits() {
        for readonly in [false, true] {
            let copy = |model: &VecModel<i32>| {
                if readonly {
                    model.read_only()
                } else {
                    model.clone()
                }
                .into_snapshot()
            };
            let result = Property::default();
            // Generated code clones a list field before the local native
            // result is dropped, as in a skeleton returning result.joints.
            assert_eq!(
                result.get(|| {
                    let record = (VecModel::from(vec![1, 2]),);
                    copy(&record.0)
                }),
                [1, 2]
            );
            assert!(!result.is_dirty());
            assert_eq!(result.get(|| panic!("a snapshot expired")), [1, 2]);

            let active = Property::default();
            let rows = VecModel::from(vec![3]);
            let read = || active.get(|| copy(&rows));
            assert_eq!(read(), [3]);
            assert!(rows.set_row(0, 7));
            assert_eq!(read(), [7]);
            rows.push(9);
            assert_eq!(read(), [7, 9]);
            drop(rows);
            assert!(!active.is_dirty());
            assert_eq!(active.get(|| panic!("detached rows changed")), [7, 9]);
        }
    }

    #[test]
    fn consuming_bounded_rows_keeps_capture_dependencies_live() {
        let temporary = Property::default();
        assert_eq!(
            temporary.get(|| VecModel::from(vec![1, 2]).into_rows(1).collect::<Vec<_>>()),
            [Some(1)]
        );
        assert!(!temporary.is_dirty());

        let shared = VecModel::from(vec![3, 4]);
        let selection = Property::default();
        let read = || selection.get(|| shared.clone().into_rows(1).collect::<Vec<_>>());
        assert_eq!(read(), [Some(3)]);
        assert!(shared.set_row(1, 5));
        assert!(!selection.is_dirty());
        assert!(shared.set_row(0, 6));
        assert!(selection.is_dirty());
        assert_eq!(read(), [Some(6)]);
    }

    #[test]
    fn model_tracks_rows_length_and_snapshots_independently() {
        let model = VecModel::from(vec![10, 20, 30]);
        let count = Property::default();
        let second = Property::default();
        let missing = Property::default();
        let snapshot = Property::default();
        let reads = Cell::new(0);
        let len = || {
            count.get(|| {
                reads.set(reads.get() + 1);
                model.len()
            })
        };
        let row = || second.get(|| model.row(1));
        let tail = || missing.get(|| model.row(3));
        let values = || snapshot.get(|| model.snapshot());

        assert_eq!((len(), row(), tail()), (3, Some(20), None));
        assert_eq!(values(), [10, 20, 30]);
        assert!(model.set_row(0, 11));
        assert_eq!((len(), row()), (3, Some(20)));
        assert_eq!(reads.get(), 1);
        assert_eq!(values(), [11, 20, 30]);
        assert!(!model.set_row(0, 11));
        assert!(!model.set_row(9, 11));
        model.push(40);
        assert_eq!((len(), row(), tail()), (4, Some(20), Some(40)));
        assert!(model.insert(0, 5));
        assert_eq!((len(), row(), tail()), (5, Some(11), Some(30)));
        assert_eq!(model.remove(0), Some(5));
        assert_eq!((len(), row(), tail()), (4, Some(20), Some(40)));
    }
}
