//! A self-contained control crate. The application only needs register().
use xrack::{
    Color, CustomItem, CustomItemContext, CustomItemData, CustomItemDrawing, CustomItemEvent,
    CustomItemRect, CustomItemRegistration, CustomItemUpdate, EventResult, PaintNode,
    PaintNodeContext,
};

use xrack::{Signal, ui::Property};
use xrack_macros::XRackItem;

/// Rust-only paint settings. They can be changed by the host without
/// creating DSL types or adding properties to the exported interface.
#[derive(Clone, Copy, PartialEq)]
pub struct MeterStyle {
    pub track: Color,
    pub disabled: Color,
    pub thickness: f32,
}

impl Default for MeterStyle {
    fn default() -> Self {
        Self {
            track: Color(0xd9e5e0ff),
            disabled: Color(0x929a98ff),
            thickness: 3.0,
        }
    }
}

#[derive(XRackItem)]
#[xrack(implementation = "editor.word-meter")]
pub struct WordMeter {
    #[property(local, paint)]
    style: Property<MeterStyle>,
    #[property]
    words: i64,
    #[property]
    characters: i64,
    #[property]
    goal: Property<i64>,
    #[property]
    accent: Color,
    #[property(accessible_name)]
    switch_name: String,
    #[property(accessible_description)]
    count_label: String,
    #[property(in_out)]
    show_characters: Property<bool>,
    #[signal]
    unit_changed: Signal<(bool, i64)>,
}

pub fn register() -> Result<CustomItemRegistration, String> {
    xrack::register_item(WordMeter::default)
}

impl Default for WordMeter {
    fn default() -> Self {
        Self {
            style: Property::default(),
            words: 0,
            characters: 0,
            goal: Property::new(0),
            accent: Color(0),
            switch_name: String::new(),
            count_label: String::new(),
            show_characters: Property::new(false),
            unit_changed: Signal::new(),
        }
    }
}

impl WordMeter {
    pub fn style(&self) -> Property<MeterStyle> {
        self.style.clone()
    }

    pub fn show_characters(&self) -> Property<bool> {
        self.show_characters.clone()
    }

    pub fn goal(&self) -> Property<i64> {
        self.goal.clone()
    }
}

impl CustomItem for WordMeter {
    fn role(&self, _: CustomItemData<'_>) -> xrack::CustomItemRole {
        xrack::CustomItemRole::Switch(self.show_characters.get())
    }

    fn measure(&self, _: CustomItemData<'_>, _: [f32; 2]) -> [f32; 2] {
        [188.0, 34.0]
    }

    fn update_effects(&self, _: CustomItemData<'_>, _: CustomItemData<'_>) -> CustomItemUpdate {
        CustomItemUpdate::Paint
    }

    fn update_paint_node(&self, cx: PaintNodeContext<'_>, paint: &mut PaintNode) {
        let style = self.style.get();
        let words = self.words;
        let characters = self.characters;
        let goal = self.goal.get().max(1);
        let accent = if cx.enabled {
            self.accent
        } else {
            style.disabled
        };
        let label = if !self.count_label.is_empty() {
            self.count_label.clone()
        } else if self.show_characters.get() {
            format!("{characters} characters")
        } else {
            format!("{words} / {goal} words")
        };
        let width = cx.bounds.width;
        let thickness = style.thickness.clamp(0.0, cx.bounds.height.max(0.0));
        let y = (cx.bounds.height - thickness - 1.0).max(0.0);
        let track = CustomItemRect::new(0.0, y, width, thickness);
        let fraction = (words as f32 / goal as f32).clamp(0.0, 1.0);
        let bar = CustomItemRect::new(0.0, y, width * fraction, thickness);
        // Tint changes should keep the geometry, text and prepared paths.
        if matches!(paint.drawings(), [
            CustomItemDrawing::Fill { bounds: old_track, .. },
            CustomItemDrawing::Fill { bounds: old_bar, .. },
            CustomItemDrawing::Text { text, .. },
        ] if *old_track == track && *old_bar == bar && text == &label)
        {
            paint.set_color(0, style.track);
            paint.set_color(1, accent);
            paint.set_color(2, accent);
            return;
        }
        paint.clear();
        paint.fill(track, style.track);
        paint.fill(bar, accent);
        paint.push(CustomItemDrawing::Text {
            origin: [0.0, 1.0],
            text: label,
            size: 14.0,
            color: accent,
        });
    }

    fn event_mut(&mut self, _cx: CustomItemContext<'_>, event: CustomItemEvent<'_>) -> EventResult {
        if !matches!(event, CustomItemEvent::Activate) {
            return EventResult::Reject;
        }
        if !self.show_characters.set(!self.show_characters.get()) {
            return EventResult::Reject;
        }
        let count = if self.show_characters.get() {
            self.characters
        } else {
            self.words
        };
        if self
            .unit_changed
            .emit(&(self.show_characters.get(), count))
            .is_err()
        {
            return EventResult::Reject;
        }
        EventResult::Accept
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack::XRackItem as _;
    #[test]
    fn rust_metadata_agrees_with_the_export() {
        assert_eq!(WordMeter::DECLARATION, include_str!("../ui/word-meter.xr"));
        let api = WordMeter::DESCRIPTOR;
        assert_eq!(api.name, "WordMeter");
        assert!(!WordMeter::DECLARATION.contains("style"));
        assert!(!api.properties.iter().any(|p| p.name == "style"));
        let show = api
            .properties
            .iter()
            .find(|field| field.name == "show-characters")
            .unwrap();
        assert!(show.reactive && show.writable);
        assert_eq!(show.ty, xrack::ItemValueType::Bool);
        assert_eq!(
            api.signals[0].arguments,
            &[xrack::ItemValueType::Bool, xrack::ItemValueType::Int]
        );
    }
}
