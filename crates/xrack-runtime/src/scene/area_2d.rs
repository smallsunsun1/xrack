use std::rc::Rc;

use crate::{ItemMounts, MountedItem, Node, VecModel};

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Area2DContact {
    pub handle: i64,
    pub tag: Rc<str>,
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area2DSignal {
    Entered,
    Exited,
    Crossed,
}

impl Area2DSignal {
    pub fn name(self) -> &'static str {
        match self {
            Self::Entered => "area-entered",
            Self::Exited => "area-exited",
            Self::Crossed => "area-crossed",
        }
    }

    const fn bit(self) -> u8 {
        match self {
            Self::Entered => 1,
            Self::Exited => 2,
            Self::Crossed => 4,
        }
    }
}

type Area2DHandler = dyn Fn(Area2DSignal, &str, i64, f64);

pub(crate) struct Area2DListener {
    mask: u8,
    handler: Box<Area2DHandler>,
}

impl Node {
    #[doc(hidden)]
    pub fn observe_area_2d_occupancy(&self) {
        if let Some(owner) = self.mounted_item().and_then(MountedItem::owner) {
            owner.area_2d_occupancy.get_or_init(Default::default);
        }
    }

    #[doc(hidden)]
    pub fn listen_for_area_2d(
        &self,
        events: &[&str],
        handler: impl Fn(Area2DSignal, &str, i64) + 'static,
    ) {
        self.listen_for_area_2d_events(events, move |signal, tag, handle, _| {
            handler(signal, tag, handle);
        });
    }

    #[doc(hidden)]
    pub fn listen_for_area_2d_events(
        &self,
        events: &[&str],
        handler: impl Fn(Area2DSignal, &str, i64, f64) + 'static,
    ) {
        let Some(owner) = self.mounted_item().and_then(MountedItem::owner) else {
            return;
        };
        owner.area_2d.get_or_init(|| Area2DListener {
            mask: [
                Area2DSignal::Entered,
                Area2DSignal::Exited,
                Area2DSignal::Crossed,
            ]
            .into_iter()
            .filter(|event| events.contains(&event.name()))
            .fold(0, |mask, event| mask | event.bit()),
            handler: Box::new(handler),
        });
    }
}

impl MountedItem {
    #[doc(hidden)]
    pub fn observes_area_2d_crossings(&self) -> bool {
        self.owner().is_some_and(|owner| {
            owner
                .area_2d
                .get()
                .is_some_and(|listener| listener.mask & Area2DSignal::Crossed.bit() != 0)
        })
    }

    #[doc(hidden)]
    pub fn observes_area_2d_occupancy(&self) -> bool {
        self.owner()
            .is_some_and(|owner| owner.area_2d_occupancy.get().is_some())
    }

    #[doc(hidden)]
    pub fn publish_area_2d_occupancy(&self, contacts: Rc<[Area2DContact]>) -> bool {
        let Some(owner) = self.owner() else {
            return false;
        };
        let Some(occupancy) = owner.area_2d_occupancy.get() else {
            return false;
        };
        if occupancy.cached_value().unwrap_or_default() == contacts {
            return false;
        }
        occupancy.set(contacts);
        true
    }

    #[doc(hidden)]
    pub fn observes_area_2d(&self) -> bool {
        self.owner()
            .is_some_and(|owner| owner.area_2d.get().is_some())
    }

    #[doc(hidden)]
    pub fn deliver_area_2d(&self, signal: Area2DSignal, tag: &str, other: i64) -> bool {
        self.deliver_area_2d_event(signal, tag, other, 0.0)
    }

    #[doc(hidden)]
    pub fn deliver_area_2d_event(
        &self,
        signal: Area2DSignal,
        tag: &str,
        other: i64,
        fraction: f64,
    ) -> bool {
        let Some(owner) = self.owner() else {
            return false;
        };
        let Some(listener) = owner
            .area_2d
            .get()
            .filter(|listener| listener.mask & signal.bit() != 0)
        else {
            return false;
        };
        (listener.handler)(signal, tag, other, fraction);
        true
    }
}

impl ItemMounts {
    fn area_2d_occupancy(&self, slot: &str) -> Rc<[Area2DContact]> {
        self.item(slot).owner().map_or_else(Rc::default, |owner| {
            owner
                .area_2d_occupancy
                .get_or_init(Default::default)
                .get(Rc::default)
        })
    }

    #[doc(hidden)]
    pub fn area_2d_overlap_count(&self, slot: &str) -> i64 {
        i64::try_from(self.area_2d_occupancy(slot).len()).unwrap_or(i64::MAX)
    }

    #[doc(hidden)]
    pub fn area_2d_overlap_handles(&self, slot: &str) -> VecModel<i64> {
        self.area_2d_occupancy(slot)
            .iter()
            .map(|other| other.handle)
            .collect::<Vec<_>>()
            .into()
    }

    #[doc(hidden)]
    pub fn area_2d_overlap_tags(&self, slot: &str) -> VecModel<String> {
        self.area_2d_occupancy(slot)
            .iter()
            .map(|other| other.tag.to_string())
            .collect::<Vec<_>>()
            .into()
    }
}
