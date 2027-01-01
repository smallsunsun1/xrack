//! Enumerate dense masks and sparse extension fields in PropertyKey order.
//! Dynamic inspection and snapshot comparison never construct a mirror map.
use super::*;
use std::cmp::Ordering;

pub struct Entries<'a> {
    fields: &'a NodeProperties,
    common: u64,
    item: u64,
    sparse: &'a [Entry],
}

impl<'a> Entries<'a> {
    fn new(fields: &'a NodeProperties) -> Self {
        Self {
            fields,
            common: fields.common().mask(),
            item: fields.item.mask(),
            sparse: fields.sparse_entries(),
        }
    }

    #[inline]
    fn next_id(mask: u64, key: impl FnOnce(u32) -> Option<PropertyId>) -> Option<PropertyId> {
        if mask == 0 {
            None
        } else {
            key(mask.trailing_zeros())
        }
    }

    fn sparse_next(&mut self) -> Option<(PropertyKey<'a>, PropertyRef<'a>)> {
        let (entry, rest) = self.sparse.split_first()?;
        self.sparse = rest;
        Some((entry.key(), entry.read()))
    }
}

impl<'a> Iterator for Entries<'a> {
    type Item = (PropertyKey<'a>, PropertyRef<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        let common = Self::next_id(self.common, CommonProperties::key);
        let item = Self::next_id(self.item, |slot| self.fields.item.key(slot));
        let (id, from_common) = match (common, item) {
            (None, None) => return self.sparse_next(),
            (Some(c), None) => (c, true),
            (None, Some(i)) => (i, false),
            (Some(c), Some(i)) => (c.min(i), c < i),
        };
        let key = PropertyKey::from(id);
        if self.sparse.first().is_some_and(|other| other.key() < key) {
            return self.sparse_next();
        }
        let value = if from_common {
            let slot = self.common.trailing_zeros();
            self.common &= self.common - 1;
            self.fields.common().get(slot)?
        } else {
            let slot = self.item.trailing_zeros();
            self.item &= self.item - 1;
            self.fields.item.get(slot)?
        };
        Some((key, value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.sparse.len() + (self.common.count_ones() + self.item.count_ones()) as usize;
        (n, Some(n))
    }
}
impl ExactSizeIterator for Entries<'_> {}

pub struct Properties<'a>(Entries<'a>);

impl<'a> Iterator for Properties<'a> {
    type Item = (&'a str, PropertyRef<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(key, value)| (key.name(), value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}
impl ExactSizeIterator for Properties<'_> {}

impl<'a> IntoIterator for &'a NodeProperties {
    type Item = (&'a str, PropertyRef<'a>);
    type IntoIter = Properties<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl NodeProperties {
    pub fn entries(&self) -> Entries<'_> {
        Entries::new(self)
    }
    pub fn iter(&self) -> Properties<'_> {
        Properties(self.entries())
    }
    pub fn keys(&self) -> impl ExactSizeIterator<Item = &str> {
        self.iter().map(|(name, _)| name)
    }
    /// Visit inputs that have not already been proved identical by block
    /// identity, in the same order as a full merge. No temporary map.
    pub(crate) fn compare_pairs<'a>(
        &'a self,
        other: &'a Self,
        mut visit: impl FnMut(PropertyKey<'a>, Option<PropertyRef<'a>>, Option<PropertyRef<'a>>) -> bool,
    ) -> bool {
        let common_changes = if std::ptr::eq(self.common(), other.common()) {
            0
        } else {
            self.common().difference_mask(other.common())
        };
        let same_item = self.item.shared_with(&other.item);
        let same_sparse = std::ptr::eq(self.sparse_entries(), other.sparse_entries());
        // Distinct snapshots can still share every input. Avoid building
        // two merge iterators when the blocks have already proved equality.
        if common_changes == 0 && same_item && same_sparse {
            return true;
        }
        let (mut a, mut b) = (self.entries(), other.entries());
        a.common &= common_changes;
        b.common &= common_changes;
        if same_item {
            a.item = 0;
            b.item = 0;
        }
        if same_sparse {
            a.sparse = &[];
            b.sparse = &[];
        }
        let (mut left, mut right) = (a.next(), b.next());
        loop {
            let order = match (left, right) {
                (Some((k, _)), Some((j, _))) => k.cmp(&j),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => return true,
            };
            let keep = match (order, left, right) {
                (Ordering::Equal, Some((k, x)), Some((_, y))) => {
                    left = a.next();
                    right = b.next();
                    visit(k, Some(x), Some(y))
                }
                (Ordering::Less, Some((k, x)), _) => {
                    left = a.next();
                    visit(k, Some(x), None)
                }
                (Ordering::Greater, _, Some((k, y))) => {
                    right = b.next();
                    visit(k, None, Some(y))
                }
                _ => return false,
            };
            if !keep {
                return false;
            }
        }
    }
}
