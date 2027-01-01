use crate::ItemKind;
use crate::{
    ControlAction, InputMask, InputRoute, InputValidity, Node, SpinDecimal, combo_editable,
    decimal_separator, is_text_input, search_suggestion, spin_text_is_valid, text_input_value,
};
use std::cmp::Ordering;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputType {
    #[default]
    Text,
    Password,
    Number,
    Decimal,
    Search,
    Email,
    Url,
    Tel,
}

/// Native autofill hint for a single-line text editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum InputPurpose {
    #[default]
    Auto = 0,
    Username = 1,
    CurrentPassword = 2,
    NewPassword = 3,
    OneTimeCode = 4,
    Email = 5,
    Tel = 6,
    Name = 7,
    GivenName = 8,
    MiddleName = 9,
    FamilyName = 10,
    StreetAddress = 11,
    AddressLine1 = 12,
    AddressLine2 = 13,
    AddressCity = 14,
    AddressRegion = 15,
    PostalCode = 16,
    CountryName = 17,
    AddressSublocality = 18,
}

/// Native keyboard capitalization requested by a text editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardCapitalization {
    #[default]
    Auto,
    None,
    Words,
    Sentences,
    Characters,
}

/// Resolved keyboard preferences shared by native text editors.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyboardAssistance {
    pub capitalization: KeyboardCapitalization,
    pub correction: Option<bool>,
    pub spelling: Option<bool>,
}

impl KeyboardAssistance {
    pub const DISABLED: Self = Self {
        capitalization: KeyboardCapitalization::None,
        correction: Some(false),
        spelling: Some(false),
    };

