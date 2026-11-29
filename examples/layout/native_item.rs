use xrack_runtime::{
    Color, CustomItem, CustomItemContext, CustomItemData, CustomItemDrawing, CustomItemEvent,
    CustomItemRect, CustomItemUpdate, EventResult, KeyPhase,
};

pub struct Meter {
    level: f32,
}

impl Default for Meter {
    fn default() -> Self {
        Self { level: 0.25 }
    }
}

impl CustomItem for Meter {
    fn measure(&self, _: CustomItemData<'_>, _: [f32; 2]) -> [f32; 2] {
        [100.0, 36.0]
    }

    fn baseline(&self, _: CustomItemData<'_>, size: [f32; 2]) -> f32 {
        size[1] * 0.7
    }

    fn paint(&self, context: CustomItemContext<'_>, out: &mut Vec<CustomItemDrawing>) {
        let bounds = context.placement.bounds;
        out.push(CustomItemDrawing::Fill {
            bounds,
            color: Color(0x30485fff),
        });
        out.push(CustomItemDrawing::Fill {
            bounds: CustomItemRect::new(0.0, 0.0, bounds.width * self.level, bounds.height),
            color: Color(0x44cc9aff),
        });
    }

    fn event_mut(
        &mut self,
        context: CustomItemContext<'_>,
        event: CustomItemEvent<'_>,
    ) -> EventResult {
        match event {
            CustomItemEvent::Activate => {
                self.level = if self.level >= 1.0 {
                    0.0
                } else {
                    (self.level + 0.25).min(1.0)
                };
            }
            CustomItemEvent::Key(KeyPhase::Pressed, event) if event.key == "ArrowLeft" => {
                self.level = (self.level - 0.1).max(0.0);
            }
            CustomItemEvent::Key(KeyPhase::Pressed, event) if event.key == "ArrowRight" => {
                self.level = (self.level + 0.1).min(1.0);
            }
            _ => return EventResult::Reject,
        }
        context.request_update(CustomItemUpdate::Paint);
        EventResult::Accept
    }
}
