//! Build one static input path per control, in scene order. Instances own
//! their own routing. Picker interiors contribute extra paths for their slots.
use super::*;
use xrack_runtime::ControlBehavior as Behavior;
use xrack_syntax::property::PropertyId as Prop;

mod commands;
mod navigation;
mod popups;
mod selection;
mod values;
mod views;

impl<'a> Generator<'a> {
    pub(super) fn control_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        if element.kind() == OperationKind::Instance {
            return Ok(());
        }
        out.extend(self.control_arm(element, path)?);
        for (index, child) in static_children(element) {
            path.push(index);
            self.control_arms(child, path, out)?;
            path.pop();
        }
        Ok(())
    }

    fn control_available(
        &self,
        element: OperationRef<'a>,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let receiver = quote!(self);
        self.element_allows_routed_input(element, is_root, &TableProjection::for_input(&receiver))
    }

    fn control_arm(
        &self,
        element: OperationRef<'a>,
        path: &[usize],
    ) -> Result<TokenStream, String> {
        let kind = element.require_item_kind()?;
        let behavior = kind.behavior();
        let is_root = path.is_empty();
        let body = match behavior {
            Behavior::MultilineEntry if xrack_mlir::has_text_link_handler(element) => {
                let submit = self.text_submission_action(element)?;
                let link = self.text_link_action(element)?;
                quote!({ if action == ::xrack_runtime::ControlAction::ValidateTextSubmission { #submit } else { #link } })
            }
            Behavior::TextEntry | Behavior::MultilineEntry => {
                self.text_submission_action(element)?
            }
            Behavior::Expander => self.expander_action(element)?,
            Behavior::Switch => quote!(
                matches!(action, ::xrack_runtime::ControlAction::SetSwitch(_))
                    && self.__dispatch_path(path, "clicked", input)
            ),
            Behavior::StyledText if xrack_mlir::has_text_link_handler(element) => {
                self.text_link_action(element)?
            }
            Behavior::MenuItem | Behavior::PushButton | Behavior::Shortcut
                if action_ref(element).is_some() =>
            {
                self.linked_action(element, behavior)?
            }
            Behavior::Shortcut => self.shortcut_action(element)?,
            Behavior::MenuItem => self.menu_item_action(element, is_root)?,
            Behavior::Dialog => self.dialog_action(element)?,
            Behavior::Drawer => self.drawer_action(element)?,
            Behavior::ComboPopup if scene_children(element).next().is_some() => quote!(
                action == ::xrack_runtime::ControlAction::Popup(false)
                    && node.dismiss_combo_surface(input)
            ),
            Behavior::Popup => self.popup_action(element)?,
            Behavior::SwipeDelegate => self.swipe_delegate_action(element)?,
            Behavior::SpinBox | Behavior::DoubleSpinBox => {
                self.spin_action(element, behavior, is_root)?
            }
            Behavior::TreeView => {
                let method = tree_input_method(element_key(element)?);
                quote!(self.#method(node, input))
            }
            Behavior::TableSelection => self.table_action(element)?,
            Behavior::ListSelection => self.list_action(element, kind, is_root)?,
            Behavior::RadioButton | Behavior::PushButton if radio_group_ref(element).is_some() => {
                self.radio_option_action(element, kind)?
            }
            Behavior::RadioGroup | Behavior::TabGroup | Behavior::SwipeView => {
                self.group_action(element, behavior)?
            }
            Behavior::SearchField => {
                let control = search_method(element_key(element)?, "control");
                quote!(self.#control(node, action, input))
            }
            Behavior::DelayButton => self.delay_button_action(element, is_root)?,
            Behavior::WheelSelection => self.wheel_action(element, is_root)?,
            Behavior::CalendarSelection => self.calendar_action(element, kind)?,
            Behavior::TimePicker => return self.time_picker_arms(element, path),
            Behavior::TimePickerPopup
            | Behavior::DatePickerPopup
            | Behavior::ColorPickerPopup
            | Behavior::FontPickerPopup => return self.picker_arms(element, kind, path),
            Behavior::ComboBox => {
                let body = self.combo_actions(element, is_root)?;
                quote!({ #body })
            }
            Behavior::IndexedSelection => self.indexed_selection_action(element, is_root)?,
            Behavior::StackView => self.stack_back_action(element)?,
            _ => return Ok(TokenStream::new()),
        };
        Ok(quote!([#(#path),*] => #body,))
    }
}
