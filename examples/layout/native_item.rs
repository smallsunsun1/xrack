use xrack_runtime::{
    Color, CustomItem, CustomItemContext, CustomItemData, CustomItemEvent, CustomItemRect,
    CustomItemRole, CustomItemUpdate, EventResult, PaintNode, PaintNodeContext, SliderRange,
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
    fn role(&self, _: CustomItemData<'_>) -> CustomItemRole {
        CustomItemRole::Slider(SliderRange::linear(0.0, 1.0, f64::from(self.level), 0.1))
    }

    fn measure(&self, _: CustomItemData<'_>, _: [f32; 2]) -> [f32; 2] {
        [100.0, 36.0]
    }

    fn baseline(&self, _: CustomItemData<'_>, size: [f32; 2]) -> f32 {
        size[1] * 0.7
    }

    fn update_paint_node(&self, ctx: PaintNodeContext<'_>, node: &mut PaintNode) {
        let bounds = ctx.bounds;
        let fill = CustomItemRect::new(0., 0., bounds.width * self.level, bounds.height);
        node.clear();
        node.fill(bounds, Color(0x30485fff));
        node.fill(fill, Color(0x44cc9aff));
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
            CustomItemEvent::SetValue(value) => self.level = value as f32,
            _ => return EventResult::Reject,
        }
        context.request_update(CustomItemUpdate::Paint);
        EventResult::Accept
    }
}
