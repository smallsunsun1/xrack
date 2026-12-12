use crate::{Length, Property};
use xrack_syntax::builtins::WindowGeometryProperty;

/// Geometry supplied by the host in window-local logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowGeometry {
    /// Width and height of the drawable area.
    pub size: [f64; 2],
    /// Native safe area in left, top, right, bottom order.
    pub safe_area: [f64; 4],
    /// Insets applied to the content, including any docked keyboard.
    pub content_insets: [f64; 4],
    /// The input area overlapping this view, in x, y, width, height order.
    pub keyboard: Option<[f64; 4]>,
}

impl WindowGeometry {
    pub fn content_size(self) -> [f64; 2] {
        let [left, top, right, bottom] = self.content_insets;
        [
            (self.size[0] - left - right).max(0.0),
            (self.size[1] - top - bottom).max(0.0),
        ]
    }
}

#[derive(Default)]
pub(super) struct WindowGeometryBinding {
    lengths: [Property<Length>; WindowGeometryProperty::KeyboardVisible as usize],
    keyboard_visible: Property<bool>,
}

impl WindowGeometryBinding {
    pub(super) fn length(&self, property: WindowGeometryProperty) -> Length {
        self.lengths
            .get(property as usize)
            .map_or(Length::default(), |value| value.get(Length::default))
    }

    pub(super) fn keyboard_visible(&self) -> bool {
        self.keyboard_visible.get(|| false)
    }

    pub(super) fn publish(&self, geometry: WindowGeometry) {
        let lengths = geometry
            .content_size()
            .into_iter()
            .chain(geometry.safe_area)
            .chain(geometry.keyboard.unwrap_or_default());
        for (property, value) in self.lengths.iter().zip(lengths) {
            property.set_if_changed(Length(value));
        }
        self.keyboard_visible
            .set_if_changed(geometry.keyboard.is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_keyboard_geometry_keeps_unrelated_safe_area_bindings_clean() {
        let binding = WindowGeometryBinding::default();
        let inset = Property::default();
        let content = Property::default();
        let top = || inset.get(|| binding.length(WindowGeometryProperty::SafeAreaTop));
        let height = || content.get(|| binding.length(WindowGeometryProperty::ContentHeight));
        let original = WindowGeometry {
            size: [360.0, 600.0],
            safe_area: [0.0, 20.0, 0.0, 12.0],
            content_insets: [0.0, 20.0, 0.0, 12.0],
            keyboard: None,
        };
        binding.publish(original);
        assert_eq!(top(), Length(20.0));
        assert_eq!(height(), Length(568.0));
        assert!(!binding.keyboard_visible());
        binding.publish(WindowGeometry {
            content_insets: [0.0, 20.0, 0.0, 200.0],
            keyboard: Some([0.0, 400.0, 360.0, 200.0]),
            ..original
        });
        assert!(!inset.is_dirty());
        assert!(content.is_dirty());
        assert!(binding.keyboard_visible());
        assert_eq!(height(), Length(380.0));
        binding.publish(original);
        assert!(!binding.keyboard_visible());
        assert_eq!(
            binding.length(WindowGeometryProperty::KeyboardHeight),
            Length(0.0)
        );
    }
}
