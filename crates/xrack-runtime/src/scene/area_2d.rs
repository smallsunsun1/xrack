use crate::{MountedItem, Node};

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area2DSignal {
    Entered,
    Exited,
}

impl Area2DSignal {
    pub fn name(self) -> &'static str {
        match self {
            Self::Entered => "area-entered",
            Self::Exited => "area-exited",
        }
    }

    const fn bit(self) -> u8 {
        match self {
            Self::Entered => 1,
            Self::Exited => 2,
        }
    }
}

type Area2DHandler = dyn Fn(Area2DSignal, &str, i64);

pub(crate) struct Area2DListener {
    mask: u8,
    handler: Box<Area2DHandler>,
}

impl Node {
    #[doc(hidden)]
    pub fn listen_for_area_2d(
        &self,
        events: &[&str],
        handler: impl Fn(Area2DSignal, &str, i64) + 'static,
    ) {
        let Some(owner) = self.mounted_item().and_then(MountedItem::owner) else {
            return;
        };
        owner.area_2d.get_or_init(|| Area2DListener {
            mask: [Area2DSignal::Entered, Area2DSignal::Exited]
                .into_iter()
                .filter(|event| events.contains(&event.name()))
                .fold(0, |mask, event| mask | event.bit()),
            handler: Box::new(handler),
        });
    }
}

impl MountedItem {
    #[doc(hidden)]
    pub fn observes_area_2d(&self) -> bool {
        self.owner()
            .is_some_and(|owner| owner.area_2d.get().is_some())
    }

    #[doc(hidden)]
    pub fn deliver_area_2d(&self, signal: Area2DSignal, tag: &str, other: i64) -> bool {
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
        (listener.handler)(signal, tag, other);
        true
    }
}
