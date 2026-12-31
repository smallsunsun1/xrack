use super::text::TextActions;
use crate::{UserEvent, desktop::WindowEvents, keyboard::KeyEvent};
use objc2::{
    ClassType, DeclaredClass, declare_class, msg_send, msg_send_id,
    mutability::MainThreadOnly,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_foundation::{
    CGPoint, CGRect, CGSize, MainThreadMarker, NSArray, NSRange, NSSet, NSString, NSUndoManager,
};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIKey, UIKeyModifierFlags, UIKeyboardHIDUsage, UIPress,
    UIPressesEvent, UITextField, UITextInput, UITextPosition, UITextRange, UITextView, UIView,
};
use std::{cell::RefCell, rc::Rc};
use winit::{
    event::ElementState,
    keyboard::{Key, ModifiersState, NamedKey},
    window::Window,
};

use xrack_runtime::TextCommand;

pub(crate) struct KeyboardInput(Retained<ControlResponder>);

impl KeyboardInput {
    pub(crate) fn new(window: &Window, events: WindowEvents) -> Option<Self> {
        let view = super::view(window)?;
        let mtm = MainThreadMarker::new()?;
        let allocated = mtm.alloc::<ControlResponder>().set_ivars(events);
        // SAFETY: Initialize a main-thread UIView subclass with its Rust ivars.
        let responder: Retained<ControlResponder> = unsafe { msg_send_id![super(allocated), init] };
        // SAFETY: This view receives hardware keys while controls have logical focus.
        unsafe {
            responder.setFrame(CGRect::new(CGPoint::ZERO, CGSize::new(1.0, 1.0)));
            responder.setAlpha(0.02);
            responder.setIsAccessibilityElement(false);
            view.addSubview(&responder);
        }
        Some(Self(responder))
    }

    pub(crate) fn focus(&self, active: bool) {
        // SAFETY: WindowState and the responder belong to the UIKit main thread.
        unsafe {
            if active && !self.0.isFirstResponder() {
                self.0.becomeFirstResponder();
            } else if !active && self.0.isFirstResponder() {
                self.0.resignFirstResponder();
            }
        }
    }
}

impl Drop for KeyboardInput {
    fn drop(&mut self) {
        self.focus(false);
        // SAFETY: The owning window releases its responder on the main thread.
        unsafe { self.0.removeFromSuperview() };
    }
}

declare_class!(
    struct ControlResponder;

    unsafe impl ClassType for ControlResponder {
        #[inherits(objc2_ui_kit::UIResponder, objc2::runtime::NSObject)]
        type Super = UIView;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "XRackControlKeyResponder";
    }

    impl DeclaredClass for ControlResponder {
        type Ivars = WindowEvents;
    }

    unsafe impl NSObjectProtocol for ControlResponder {}

    unsafe impl ControlResponder {
        #[method(canBecomeFirstResponder)]
        fn can_become_first_responder(&self) -> bool {
            true
        }

        #[method(pressesBegan:withEvent:)]
        fn presses_began(&self, presses: &NSSet<UIPress>, _: Option<&UIPressesEvent>) {
            self.deliver(presses, ElementState::Pressed);
        }

        #[method(pressesEnded:withEvent:)]
        fn presses_ended(&self, presses: &NSSet<UIPress>, _: Option<&UIPressesEvent>) {
            self.deliver(presses, ElementState::Released);
        }

        #[method(pressesCancelled:withEvent:)]
        fn presses_cancelled(&self, _: &NSSet<UIPress>, _: Option<&UIPressesEvent>) {
            self.ivars().post(UserEvent::IosKeyCancelled);
        }
    }
);

impl ControlResponder {
    fn deliver(&self, presses: &NSSet<UIPress>, state: ElementState) {
        for press in presses {
            // SAFETY: UIKit owns each press and its key during the responder callback.
            let Some(key) = (unsafe { press.key(MainThreadMarker::from(self)) }) else {
                continue;
            };
            let (event, modifiers, modifier_key) = key_event(&key, state);
            self.ivars()
                .post(UserEvent::IosControlKey(event, modifiers, modifier_key));
        }
    }
}

