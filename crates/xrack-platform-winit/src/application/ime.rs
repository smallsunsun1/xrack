//! Route marked text to its original editor across focus and scene changes.
use super::*;
use xrack_layout::{CustomEditContext, TextEditContext};

#[cfg(not(target_os = "android"))]
pub(crate) enum ImeBackend {
    Rectangle,
    Win32(Option<bool>),
    Wayland(Option<Box<Target>>),
    Xim(Option<Box<Target>>),
}

#[cfg(not(target_os = "android"))]
impl ImeBackend {
    pub(crate) fn new(window: &Window) -> Self {
        use winit::raw_window_handle::HasWindowHandle as _;
        Self::from_handle(window.window_handle().ok().map(|h| h.as_raw()))
    }

    fn from_handle(handle: Option<winit::raw_window_handle::RawWindowHandle>) -> Self {
        use winit::raw_window_handle::RawWindowHandle;
        match handle {
            Some(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) => Self::Xim(None),
            Some(RawWindowHandle::Wayland(_)) => Self::Wayland(None),
            Some(RawWindowHandle::Win32(_)) => Self::Win32(None),
            _ => Self::Rectangle,
        }
    }

    // XIM can keep a preedit entirely in its popup. On Wayland a single
    // text-input object serves all fields in a surface. Without disable +
    // enable, Fcitx can append the next field's keystrokes to the old mark.
    pub(super) fn requires_reset(&mut self, next: Option<&Target>) -> bool {
        let previous = match self {
            Self::Xim(previous) | Self::Wayland(previous) => previous,
            Self::Rectangle | Self::Win32(_) => return false,
        };
        if previous.as_deref() == next {
            return false;
        }
        let switched = previous.is_some() && next.is_some();
        *previous = next.cloned().map(Box::new);
        switched
    }

    // On Win32 even a redundant set_ime_allowed(true) re-associates the
    // default HIMC. Preserve the current window's active composition while
    // text, caret geometry or the render frame changes.
    pub(super) fn should_set_allowed(&mut self, allowed: bool) -> bool {
        match self {
            Self::Win32(previous) => previous.replace(allowed) != Some(allowed),
            _ => true,
        }
    }

    // Winit sends a full rectangle on Wayland and Windows. XIM receives
    // only the spot position. Use the bottom edge to avoid covering the row.
    pub(crate) fn origin(&self, caret: xrack_layout::Rect) -> LogicalPosition<f32> {
        let y = match self {
            Self::Xim(_) => caret.y + caret.height,
            Self::Rectangle | Self::Win32(_) | Self::Wayland(_) => caret.y,
        };
        LogicalPosition::new(caret.x, y)
    }
}

pub(crate) enum ImeOwner {
    Editor(TextEditContext),
    Native(CustomEditContext),
    List(Target),
    Cancelled,
}

impl ImeOwner {
    fn capture(input: &Interaction, scene: &Node) -> Self {
        if input.focused_text_client(scene).is_some() {
            return CustomEditContext::capture(input, scene).map_or(Self::Cancelled, Self::Native);
        }
        if let Some(list) = input.list_typeahead_focus(scene) {
            return Self::List(list.clone());
        }
        TextEditContext::capture(input, scene)
            .filter(|ctx| ctx.can_compose(input, scene))
            .map_or(Self::Cancelled, Self::Editor)
    }

    fn current(&self, input: &Interaction, scene: &Node) -> bool {
        match self {
            Self::Editor(context) => context.can_compose(input, scene),
            Self::Native(context) => context.is_current(input, scene),
            Self::List(target) => input.list_typeahead_focus(scene) == Some(target),
            Self::Cancelled => false,
        }
    }
}

impl<C: Component> Application<C> {
    pub(super) fn reconcile_native_ime(&mut self) {
        if let Some(owner @ (ImeOwner::Native(_) | ImeOwner::Editor(_))) = &self.ime_owner
            && !owner.current(&self.input, self.frame.scene())
        {
            self.invalidate_ime();
        }
    }

    pub(super) fn invalidate_ime(&mut self) {
        if matches!(self.ime_owner, Some(ImeOwner::Editor(_)))
            && let Some(editor) = self.input.editor.as_mut()
        {
            editor.set_preedit(String::new(), None);
        }
        if let Some(ImeOwner::Native(context)) = &self.ime_owner {
            context.cancel(self.frame.scene());
        }
        if self.ime_owner.is_some() {
            self.ime_owner = Some(ImeOwner::Cancelled);
        }
    }

