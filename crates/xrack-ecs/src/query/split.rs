use super::*;
// Tokio workers require owned inputs. Transfer the existing boxes, never
// the components themselves. Only shared readers need reference counting.
// The coordinator restores every column before propagating a worker panic.
pub(super) enum Loan {
    Unique(Box<dyn Erased>),
    Shared(Arc<Box<dyn Erased>>),
}
pub(crate) struct Partition {
    slots: Vec<Option<Loan>>,
    revision: u64,
}
impl Partition {
    pub fn borrow(&mut self, since: u64) -> Columns<'_> {
        Columns {
            source: Source::Split(&mut self.slots),
            since,
            revision: self.revision,
        }
    }
}

enum Uses {
    Writer(usize, usize),
    Readers(Vec<(usize, usize)>),
}
#[derive(Default)]
pub(crate) struct Split {
    columns: HashMap<TypeId, Uses>,
    layouts: Vec<(usize, bool)>,
}
impl Split {
    pub fn push(&mut self, access: &[Access]) -> bool {
        if access.iter().any(|a| {
            self.columns
                .get(&a.id)
                .is_some_and(|c| a.write || matches!(c, Uses::Writer(..)))
        }) {
            return false;
        }
        let index = self.layouts.len();
        self.layouts
            .push((access.len(), access.iter().any(|a| a.write)));
        for (slot, a) in access.iter().enumerate() {
            if a.write {
                self.columns.insert(a.id, Uses::Writer(index, slot));
            } else if let Uses::Readers(users) = self
                .columns
                .entry(a.id)
                .or_insert_with(|| Uses::Readers(Vec::new()))
            {
                users.push((index, slot));
            }
        }
        true
    }
    pub fn take(&self, world: &mut World) -> Vec<Partition> {
        let mut parts: Vec<_> = self
            .layouts
            .iter()
            .map(|&(width, writes)| Partition {
                slots: (0..width).map(|_| None).collect(),
                revision: if writes {
                    world.advance()
                } else {
                    world.revision
                },
            })
            .collect();
        for (id, users) in &self.columns {
            let Some(column) = world.columns.remove(id) else {
                continue;
            };
            match users {
                Uses::Writer(i, j) => parts[*i].slots[*j] = Some(Loan::Unique(column)),
                Uses::Readers(readers) => {
                    let shared = Arc::new(column);
                    for &(i, j) in readers {
                        parts[i].slots[j] = Some(Loan::Shared(shared.clone()));
                    }
                }
            }
        }
        parts
    }

    pub fn restore(&self, world: &mut World, parts: &mut [Partition]) {
        for (&id, users) in &self.columns {
            let value = match users {
                Uses::Writer(i, j) => match parts[*i].slots[*j].take() {
                    Some(Loan::Unique(column)) => Some(column),
                    None => None,
                    _ => unreachable!(),
                },
                Uses::Readers(readers) => {
                    let mut value = None;
                    for &(i, j) in readers {
                        if let Some(Loan::Shared(column)) = parts[i].slots[j].take() {
                            // Exactly the final owner returns the original box.
                            if let Some(column) = Arc::into_inner(column) {
                                value = Some(column);
                            }
                        }
                    }
                    value
                }
            };
            if let Some(value) = value {
                world.columns.insert(id, value);
            }
        }
    }
}