pub(crate) type UndoManagerSlot = Rc<RefCell<Option<Retained<NSUndoManager>>>>;

struct TextResponderState {
    actions: TextActions,
    undo_manager: UndoManagerSlot,
}

pub(crate) fn text_field(
    mtm: MainThreadMarker,
    actions: TextActions,
    undo_manager: UndoManagerSlot,
) -> Retained<UITextField> {
    let allocated = mtm.alloc::<FieldResponder>().set_ivars(TextResponderState {
        actions,
        undo_manager,
    });
    // SAFETY: Initialize the declared subclass and upcast to its UIKit superclass.
    unsafe {
        let field: Retained<FieldResponder> = msg_send_id![super(allocated), init];
        Retained::cast(field)
    }
}

pub(crate) fn text_view(
    mtm: MainThreadMarker,
    actions: TextActions,
    undo_manager: UndoManagerSlot,
) -> Retained<UITextView> {
    let allocated = mtm
        .alloc::<MultilineResponder>()
        .set_ivars(TextResponderState {
            actions,
            undo_manager,
        });
    // SAFETY: Initialize the declared subclass and upcast to its UIKit superclass.
    unsafe {
        let view: Retained<MultilineResponder> = msg_send_id![super(allocated), init];
        Retained::cast(view)
    }
}

fn command_for_action(action: Sel) -> Option<TextCommand> {
    [
        (sel!(cut:), TextCommand::Cut),
        (sel!(copy:), TextCommand::Copy),
        (sel!(paste:), TextCommand::Paste),
        (sel!(select:), TextCommand::SelectWord),
        (sel!(selectAll:), TextCommand::SelectAll),
    ]
    .into_iter()
    .find_map(|(selector, command)| (selector == action).then_some(command))
}

