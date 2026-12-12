use std::rc::Rc;

use crate::{ColorScheme, LayoutDirection, Property};

/// Appearance and accessibility preferences supplied by the component's host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemAppearance {
    pub color_scheme: ColorScheme,
    pub layout_direction: LayoutDirection,
    pub increased_contrast: bool,
    pub reduce_motion: bool,
}

#[derive(Default)]
struct Values {
    color_scheme: Property<ColorScheme>,
    layout_direction: Property<LayoutDirection>,
    increased_contrast: Property<bool>,
    reduce_motion: Property<bool>,
}

/// Reactive appearance from one view or native window.
#[derive(Clone, Default)]
pub struct SystemAppearanceContext(Rc<Values>);

impl SystemAppearanceContext {
    pub fn update(&self, appearance: SystemAppearance) {
        self.update_traits(
            appearance.color_scheme,
            appearance.layout_direction,
            Some(appearance.increased_contrast),
        );
        self.set_reduce_motion(appearance.reduce_motion);
    }

    #[doc(hidden)]
    pub fn update_traits(
        &self,
        color_scheme: ColorScheme,
        layout_direction: LayoutDirection,
        increased_contrast: Option<bool>,
    ) {
        self.0.color_scheme.set_if_changed(color_scheme);
        self.0.layout_direction.set_if_changed(layout_direction);
        if let Some(contrast) = increased_contrast {
            self.0.increased_contrast.set_if_changed(contrast);
        }
    }

    #[doc(hidden)]
    pub fn set_reduce_motion(&self, reduce_motion: bool) {
        self.0.reduce_motion.set_if_changed(reduce_motion);
    }
}

/// Connection shared by a component, its globals and its descendants.
#[derive(Clone, Default)]
pub struct SystemAppearanceBinding(Rc<Property<SystemAppearanceContext>>);

impl SystemAppearanceBinding {
    pub fn set_context(&self, context: SystemAppearanceContext) {
        self.0
            .set_if_changed_by(context, |old, new| Rc::ptr_eq(&old.0, &new.0));
    }

    pub fn context(&self) -> SystemAppearanceContext {
        self.0.get(SystemAppearanceContext::default)
    }

    pub fn color_scheme(&self) -> ColorScheme {
        self.context().0.color_scheme.get(ColorScheme::default)
    }

    pub fn layout_direction(&self) -> LayoutDirection {
        self.context()
            .0
            .layout_direction
            .get(LayoutDirection::default)
    }

    pub fn increased_contrast(&self) -> bool {
        self.context().0.increased_contrast.get(|| false)
    }

    pub fn reduce_motion(&self) -> bool {
        self.context().0.reduce_motion.get(|| false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_settings_leave_a_theme_binding_clean() {
        let host = SystemAppearanceContext::default();
        let binding = SystemAppearanceBinding::default();
        binding.set_context(host.clone());
        let result = Property::default();
        let read = || result.get(|| binding.color_scheme());
        assert_eq!(read(), ColorScheme::System);

        host.set_reduce_motion(true);
        assert!(!result.is_dirty());
        host.update(SystemAppearance {
            color_scheme: ColorScheme::Dark,
            reduce_motion: true,
            ..SystemAppearance::default()
        });
        assert!(result.is_dirty());
        assert_eq!(read(), ColorScheme::Dark);
    }
}