    fn end_native_preedit(&mut self) {
        let composing = self.input.text_composition_active();
        self.ime_marked = false;
        let had_native = matches!(self.ime_owner, Some(ImeOwner::Native(_)));
        let unowned = self.ime_owner.is_none();
        self.invalidate_ime();
        if had_native
            || (unowned
                && self
                    .input
                    .send_text_event(self.frame.scene(), xrack_runtime::TextClientEvent::Cancel))
        {
            self.refresh_scene();
        }
        if let Some(editor) = &mut self.input.editor {
            editor.set_preedit(String::new(), None);
        }
        if composing {
            // A disabled IME need not send a final empty Preedit event.
            // Publish the cleared state to reactive bindings immediately.
            self.update_editor();
        } else if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    pub(crate) fn handle_ime(&mut self, event: Ime) {
        if !self.focus_active && matches!(event, Ime::Preedit(..) | Ime::Commit(_)) {
            self.invalidate_ime();
            return;
        }
        match event {
            Ime::Enabled => {
                self.ime_owner = None;
                self.ime_marked = false;
            }
            Ime::Disabled => self.end_native_preedit(),
            // IMM can report a zero-length result when cancelling. Sending
            // Commit("") to a custom client would delete its selection.
            Ime::Commit(value) if value.is_empty() => {
                if self.ime_owner.is_some() || self.ime_marked {
                    self.end_native_preedit();
                }
            }
            Ime::Commit(value) => {
                self.ime_marked = false;
                if self.input.menu_open()
                    || self
                        .ime_owner
                        .as_ref()
                        .is_some_and(|o| !o.current(&self.input, self.frame.scene()))
                {
                    self.invalidate_ime();
                    self.ime_owner = None;
                    self.update_editor();
                    return;
                }
                let owner = self.ime_owner.take();
                self.pending_clipboard = None;
                if matches!(owner, Some(ImeOwner::List(_))) {
                    self.list_typeahead_text(&value);
                } else if self.input.send_text_event(
                    self.frame.scene(),
                    xrack_runtime::TextClientEvent::Commit(&value),
                ) {
                    self.refresh_scene();
                } else if !matches!(owner, Some(ImeOwner::Native(_)))
                    && !self.list_typeahead_text(&value)
                {
                    self.edit_text_from(EditAction::Insert(&value), EditSource::Ime);
                }
            }
            Ime::Preedit(value, cursor) => {
                if self.input.menu_open() {
                    self.invalidate_ime();
                    return;
                }
                // Winit sends an empty preedit immediately before a commit.
                // Clear the underline but keep the original owner for that commit.
                if !value.is_empty() {
                    self.pending_clipboard = None;
                    self.input.cancel_shortcut_sequence();
                    // Further preedit events belong to the same session even
                    // when the user moved focus before the last update arrived.
                    if !self.ime_marked {
                        self.ime_owner = Some(ImeOwner::capture(&self.input, self.frame.scene()));
                    }
                }
                self.ime_marked = !value.is_empty();
                if self
                    .ime_owner
                    .as_ref()
                    .is_some_and(|o| !o.current(&self.input, self.frame.scene()))
                {
                    self.invalidate_ime();
                    self.update_editor();
                    return;
                }
                if self.input.send_text_event(
                    self.frame.scene(),
                    xrack_runtime::TextClientEvent::Preedit {
                        text: &value,
                        cursor,
                    },
                ) {
                    self.refresh_scene();
                    return;
                }
                if !value.is_empty() && self.input.editor.is_some() {
                    self.input.dismiss_choice();
                    self.input.break_text_edit_group();
                }
                if let Some(editor) = &mut self.input.editor {
                    editor.set_preedit(value, cursor);
                }
                self.update_editor();
            }
        }
    }
}

#[cfg(all(test, not(target_os = "android")))]
#[test]
fn linux_ime_resets_on_target_change_with_a_spot_on_x11_and_a_rectangle_on_wayland() {
    use winit::raw_window_handle::{
        RawWindowHandle, WaylandWindowHandle, Win32WindowHandle, XcbWindowHandle, XlibWindowHandle,
    };

    let caret = xrack_layout::Rect::new(15.5, 31.25, 1., 24.75);
    let mut node = Node::new("TextArea", Some("editor"));
    let editor = Target::from_node(vec![0], &node, true, None);
    let other = Target::from_node(vec![1], &node, true, None);
    node.set_property("document-revision", 1_i64.into());
    let replacement = Target::from_node(vec![0], &node, true, None);
    for (raw, y) in [
        (RawWindowHandle::Xlib(XlibWindowHandle::new(1)), 56.),
        (
            RawWindowHandle::Xcb(XcbWindowHandle::new(std::num::NonZeroU32::MIN)),
            56.,
        ),
        (
            RawWindowHandle::Wayland(WaylandWindowHandle::new(std::ptr::NonNull::dangling())),
            31.25,
        ),
    ] {
        let mut backend = ImeBackend::from_handle(Some(raw));
        assert_eq!(backend.origin(caret), LogicalPosition::new(15.5, y));
        assert!(!backend.requires_reset(Some(&editor)));
        assert!(!backend.requires_reset(Some(&editor)));
        assert!(backend.requires_reset(Some(&replacement)));
        assert!(backend.requires_reset(Some(&other)));
        assert!(!backend.requires_reset(None));
        assert!(!backend.requires_reset(Some(&other)));
    }
    let win = Win32WindowHandle::new(std::num::NonZeroIsize::new(1).unwrap());
    let mut backend = ImeBackend::from_handle(Some(RawWindowHandle::Win32(win)));
    assert_eq!(backend.origin(caret), LogicalPosition::new(15.5, 31.25));
    assert!(!backend.requires_reset(Some(&editor)));
    assert!(!backend.requires_reset(Some(&other)));
    assert!(backend.should_set_allowed(false));
    assert!(!backend.should_set_allowed(false));
    assert!(backend.should_set_allowed(true));
    assert!(!backend.should_set_allowed(true));
    assert!(backend.should_set_allowed(false));
    assert!(backend.should_set_allowed(true));
}