macro_rules! text_responder {
    ($name:ident, $superclass:ident, $class_name:literal, $multiline:literal) => {
        declare_class!(
            struct $name;

            unsafe impl ClassType for $name {
                type Super = $superclass;
                type Mutability = MainThreadOnly;
                const NAME: &'static str = $class_name;
            }
            impl DeclaredClass for $name { type Ivars = TextResponderState; }
            unsafe impl NSObjectProtocol for $name {}

            unsafe impl $name {

                #[method(caretRectForPosition:)]
                fn caret_rect(&self, position: &UITextPosition) -> CGRect {
                    // SAFETY: The positions and responder belong to UIKit's main thread.
                    unsafe {
                        if let Some(rect) = self.rendered_insertion()
                            && let Some(selection) = self.selectedTextRange()
                            && self.offsetFromPosition_toPosition(position, &selection.end()) == 0
                        {
                            return rect;
                        }
                        msg_send![super(self), caretRectForPosition: position]
                    }
                }

                #[method(firstRectForRange:)]
                fn first_rect(&self, range: &UITextRange) -> CGRect {
                    // SAFETY: Only the active insertion and marked range use the scene
                    // rectangle. Keep UIKit's own geometry for every other query.
                    unsafe {
                        if let Some(rect) = self.rendered_insertion() {
                            if range.isEmpty() && let Some(selection) = self.selectedTextRange()
                                && self.offsetFromPosition_toPosition(&range.start(), &selection.end()) == 0
                            {
                                return rect;
                            }
                            if let Some(marked) = self.markedTextRange()
                                && self.offsetFromPosition_toPosition(&range.start(), &marked.start()) == 0
                                && self.offsetFromPosition_toPosition(&range.end(), &marked.end()) == 0
                            {
                                return rect;
                            }
                        }
                        msg_send![super(self), firstRectForRange: range]
                    }
                }

                #[method(canPerformAction:withSender:)]
                fn can_perform_action(&self, action: Sel, sender: Option<&AnyObject>) -> bool {
                    if let Some(command) = command_for_action(action) {
                        self.editor_is_ready() && self.ivars().actions.can_run(command)
                    } else {
                        // SAFETY: Keep UIKit's behavior for actions outside XRack's edit commands.
                        let allowed: Bool = unsafe { msg_send![super(self), canPerformAction: action withSender: sender] };
                        allowed.as_bool()
                    }
                }

                #[method(cut:)]
                fn cut(&self, _: Option<&AnyObject>) {
                    self.run_command(TextCommand::Cut);
                }

                #[method(copy:)]
                fn copy(&self, _: Option<&AnyObject>) {
                    self.run_command(TextCommand::Copy);
                }

                #[method(paste:)]
                fn paste(&self, _: Option<&AnyObject>) {
                    self.run_command(TextCommand::Paste);
                }

                #[method(select:)]
                fn select(&self, _: Option<&AnyObject>) {
                    self.run_command(TextCommand::SelectWord);
                }

                #[method(selectAll:)]
                fn select_all(&self, _: Option<&AnyObject>) {
                    self.run_command(TextCommand::SelectAll);
                }

                #[method(setMarkedText:selectedRange:)]
                fn set_marked_text(&self, text: Option<&NSString>, range: NSRange) {
                    self.update_marked_text(|| {
                        // SAFETY: UIKit owns the responder and input data on its main thread.
                        unsafe { let _: () = msg_send![super(self), setMarkedText: text selectedRange: range]; }
                    });
                }

                #[method(unmarkText)]
                fn unmark_text(&self) {
                    self.update_marked_text(|| {
                        // SAFETY: Only the UIKit superclass mutates the marked range.
                        unsafe { let _: () = msg_send![super(self), unmarkText]; }
                    });
                }

                #[method_id(undoManager)]
                fn undo_manager(&self) -> Option<Retained<NSUndoManager>> {
                    // SAFETY: UIKit queries this responder on the main thread.
                    if unsafe { self.isFirstResponder() } {
                        self.ivars().undo_manager.borrow().clone()
                    } else {
                        None
                    }
                }

                #[method(pressesBegan:withEvent:)]
                fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
                    let unhandled = editor_keys(&self.ivars().actions.events, presses, ElementState::Pressed,
                        unsafe { self.markedTextRange().is_some() }, MainThreadMarker::from(self));
                    if !unhandled.is_empty() {
                        unsafe { let _: () = msg_send![super(self), pressesBegan: &*unhandled withEvent: event]; }
                    }
                }

                #[method(pressesEnded:withEvent:)]
                fn presses_ended(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
                    let unhandled = editor_keys(&self.ivars().actions.events, presses, ElementState::Released,
                        unsafe { self.markedTextRange().is_some() }, MainThreadMarker::from(self));
                    if !unhandled.is_empty() {
                        unsafe { let _: () = msg_send![super(self), pressesEnded: &*unhandled withEvent: event]; }
                    }
                }

                #[method(pressesCancelled:withEvent:)]
                fn presses_cancelled(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
                    self.ivars().actions.events.post(UserEvent::IosKeyCancelled);
                    unsafe { let _: () = msg_send![super(self), pressesCancelled: presses withEvent: event]; }
                }
            }
        );

        impl $name {
            fn rendered_insertion(&self) -> Option<CGRect> {
                let rect = self.ivars().actions.insertion_rect($multiline)?;
                // SAFETY: The XRack view owns this responder and uses the same
                // logical points as the prepared scene. Never move it during IME.
                unsafe {
                    let parent = self.superview()?;
                    self.isFirstResponder().then(|| self.convertRect_fromView(rect, Some(&parent)))
                }
            }

            fn update_marked_text(&self, update: impl FnOnce()) {
                let input = ProtocolObject::from_ref(&**self);
                self.ivars().actions.update_marked_text($multiline, input, update, || {
                    // SAFETY: Both UIKit responder classes expose text through this getter.
                    let value: Option<Retained<NSString>> = unsafe { msg_send_id![self, text] };
                    value.map_or_else(String::new, |text| text.to_string())
                });
            }

            fn editor_is_ready(&self) -> bool {
                // SAFETY: UIKit owns these responders on its main thread.
                unsafe { self.isFirstResponder() && self.markedTextRange().is_none() }
            }

            fn run_command(&self, command: TextCommand) {
                if self.editor_is_ready() {
                    self.ivars().actions.run(command);
                }
            }
        }
    };
}

text_responder!(FieldResponder, UITextField, "XRackKeyTextField", false);
text_responder!(MultilineResponder, UITextView, "XRackKeyTextView", true);

