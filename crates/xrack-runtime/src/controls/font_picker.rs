use crate::ItemKind;
use crate::PropertyId as Prop;
use crate::{
    ControlAction, Length, Node, TextHorizontalAlignment, TextOverflow, TextVerticalAlignment,
    TextWrap, combo_label, decimal_spin_value_after,
    picker::{PickerSession, append_picker_dialog},
    spin_value_after,
};

const FIELD: &str = "__font-picker-field";

/// A font selection expressed in logical pixels and CSS-style font weight.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub family: String,
    pub size: Length,
    pub weight: i64,
    pub italic: bool,
}

impl Font {
    #[doc(hidden)]
    pub fn finite_size(&self) -> Option<f32> {
        self.size
            .0
            .is_finite()
            .then(|| self.size.0.clamp(-1_000_000.0, 1_000_000.0) as f32)
    }
}

impl Default for Font {
    fn default() -> Self {
        Self {
            family: "sans-serif".into(),
            size: Length(16.0),
            weight: 400,
            italic: false,
        }
    }
}

#[doc(hidden)]
#[derive(Default)]
pub struct FontPopupState(PickerSession<Font>);

impl FontPopupState {
    pub fn close(&self) {
        self.0.close();
    }

    pub fn populate(&self, dialog: &mut Node, initial: impl FnOnce() -> Font) {
        self.try_populate(dialog, || Ok::<_, std::convert::Infallible>(initial()))
            .unwrap_or_else(|error| match error {});
    }

    pub fn try_populate<E>(
        &self,
        dialog: &mut Node,
        initial: impl FnOnce() -> Result<Font, E>,
    ) -> Result<(), E> {
        let Some(font) = self.0.try_begin(dialog, || {
            let mut font = initial()?;
            if font.family.trim().is_empty() {
                font.family = Font::default().family;
            }
            font.size.0 = if font.size.0.is_finite() {
                font.size.0.clamp(1.0, 512.0)
            } else {
                Font::default().size.0
            };
            font.weight = font.weight.clamp(1, 1000);
            Ok(font)
        })?
        else {
            return Ok(());
        };
        dialog.write_default_input(Prop::TITLE, || "Select font".to_owned());
        let mut body = Node::new("VerticalLayout", None);
        body.write_input(Prop::SPACING, Length(8.0));

        let mut family = Node::new("ComboBox", None);
        family.write_input(Prop::CURRENT_VALUE, font.family.clone());
        set_font_family_choices(&mut family, &[]);

        let mut size = Node::new("DoubleSpinBox", None);
        size.write_input(Prop::VALUE, font.size.0);
        size.write_input(Prop::MINIMUM, 1.0_f64);
        size.write_input(Prop::MAXIMUM, 512.0_f64);
        size.write_input("decimals", 1_i64);
        size.write_input(Prop::EDITABLE, true);

        let mut weight = Node::new("SpinBox", None);
        weight.write_input(Prop::VALUE, font.weight);
        weight.write_input(Prop::MINIMUM, 1_i64);
        weight.write_input(Prop::MAXIMUM, 1000_i64);
        weight.write_input(Prop::STEP_SIZE, 100_i64);
        weight.write_input(Prop::EDITABLE, true);

        let mut style = Node::new("ComboBox", None);
        style.write_input(Prop::MODEL, vec!["Regular".to_owned(), "Italic".to_owned()]);
        style.write_input(Prop::CURRENT_INDEX, i64::from(font.italic));

        for (field, label, mut control) in [
            ("family", "Family", family),
            ("size", "Size (px)", size),
            ("weight", "Weight", weight),
            ("style", "Style", style),
        ] {
            self.0.stamp(&mut control);
            control.write_input(FIELD, field.to_owned());
            control.write_input("accessible-name", label.to_owned());
            control.write_input(Prop::HORIZONTAL_STRETCH, 1.0_f64);
            let mut caption = Node::new("Text", None);
            caption.write_input(Prop::TEXT, label.to_owned());
            caption.write_input(Prop::WIDTH, Length(80.0));
            caption.write_input(Prop::VERTICAL_ALIGNMENT, TextVerticalAlignment::Center);
            let mut row = Node::new("HorizontalLayout", None);
            row.write_input(Prop::SPACING, Length(8.0));
            row.extend_children([caption, control]);
            body.push_child(row);
        }

        let mut preview = Node::new("Text", None);
        let sample = dialog.text("preview-text").unwrap_or("Aa Bb Cc 0123");
        preview.write_input(Prop::TEXT, sample.to_owned());
        preview.write_input("font", font);
        preview.write_input(Prop::HEIGHT, Length(82.0));
        preview.write_input(Prop::OVERFLOW, TextOverflow::Elide);
        preview.write_input(Prop::WRAP, TextWrap::NoWrap);
        preview.write_input("max-lines", 1_i64);
        preview.write_input(Prop::HORIZONTAL_ALIGNMENT, TextHorizontalAlignment::Center);
        preview.write_input(Prop::VERTICAL_ALIGNMENT, TextVerticalAlignment::Center);
        body.push_child(preview);
        append_picker_dialog(dialog, body, true);
        Ok(())
    }

    pub fn edit(&self, node: &Node, action: ControlAction) -> bool {
        let Some(mut font) = self.0.current(node) else {
            return false;
        };
        match (node.text(FIELD), action) {
            (Some("family"), ControlAction::Select(index))
                if node.text(Prop::CURRENT_VALUE) == Some(font.family.as_str()) =>
            {
                let Some(family) =
                    combo_label(node, index).filter(|family| **family != font.family)
                else {
                    return false;
                };
                font.family = family.into_owned();
            }
            (Some("size"), ControlAction::Spin(action))
                if node.number(Prop::VALUE) == Some(font.size.0) =>
            {
                let Some(size) = decimal_spin_value_after(node, action) else {
                    return false;
                };
                font.size = Length(size);
            }
            (Some("weight"), ControlAction::Spin(action))
                if node.int(Prop::VALUE) == Some(font.weight) =>
            {
                let Some(weight) = spin_value_after(node, action) else {
                    return false;
                };
                font.weight = weight;
            }
            (Some("style"), ControlAction::Select(index @ (0 | 1)))
                if node.int(Prop::CURRENT_INDEX) == Some(i64::from(font.italic))
                    && font.italic != (index == 1) =>
            {
                font.italic = index == 1;
            }
            _ => return false,
        }
        self.0.set(font);
        true
    }

    pub fn finish(&self, dialog: &Node) -> Option<Font> {
        self.finish_with_role(dialog, crate::DialogRole::Accept)
    }

    pub fn finish_with_role(&self, dialog: &Node, role: crate::DialogRole) -> Option<Font> {
        self.0.finish(dialog, role)
    }
}

pub fn is_font_family_choice(node: &Node) -> bool {
    node.kind == ItemKind::ComboBox && node.text(FIELD) == Some("family")
}

pub fn set_font_family_choices(node: &mut Node, available: &[String]) {
    let selected = node.text(Prop::CURRENT_VALUE).unwrap_or_default();
    let mut families = available.to_vec();
    if let Some(family) = families
        .iter_mut()
        .find(|family| family.eq_ignore_ascii_case(selected))
    {
        if family != selected {
            *family = selected.to_owned();
        }
    } else {
        families.insert(0, selected.to_owned());
    }
    node.write_input(Prop::MODEL, families);
}
