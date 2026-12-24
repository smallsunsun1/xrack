//! The same public declaration compiles with Cargo and Bazel.
#[cfg(not(xrack_bazel))]
use xrack::XRackItem;
#[cfg(xrack_bazel)]
use xrack::XRackItem as _;
use xrack::{CustomItem, CustomItemContext, CustomItemEvent, EventResult, Length, Signal};
#[cfg(xrack_bazel)]
use xrack_macros::XRackItem;

#[derive(XRackItem)]
pub struct CodeEditor {
    #[property(in_out)]
    text: String,
    #[property]
    language: String,
    #[property]
    font_size: Length,
    #[signal]
    cursor_changed: Signal<(i32, i32)>,
}

impl CustomItem for CodeEditor {
    fn event_mut(&mut self, _: CustomItemContext<'_>, event: CustomItemEvent<'_>) -> EventResult {
        if !matches!(event, CustomItemEvent::Activate) {
            return EventResult::Reject;
        }
        assert_eq!(self.language, "rust");
        assert_eq!(self.font_size, Length(18.));
        self.text.push('!');
        self.language.clear(); // An input-only field cannot write to the owner.
        self.cursor_changed.emit(&(7, -2)).unwrap();
        EventResult::Accept
    }
}

impl CodeEditor {
    pub fn new() -> Self {
        Self {
            text: String::new(),
            language: String::new(),
            font_size: Length(0.),
            cursor_changed: Signal::new(),
        }
    }
}

#[test]
fn derive_preserves_property_modes_types_and_signal_arguments() {
    let source = CodeEditor::DECLARATION;
    for expected in [
        "in-out property <string> text;",
        "in property <string> language;",
        "in property <length> font-size;",
        "signal cursor-changed(arg0: int, arg1: int);",
    ] {
        assert!(source.contains(expected), "{source}");
    }
    let mut editor = CodeEditor::new();
    let fields = xrack::RecordValue::new(
        "input",
        [
            ("text".into(), xrack::Value::String("hello".into())),
            ("language".into(), xrack::Value::String("rust".into())),
            ("font-size".into(), xrack::Value::Length(Length(18.))),
        ]
        .into(),
    );
    assert!(editor.load_inputs(&fields));
    assert_eq!(editor.text, "hello");
    assert_eq!(editor.language, "rust");
    assert_eq!(editor.font_size, Length(18.));
    assert!(<i32 as xrack::WidgetValue>::decode(&xrack::Value::Int(i64::MAX)).is_none());
}