    /// Encode the three preferences in the embedded editor ABI.
    pub fn native_code(self) -> u8 {
        let capitalization = match self.capitalization {
            KeyboardCapitalization::None | KeyboardCapitalization::Auto => 0,
            KeyboardCapitalization::Words => 1,
            KeyboardCapitalization::Sentences => 2,
            KeyboardCapitalization::Characters => 3,
        };
        let preference = |value| match value {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        capitalization | (preference(self.correction) << 2) | (preference(self.spelling) << 4)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ReturnKey {
    // Stable codes shared by the C, Kotlin and Swift editor bridges.
    #[default]
    Auto = 0,
    Next = 1,
    Done = 2,
    Go = 3,
    Send = 4,
    Search = 5,
    Previous = 6,
}

impl ReturnKey {
    /// Direction for focus traversal, with true indicating the previous editor.
    #[doc(hidden)]
    pub fn reverse_navigation(self) -> Option<bool> {
        match self {
            Self::Previous => Some(true),
            Self::Next => Some(false),
            _ => None,
        }
    }

    /// Offer Done at a form boundary instead of an unavailable direction.
    #[doc(hidden)]
    pub fn with_neighbors(self, [previous, next]: [bool; 2]) -> Self {
        match self {
            Self::Previous if !previous => Self::Done,
            Self::Next if !next => Self::Done,
            key => key,
        }
    }
}

#[doc(hidden)]
pub enum SearchInput {
    Edit(String),
    Submit(String),
    Select { text: String, changed: bool },
}

#[doc(hidden)]
pub enum SearchUpdate<'a> {
    SetText(&'a str),
    Edited(&'a str),
    Accepted(&'a str),
    Selected(&'a str),
    Triggered(&'a str),
}

impl SearchInput {
    /// Check the live field and preserve the query or suggestion from the input scene.
    #[doc(hidden)]
    pub fn try_from_control<E>(
        node: &Node,
        action: ControlAction,
        available: impl FnOnce() -> Result<bool, E>,
        editable: impl FnOnce() -> Result<bool, E>,
        current: impl FnOnce() -> Result<String, E>,
        result_query: impl FnOnce() -> Result<Option<String>, E>,
        suggestion: impl FnOnce(usize) -> Result<Option<String>, E>,
    ) -> Result<Option<Self>, E> {
        if !matches!(
            action,
            ControlAction::SubmitSearch | ControlAction::Select(_) | ControlAction::ClearSearch
        ) {
            return Ok(None);
        }
        crate::property::watch_reads(|reads| {
            if !available()? || reads.changed() {
                return Ok(None);
            }
            let shown = text_input_value(node);
            if action == ControlAction::SubmitSearch {
                let query = current()?;
                return Ok((query == shown && !reads.changed()).then_some(Self::Submit(query)));
            }
            if shown.is_empty()
                || node.boolean("read-only", false)
                || !editable()?
                || reads.changed()
                || current()? != shown
                || reads.changed()
            {
                return Ok(None);
            }
            if action == ControlAction::ClearSearch {
                return Ok(Some(Self::Edit(String::new())));
            }
            let ControlAction::Select(index) = action else {
                return Ok(None);
            };
            let Some(candidate) = search_suggestion(node, index) else {
                return Ok(None);
            };
            if result_query()?.is_some_and(|query| query != shown) || reads.changed() {
                return Ok(None);
            }
            let Some(text) = suggestion(index)? else {
                return Ok(None);
            };
            Ok(
                (text == candidate && !reads.changed()).then(|| Self::Select {
                    changed: text != shown,
                    text,
                }),
            )
        })
    }

    #[doc(hidden)]
    pub fn from_control(
        node: &Node,
        action: ControlAction,
        available: impl FnOnce() -> bool,
        editable: impl FnOnce() -> bool,
        current: impl FnOnce() -> String,
        result_query: impl FnOnce() -> Option<String>,
        suggestion: impl FnOnce(usize) -> Option<String>,
    ) -> Option<Self> {
        Self::try_from_control(
            node,
            action,
            || Ok::<_, std::convert::Infallible>(available()),
            || Ok(editable()),
            || Ok(current()),
            || Ok(result_query()),
            |index| Ok(suggestion(index)),
        )
        .unwrap_or_else(|error| match error {})
    }

    #[doc(hidden)]
    pub fn try_apply<E>(
        self,
        live: impl FnOnce() -> Result<bool, E>,
        mut apply: impl FnMut(SearchUpdate<'_>) -> Result<bool, E>,
    ) -> Result<bool, E> {
        match self {
            Self::Edit(text) => {
                if !apply(SearchUpdate::SetText(&text))? {
                    return Ok(false);
                }
                apply(SearchUpdate::Edited(&text))?;
                if live()? {
                    apply(SearchUpdate::Triggered(&text))?;
                }
            }
            Self::Submit(text) => {
                apply(SearchUpdate::Accepted(&text))?;
                apply(SearchUpdate::Triggered(&text))?;
            }
            Self::Select { text, changed } => {
                if changed {
                    if !apply(SearchUpdate::SetText(&text))? {
                        return Ok(false);
                    }
                    apply(SearchUpdate::Edited(&text))?;
                }
                apply(SearchUpdate::Selected(&text))?;
                apply(SearchUpdate::Triggered(&text))?;
            }
        }
        Ok(true)
    }

    #[doc(hidden)]
    pub fn apply(
        self,
        live: impl FnOnce() -> bool,
        mut apply: impl FnMut(SearchUpdate<'_>),
    ) -> bool {
        self.try_apply(
            || Ok::<_, std::convert::Infallible>(live()),
            |update| {
                apply(update);
                Ok(true)
            },
        )
        .unwrap_or_else(|error| match error {})
    }
}

impl Node {
    pub fn input_type(&self) -> InputType {
        match (self.kind, self.properties.get("input-type")) {
            (
                ItemKind::TextInput | ItemKind::LineEdit,
                Some(crate::PropertyRef::InputType(mode)),
            ) => *mode,
            (ItemKind::ComboBox, Some(crate::PropertyRef::InputType(mode)))
                if combo_editable(self) =>
            {
                *mode
            }
            _ => InputType::Text,
        }
    }

    pub fn input_purpose(&self) -> InputPurpose {
        match (self.kind, self.properties.get("input-purpose")) {
            (
                ItemKind::TextInput | ItemKind::LineEdit,
                Some(crate::PropertyRef::InputPurpose(purpose)),
            ) => *purpose,
            (ItemKind::ComboBox, Some(crate::PropertyRef::InputPurpose(purpose)))
                if combo_editable(self) =>
            {
                *purpose
            }
            _ => InputPurpose::Auto,
        }
    }

    /// Exclude both masked text and unmasked credential fields from
    /// inspection, surrounding-text hints and the touch magnifier.
    pub fn has_sensitive_input(&self) -> bool {
        self.is_password()
            || matches!(
                self.input_purpose(),
                InputPurpose::CurrentPassword
                    | InputPurpose::NewPassword
                    | InputPurpose::OneTimeCode
            )
    }

    pub fn keyboard_capitalization(&self) -> KeyboardCapitalization {
        match self.properties.get("keyboard-capitalization") {
            Some(crate::PropertyRef::KeyboardCapitalization(mode)) => *mode,
            _ => KeyboardCapitalization::Auto,
        }
    }

    #[doc(hidden)]
    pub fn keyboard_assistance(&self) -> KeyboardAssistance {
        let input = self.input_type();
        let purpose = self.input_purpose();
        if input == InputType::Password
            || matches!(
                purpose,
                InputPurpose::CurrentPassword
                    | InputPurpose::NewPassword
                    | InputPurpose::OneTimeCode
            )
        {
            return KeyboardAssistance::DISABLED;
        }
        let prose = purpose == InputPurpose::Auto
            && matches!(input, InputType::Text | InputType::Search)
            && !crate::is_spin_box(self.kind)
            && !matches!(
                self.cell_view().editor,
                Some(crate::TableCellEditor::Int | crate::TableCellEditor::Float)
            );
        let capitalization = match self.keyboard_capitalization() {
            KeyboardCapitalization::Auto if prose => KeyboardCapitalization::Sentences,
            KeyboardCapitalization::Auto => KeyboardCapitalization::None,
            requested => requested,
        };
        let preference = |name| match self.properties.get(name) {
            Some(crate::PropertyRef::Bool(enabled)) => Some(enabled),
            _ => (!prose).then_some(false),
        };
        KeyboardAssistance {
            capitalization,
            correction: preference("auto-correct"),
            spelling: preference("spell-check"),
        }
    }

    pub fn return_key(&self) -> ReturnKey {
        match (self.kind, self.properties.get("return-key")) {
            (
                ItemKind::TextInput | ItemKind::LineEdit,
                Some(crate::PropertyRef::ReturnKey(key)),
            ) => *key,
            (ItemKind::ComboBox, Some(crate::PropertyRef::ReturnKey(key)))
                if combo_editable(self) =>
            {
                *key
            }
            _ => ReturnKey::Auto,
        }
    }

    /// Whether to show the keyboard's previous and next field controls.
    pub fn keyboard_navigation(&self) -> bool {
        self.boolean(
            "keyboard-navigation",
            matches!(
                self.return_key(),
                ReturnKey::Next | ReturnKey::Previous | ReturnKey::Done
            ),
        )
    }

    /// Fallback after a successful submit if the handler did not move focus.
    #[doc(hidden)]
    pub fn dismiss_after_submit(&self) -> bool {
        match self.return_key() {
            ReturnKey::Send => false,
            ReturnKey::Auto => {
                crate::spin_editable(self)
                    || self.kind == ItemKind::SearchField
                    || matches!(
                        self.input_type(),
                        InputType::Number | InputType::Decimal | InputType::Tel | InputType::Search
                    )
            }
            _ => true,
        }
    }

    /// Check a proposed user edit, allowing incomplete numeric drafts.
    pub fn allows_text_edit(&self, text: &str) -> bool {
        self.allows_text_edit_with(
            text,
            self.input_type(),
            || decimal_separator(self),
            || self.int("maximum-length"),
        )
    }

    /// Check live text constraints against the draft displayed by the input scene.
    #[doc(hidden)]
    pub fn try_allows_text_edit_with<E>(
        &self,
        text: &str,
        mode: InputType,
        separator: impl FnOnce() -> Result<char, E>,
        maximum_length: impl FnOnce() -> Result<Option<i64>, E>,
    ) -> Result<bool, E> {
        if !self
            .text("input-mask")
            .filter(|mask| !mask.is_empty())
            .is_none_or(|mask| InputMask::parse(mask).is_some_and(|mask| mask.allows(text)))
            || !text_syntax_allows(text, mode, separator)?
        {
            return Ok(false);
        }
        let limit = maximum_length()?.and_then(|limit| usize::try_from(limit).ok());
        let length_allowed = limit.is_none_or(|limit| {
            let length = text.graphemes(true).count();
            // An external update can leave the value over its limit. Let edits repair it.
            length <= limit || length < text_input_value(self).graphemes(true).count()
        });
        Ok(length_allowed
            && self
                .text("input-pattern")
                .is_none_or(|pattern| crate::input_pattern::input_pattern_allows(pattern, text)))
    }

    #[doc(hidden)]
    pub fn allows_text_edit_with(
        &self,
        text: &str,
        mode: InputType,
        separator: impl FnOnce() -> char,
        maximum_length: impl FnOnce() -> Option<i64>,
    ) -> bool {
        self.try_allows_text_edit_with(
            text,
            mode,
            || Ok::<_, std::convert::Infallible>(separator()),
            || Ok(maximum_length()),
        )
        .unwrap_or_else(|error| match error {})
    }

    #[doc(hidden)]
    pub fn accepts_editor_update(&self, text: &str) -> bool {
        (is_text_input(self.kind) || combo_editable(self))
            && !self.boolean("read-only", false)
            && text_input_value(self) != text
            && self.allows_text_edit(text)
    }

    /// Reject an edit based on text replaced since the scene was prepared.
    #[doc(hidden)]
    pub fn try_prepare_text_edit<E>(
        &self,
        input: InputRoute<'_>,
        editable: impl FnOnce() -> Result<bool, E>,
        current: impl FnOnce() -> Result<String, E>,
        validate: impl FnOnce() -> Result<bool, E>,
    ) -> Result<bool, E> {
        if !input.try_available(editable)? {
            return Ok(false);
        }
        // Keep the draft read in the route's watch, outside its availability
        // watch. A linked table write checks its own field after reading history.
        if current()? != text_input_value(self) {
            return Ok(false);
        }
        input.try_available(validate)
    }

    #[doc(hidden)]
    pub fn prepare_text_edit(
        &self,
        input: InputRoute<'_>,
        editable: impl FnOnce() -> bool,
        current: impl FnOnce() -> String,
        validate: impl FnOnce() -> bool,
    ) -> bool {
        self.try_prepare_text_edit(
            input,
            || Ok::<_, std::convert::Infallible>(editable()),
            || Ok(current()),
            || Ok(validate()),
        )
        .unwrap_or_else(|error| match error {})
    }

    /// Check whether the current value can be submitted by an editor.
    pub fn accepts_text_submission(&self) -> bool {
        let text = text_input_value(self);
        self.text("input-mask")
            .filter(|mask| !mask.is_empty())
            .is_none_or(|mask| InputMask::parse(mask).is_some_and(|mask| mask.accepts(text)))
            && text_submission_is_valid(
                text,
                self.input_type(),
                || decimal_separator(self),
                || self.int("maximum-length"),
            )
            && self
                .text("input-pattern")
                .is_none_or(|pattern| crate::input_pattern_accepts(pattern, text))
    }
}

/// Validate a submitted value against the current editor bindings.
#[doc(hidden)]
pub fn try_text_submission_is_valid<E>(
    text: &str,
    mode: InputType,
    separator: impl FnOnce() -> Result<char, E>,
    maximum_length: impl FnOnce() -> Result<Option<i64>, E>,
) -> Result<bool, E> {
    if !text_syntax_allows(text, mode, separator)? {
        return Ok(false);
    }
    let limit = maximum_length()?.and_then(|limit| usize::try_from(limit).ok());
    Ok(
        limit.is_none_or(|limit| text.graphemes(true).nth(limit).is_none())
            && submission_has_value(text, mode),
    )
}

#[doc(hidden)]
pub fn text_submission_is_valid(
    text: &str,
    mode: InputType,
    separator: impl FnOnce() -> char,
    maximum_length: impl FnOnce() -> Option<i64>,
) -> bool {
    try_text_submission_is_valid(
        text,
        mode,
        || Ok::<_, std::convert::Infallible>(separator()),
        || Ok(maximum_length()),
    )
    .unwrap_or_else(|error| match error {})
}

/// Optional numeric limits for a single-line editor's submitted value.
#[doc(hidden)]
#[derive(Default)]
pub struct NumericTextLimits {
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub decimals: Option<i64>,
}

impl NumericTextLimits {
    fn allows(self, text: &str, mode: InputType, separator: char) -> bool {
        if let Some(places) = self
            .decimals
            .and_then(|places| usize::try_from(places).ok())
            && text
                .split_once(separator)
                .is_some_and(|(_, fraction)| fraction.len() > places)
        {
            return false;
        }
        if self.minimum.is_none() && self.maximum.is_none() {
            return true;
        }
        if mode == InputType::Number {
            // Compare the digits to the integral bounds before any float
            // conversion, so adjacent large integers remain distinct.
            let digits = text.trim_start_matches('0');
            let digits = if digits.is_empty() { "0" } else { digits };
            let compare = |bound: f64| {
                let bound = format!("{:.0}", bound.abs());
                digits
                    .len()
                    .cmp(&bound.len())
                    .then_with(|| digits.cmp(&bound))
            };
            return self.minimum.is_none_or(|minimum| {
                minimum.is_finite() && (minimum <= 0.0 || compare(minimum.ceil()) != Ordering::Less)
            }) && self.maximum.is_none_or(|maximum| {
                maximum.is_finite()
                    && maximum >= 0.0
                    && compare(maximum.floor()) != Ordering::Greater
            });
        }
        let Some(number) = SpinDecimal::parse(text, separator).map(SpinDecimal::get) else {
            return false;
        };
        self.minimum
            .is_none_or(|minimum| minimum.is_finite() && number >= minimum)
            && self
                .maximum
                .is_none_or(|maximum| maximum.is_finite() && number <= maximum)
    }
}

/// Evaluate final submission conditions in order, keeping later bindings lazy.
#[doc(hidden)]
pub fn try_text_submission_with<E>(
    text: &str,
    mode: InputType,
    separator: impl FnOnce() -> Result<char, E>,
    maximum_length: impl FnOnce() -> Result<Option<i64>, E>,
    minimum_length: impl FnOnce() -> Result<i64, E>,
    numeric_limits: impl FnOnce(InputType) -> Result<NumericTextLimits, E>,
    submit_when: impl FnOnce() -> Result<bool, E>,
) -> Result<bool, E> {
    try_text_submission_with_mask(
        text,
        mode,
        separator,
        maximum_length,
        minimum_length,
        numeric_limits,
        || Ok(String::new()),
        submit_when,
    )
}

#[doc(hidden)]
pub fn text_submission_with(
    text: &str,
    mode: InputType,
    separator: impl FnOnce() -> char,
    maximum_length: impl FnOnce() -> Option<i64>,
    minimum_length: impl FnOnce() -> i64,
    numeric_limits: impl FnOnce(InputType) -> NumericTextLimits,
    submit_when: impl FnOnce() -> bool,
) -> bool {
    try_text_submission_with(
        text,
        mode,
        || Ok::<_, std::convert::Infallible>(separator()),
        || Ok(maximum_length()),
        || Ok(minimum_length()),
        |mode| Ok(numeric_limits(mode)),
        || Ok(submit_when()),
    )
    .unwrap_or_else(|error| match error {})
}

pub fn try_text_submission_with_mask<E>(
    text: &str,
    mode: InputType,
    separator: impl FnOnce() -> Result<char, E>,
    maximum_length: impl FnOnce() -> Result<Option<i64>, E>,
    minimum_length: impl FnOnce() -> Result<i64, E>,
    numeric_limits: impl FnOnce(InputType) -> Result<NumericTextLimits, E>,
    mask: impl FnOnce() -> Result<String, E>,
    submit_when: impl FnOnce() -> Result<bool, E>,
) -> Result<bool, E> {
    let separator = if mode == InputType::Decimal {
        separator()?
    } else {
        '.'
    };
    if !try_text_submission_is_valid(text, mode, || Ok(separator), maximum_length)? {
        return Ok(false);
    }
    if !try_text_submission_limits(text, mode, separator, minimum_length, numeric_limits)? {
        return Ok(false);
    }
    let mask = mask()?;
    if !mask.is_empty() && !InputMask::parse(&mask).is_some_and(|pattern| pattern.accepts(text)) {
        return Ok(false);
    }
    submit_when()
}

fn submission_has_value(text: &str, mode: InputType) -> bool {
    !matches!(mode, InputType::Number | InputType::Decimal)
        || text.bytes().any(|byte| byte.is_ascii_digit())
}

fn try_text_submission_limits<E>(
    text: &str,
    mode: InputType,
    separator: char,
    minimum_length: impl FnOnce() -> Result<i64, E>,
    numeric_limits: impl FnOnce(InputType) -> Result<NumericTextLimits, E>,
) -> Result<bool, E> {
    let Ok(minimum) = usize::try_from(minimum_length()?.max(0)) else {
        return Ok(false);
    };
    if minimum > text.len() || text.graphemes(true).take(minimum).count() != minimum {
        return Ok(false);
    }
    if matches!(mode, InputType::Number | InputType::Decimal)
        && !numeric_limits(mode)?.allows(text, mode, separator)
    {
        return Ok(false);
    }
    Ok(true)
}

#[doc(hidden)]
pub fn text_submission_with_mask(
    text: &str,
    mode: InputType,
    separator: impl FnOnce() -> char,
    maximum_length: impl FnOnce() -> Option<i64>,
    minimum_length: impl FnOnce() -> i64,
    numeric_limits: impl FnOnce(InputType) -> NumericTextLimits,
    mask: impl FnOnce() -> String,
    submit_when: impl FnOnce() -> bool,
) -> bool {
    try_text_submission_with_mask(
        text,
        mode,
        || Ok::<_, std::convert::Infallible>(separator()),
        || Ok(maximum_length()),
        || Ok(minimum_length()),
        |mode| Ok(numeric_limits(mode)),
        || Ok(mask()),
        || Ok(submit_when()),
    )
    .unwrap_or_else(|error| match error {})
}

#[doc(hidden)]
pub fn try_text_input_validity<E>(
    text: &str,
    mode: InputType,
    separator: impl FnOnce() -> Result<char, E>,
    maximum_length: impl FnOnce() -> Result<Option<i64>, E>,
    minimum_length: impl FnOnce() -> Result<i64, E>,
    numeric_limits: impl FnOnce(InputType) -> Result<NumericTextLimits, E>,
    mask: impl FnOnce() -> Result<String, E>,
    pattern: impl FnOnce() -> Result<String, E>,
    submit_when: impl FnOnce() -> Result<bool, E>,
) -> Result<InputValidity, E> {
    let separator = if mode == InputType::Decimal {
        separator()?
    } else {
        '.'
    };
    if !text_syntax_allows(text, mode, || Ok(separator))?
        || maximum_length()?
            .and_then(|limit| usize::try_from(limit).ok())
            .is_some_and(|limit| text.graphemes(true).nth(limit).is_some())
    {
        return Ok(InputValidity::Invalid);
    }
    let mask = mask()?;
    let masked = if mask.is_empty() {
        InputValidity::Acceptable
    } else {
        InputMask::parse(&mask).map_or(InputValidity::Invalid, |mask| mask.validity(text))
    };
    if masked == InputValidity::Invalid {
        return Ok(InputValidity::Invalid);
    }
    let matched = crate::input_pattern::pattern_validity(&pattern()?, text);
    if matched == InputValidity::Invalid {
        return Ok(InputValidity::Invalid);
    }
    if masked == InputValidity::Acceptable
        && matched == InputValidity::Acceptable
        && submission_has_value(text, mode)
        && try_text_submission_limits(text, mode, separator, minimum_length, numeric_limits)?
        && submit_when()?
    {
        Ok(InputValidity::Acceptable)
    } else {
        Ok(InputValidity::Intermediate)
    }
}

#[doc(hidden)]
pub fn text_input_validity(
    text: &str,
    mode: InputType,
    separator: impl FnOnce() -> char,
    maximum_length: impl FnOnce() -> Option<i64>,
    minimum_length: impl FnOnce() -> i64,
    numeric_limits: impl FnOnce(InputType) -> NumericTextLimits,
    mask: impl FnOnce() -> String,
    pattern: impl FnOnce() -> String,
    submit_when: impl FnOnce() -> bool,
) -> InputValidity {
    try_text_input_validity(
        text,
        mode,
        || Ok::<_, std::convert::Infallible>(separator()),
        || Ok(maximum_length()),
        || Ok(minimum_length()),
        |mode| Ok(numeric_limits(mode)),
        || Ok(mask()),
        || Ok(pattern()),
        || Ok(submit_when()),
    )
    .unwrap_or_else(|error| match error {})
}

fn text_syntax_allows<E>(
    text: &str,
    mode: InputType,
    separator: impl FnOnce() -> Result<char, E>,
) -> Result<bool, E> {
    Ok(match mode {
        InputType::Number => text.bytes().all(|byte| byte.is_ascii_digit()),
        InputType::Decimal => spin_text_is_valid(text, Some(separator()?)),
        InputType::Text
        | InputType::Password
        | InputType::Search
        | InputType::Email
        | InputType::Url
        | InputType::Tel => true,
    })
}