fn editor_keys(
    events: &WindowEvents,
    presses: &NSSet<UIPress>,
    state: ElementState,
    composing: bool,
    mtm: MainThreadMarker,
) -> Retained<NSSet<UIPress>> {
    let mut unhandled = Vec::new();
    for press in presses {
        // SAFETY: UIKit owns these keys during the main-thread press callback.
        let routed = unsafe { press.key(mtm) }.filter(|key| {
            let named = named_key(unsafe { key.keyCode() });
            let modifier = matches!(
                named,
                Some(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Super)
            );
            if composing && !modifier {
                return false;
            }
            let flags = unsafe { key.modifierFlags() };
            let command = flags.intersects(
                UIKeyModifierFlags::UIKeyModifierControl | UIKeyModifierFlags::UIKeyModifierCommand,
            );
            let control = named.is_some_and(|key| {
                !matches!(
                    key,
                    NamedKey::Space | NamedKey::Backspace | NamedKey::Delete
                )
            });
            command || control
        });
        if let Some(key) = routed {
            let (event, modifiers, modifier_key) = key_event(&key, state);
            events.post(UserEvent::IosControlKey(event, modifiers, modifier_key));
        } else {
            unhandled.push(press);
        }
    }
    // SAFETY: This is a subset of UIKit's press set, retaining the same press identities.
    unsafe { NSSet::setWithArray(&NSArray::from_slice(&unhandled)) }
}

fn command_key(usage: UIKeyboardHIDUsage) -> Option<NamedKey> {
    Some(match usage {
        UIKeyboardHIDUsage::KeyboardF1 => NamedKey::F1,
        UIKeyboardHIDUsage::KeyboardF2 => NamedKey::F2,
        UIKeyboardHIDUsage::KeyboardF3 => NamedKey::F3,
        UIKeyboardHIDUsage::KeyboardF4 => NamedKey::F4,
        UIKeyboardHIDUsage::KeyboardF5 => NamedKey::F5,
        UIKeyboardHIDUsage::KeyboardF6 => NamedKey::F6,
        UIKeyboardHIDUsage::KeyboardF7 => NamedKey::F7,
        UIKeyboardHIDUsage::KeyboardF8 => NamedKey::F8,
        UIKeyboardHIDUsage::KeyboardF9 => NamedKey::F9,
        UIKeyboardHIDUsage::KeyboardF10 => NamedKey::F10,
        UIKeyboardHIDUsage::KeyboardF11 => NamedKey::F11,
        UIKeyboardHIDUsage::KeyboardF12 => NamedKey::F12,
        UIKeyboardHIDUsage::KeyboardApplication => NamedKey::ContextMenu,
        _ => return None,
    })
}

