use super::{Interaction, Target};
use crate::{LayoutNode, Rect};
use std::sync::atomic::{AtomicI32, Ordering};
use xrack_runtime::{InputPurpose, InputType, Node, text_input_value};

#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum AutofillKind {
    Username = InputPurpose::Username as i32,
    CurrentPassword = InputPurpose::CurrentPassword as i32,
    NewPassword = InputPurpose::NewPassword as i32,
    OneTimeCode = InputPurpose::OneTimeCode as i32,
    Email = InputPurpose::Email as i32,
    Tel = InputPurpose::Tel as i32,
    Name = InputPurpose::Name as i32,
    GivenName = InputPurpose::GivenName as i32,
    MiddleName = InputPurpose::MiddleName as i32,
    FamilyName = InputPurpose::FamilyName as i32,
    StreetAddress = InputPurpose::StreetAddress as i32,
    AddressLine1 = InputPurpose::AddressLine1 as i32,
    AddressLine2 = InputPurpose::AddressLine2 as i32,
    AddressCity = InputPurpose::AddressCity as i32,
    AddressRegion = InputPurpose::AddressRegion as i32,
    PostalCode = InputPurpose::PostalCode as i32,
    CountryName = InputPurpose::CountryName as i32,
    AddressSublocality = InputPurpose::AddressSublocality as i32,
}

impl AutofillKind {
    pub fn for_node(node: &Node) -> Option<Self> {
        Some(match (node.input_purpose(), node.input_type()) {
            (InputPurpose::Username, _) => Self::Username,
            (InputPurpose::CurrentPassword, _) | (InputPurpose::Auto, InputType::Password) => {
                Self::CurrentPassword
            }
            (InputPurpose::NewPassword, _) => Self::NewPassword,
            (InputPurpose::OneTimeCode, _) => Self::OneTimeCode,
            (InputPurpose::Email, _) | (InputPurpose::Auto, InputType::Email) => Self::Email,
            (InputPurpose::Tel, _) | (InputPurpose::Auto, InputType::Tel) => Self::Tel,
            (InputPurpose::Name, _) => Self::Name,
            (InputPurpose::GivenName, _) => Self::GivenName,
            (InputPurpose::MiddleName, _) => Self::MiddleName,
            (InputPurpose::FamilyName, _) => Self::FamilyName,
            (InputPurpose::StreetAddress, _) => Self::StreetAddress,
            (InputPurpose::AddressLine1, _) => Self::AddressLine1,
            (InputPurpose::AddressLine2, _) => Self::AddressLine2,
            (InputPurpose::AddressCity, _) => Self::AddressCity,
            (InputPurpose::AddressRegion, _) => Self::AddressRegion,
            (InputPurpose::PostalCode, _) => Self::PostalCode,
            (InputPurpose::CountryName, _) => Self::CountryName,
            (InputPurpose::AddressSublocality, _) => Self::AddressSublocality,
            (InputPurpose::Auto, _) => return None,
        })
    }
}

#[doc(hidden)]
#[derive(PartialEq)]
pub struct AutofillField {
    pub id: i32,
    pub bounds: Rect,
    pub kind: AutofillKind,
    pub input_type: InputType,
    pub focused: bool,
    pub value: String,
}

struct Entry {
    id: i32,
    target: Target,
    kind: AutofillKind,
    input_type: InputType,
}

/// Identities published to a host autofill provider.
#[doc(hidden)]
#[derive(Default)]
pub struct AutofillForm {
    entries: Vec<Entry>,
}

impl AutofillForm {
    pub fn fields(
        &mut self,
        input: &Interaction,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Vec<AutofillField> {
        static NEXT_ID: AtomicI32 = AtomicI32::new(1);
        let previous = std::mem::take(&mut self.entries);
        let mut fields = Vec::new();
        for target in input.autofill_targets(scene, layout) {
            let Some((node, kind, bounds)) = eligible(&target, scene, layout) else {
                continue;
            };
            let input_type = node.input_type();
            let id = previous
                .iter()
                .find(|entry| {
                    entry.target == target && entry.kind == kind && entry.input_type == input_type
                })
                .map(|entry| entry.id)
                .or_else(|| {
                    NEXT_ID
                        .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
                        .ok()
                });
            let Some(id) = id else { continue };
            fields.push(AutofillField {
                id,
                bounds,
                kind,
                input_type,
                focused: input.focused.as_ref() == Some(&target),
                value: text_input_value(node).to_owned(),
            });
            self.entries.push(Entry {
                id,
                target,
                kind,
                input_type,
            });
        }
        fields
    }

    /// Resolve a provider's previous field id against the current scene.
    ///
    /// The platform picker may temporarily take window focus. The routed field
    /// must still be available in the same form when the values arrive.
    pub fn resolve(
        &mut self,
        id: i32,
        input: &Interaction,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<Target> {
        let index = self.entries.iter().position(|entry| entry.id == id)?;
        let entry = &self.entries[index];
        if input
            .autofill_targets(scene, layout)
            .contains(&entry.target)
            && eligible(&entry.target, scene, layout).is_some_and(|(node, kind, _)| {
                entry.kind == kind && entry.input_type == node.input_type()
            })
        {
            return Some(entry.target.clone());
        }
        self.entries.swap_remove(index);
        None
    }
}

fn eligible<'a>(
    target: &Target,
    scene: &'a Node,
    layout: &LayoutNode,
) -> Option<(&'a Node, AutofillKind, Rect)> {
    let node = target.node_in(scene)?;
    let kind = AutofillKind::for_node(node)?;
    let item = layout.at_path(&target.path)?;
    let bounds = item.window_bounds(item.clip_rect(item.bounds));
    (bounds.width > 0.0 && bounds.height > 0.0).then_some((node, kind, bounds))
}