fn named_key(usage: UIKeyboardHIDUsage) -> Option<NamedKey> {
    match usage {
        UIKeyboardHIDUsage::KeyboardLeftShift | UIKeyboardHIDUsage::KeyboardRightShift => {
            Some(NamedKey::Shift)
        }
        UIKeyboardHIDUsage::KeyboardLeftControl | UIKeyboardHIDUsage::KeyboardRightControl => {
            Some(NamedKey::Control)
        }
        UIKeyboardHIDUsage::KeyboardLeftAlt | UIKeyboardHIDUsage::KeyboardRightAlt => {
            Some(NamedKey::Alt)
        }
        UIKeyboardHIDUsage::KeyboardLeftGUI | UIKeyboardHIDUsage::KeyboardRightGUI => {
            Some(NamedKey::Super)
        }
        UIKeyboardHIDUsage::KeyboardTab => Some(NamedKey::Tab),
        UIKeyboardHIDUsage::KeyboardEscape => Some(NamedKey::Escape),
        UIKeyboardHIDUsage::KeyboardLeftArrow => Some(NamedKey::ArrowLeft),
        UIKeyboardHIDUsage::KeyboardRightArrow => Some(NamedKey::ArrowRight),
        UIKeyboardHIDUsage::KeyboardUpArrow => Some(NamedKey::ArrowUp),
        UIKeyboardHIDUsage::KeyboardDownArrow => Some(NamedKey::ArrowDown),
        UIKeyboardHIDUsage::KeyboardReturnOrEnter
        | UIKeyboardHIDUsage::KeyboardReturn
        | UIKeyboardHIDUsage::KeypadEnter => Some(NamedKey::Enter),
        UIKeyboardHIDUsage::KeyboardSpacebar => Some(NamedKey::Space),
        UIKeyboardHIDUsage::KeyboardDeleteOrBackspace => Some(NamedKey::Backspace),
        UIKeyboardHIDUsage::KeyboardDeleteForward => Some(NamedKey::Delete),
        UIKeyboardHIDUsage::KeyboardHome => Some(NamedKey::Home),
        UIKeyboardHIDUsage::KeyboardEnd => Some(NamedKey::End),
        UIKeyboardHIDUsage::KeyboardPageUp => Some(NamedKey::PageUp),
        UIKeyboardHIDUsage::KeyboardPageDown => Some(NamedKey::PageDown),
        _ => command_key(usage),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ModifierKey(u8);

impl ModifierKey {
    fn from_usage(usage: UIKeyboardHIDUsage) -> Option<Self> {
        let index = u8::try_from(usage.0 - UIKeyboardHIDUsage::KeyboardLeftControl.0).ok()?;
        (index < 8).then_some(Self(index))
    }

    pub(crate) fn flag(self) -> ModifiersState {
        MODIFIER_FLAGS[usize::from(self.0 % 4)]
    }
}

// The HID modifier usages are ordered Control, Shift, Option and Command for each side.
const MODIFIER_FLAGS: [ModifiersState; 4] = [
    ModifiersState::CONTROL,
    ModifiersState::SHIFT,
    ModifiersState::ALT,
    ModifiersState::SUPER,
];

#[derive(Default)]
pub(crate) struct HeldModifiers(u8);

impl HeldModifiers {
    pub(crate) fn update(&mut self, key: ModifierKey, state: ElementState) {
        let mask = 1 << key.0;
        if state == ElementState::Pressed {
            self.0 |= mask;
        } else {
            self.0 &= !mask;
        }
    }

    pub(crate) fn flags(&self) -> ModifiersState {
        let mut flags = ModifiersState::empty();
        for (index, flag) in MODIFIER_FLAGS.into_iter().enumerate() {
            flags.set(flag, self.0 & (0b0001_0001 << index) != 0);
        }
        flags
    }
}

fn key_event(key: &UIKey, state: ElementState) -> (KeyEvent, ModifiersState, Option<ModifierKey>) {
    // SAFETY: The UIKey is borrowed from the UIKit responder callback.
    let (usage, flags) = unsafe { (key.keyCode(), key.modifierFlags()) };
    let logical_key = named_key(usage).map_or_else(
        // SAFETY: UIKit supplies localized characters for printable keys.
        || {
            Key::Character(
                unsafe { key.charactersIgnoringModifiers() }
                    .to_string()
                    .into(),
            )
        },
        Key::Named,
    );
    let text = (state == ElementState::Pressed && command_key(usage).is_none())
        // SAFETY: The native event stays valid during this callback.
        .then(|| unsafe { key.characters() }.to_string())
        .filter(|text| !text.is_empty());
    (
        KeyEvent {
            unmodified_key: logical_key.clone(),
            logical_key,
            text,
            state,
            repeat: false,
        },
        modifiers(flags),
        ModifierKey::from_usage(usage),
    )
}

pub(crate) fn modifiers(flags: UIKeyModifierFlags) -> ModifiersState {
    let mut modifiers = ModifiersState::empty();
    for (native, flag) in [
        (
            UIKeyModifierFlags::UIKeyModifierShift,
            ModifiersState::SHIFT,
        ),
        (
            UIKeyModifierFlags::UIKeyModifierControl,
            ModifiersState::CONTROL,
        ),
        (
            UIKeyModifierFlags::UIKeyModifierAlternate,
            ModifiersState::ALT,
        ),
        (
            UIKeyModifierFlags::UIKeyModifierCommand,
            ModifiersState::SUPER,
        ),
    ] {
        modifiers.set(flag, flags.contains(native));
    }
    modifiers
}
