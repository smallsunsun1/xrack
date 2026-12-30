//! Read interaction and accessibility state from the same frame as input routing.
//! A snapshot deliberately contains no colors, host handles or document text.
use super::{Component, Interaction, LayoutNode, Node, TextCommand, TextMeasurer, UiDriver};
use xrack_layout::{CustomEditContext, TextEditContext, semantics};
use xrack_runtime::{ControlBehavior, TextClientEvent};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardAccess {
    pub copy: bool,
    pub cut: bool,
    pub paste: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlSnapshot {
    pub behavior: ControlBehavior,
    pub role: semantics::Role,
    pub checked: Option<xrack_runtime::CheckState>,
    pub reachable: bool,
    pub focusable: bool,
    pub focused: bool,
    pub hovered: bool,
    pub pressed: bool,
    pub choice_open: bool,
    pub menu_open: bool,
    pub composing: bool,
    pub clipboard: ClipboardAccess,
}

impl ControlSnapshot {
    pub fn read(
        scene: &Node,
        layout: &LayoutNode,
        input: &Interaction,
        path: &[usize],
    ) -> Option<Self> {
        let node = scene.at_path(path)?;
        let parent_view = (0..path.len())
            .rev()
            .filter_map(|n| scene.at_path(&path[..n]))
            .find(|n| {
                matches!(
                    n.kind.behavior(),
                    ControlBehavior::TreeView
                        | ControlBehavior::TableSelection
                        | ControlBehavior::ListSelection
                )
            })
            .map(|n| n.kind);
        let target = input.accessibility_target(scene, layout, path);
        let focused = input.is_focused(path);
        let clipboard = if focused && target.is_some() && !input.menu_open() {
            let allowed = |command| input.allows_text_clipboard(scene, command);
            ClipboardAccess {
                copy: allowed(TextCommand::Copy),
                cut: allowed(TextCommand::Cut),
                paste: allowed(TextCommand::Paste),
            }
        } else {
            ClipboardAccess::default()
        };
        Some(Self {
            behavior: node.kind.behavior(),
            role: semantics::role(node, parent_view),
            checked: semantics::checked(scene, path, node),
            reachable: target.is_some(),
            focusable: target.is_some_and(|t| t.focusable),
            focused,
            hovered: input.is_hovered(path),
            pressed: input.is_pressed(path),
            choice_open: input.choice_is_open_for(path),
            menu_open: input.menu_trigger().is_some_and(|t| t.path == path),
            composing: focused && input.text_composition_active(),
            clipboard,
        })
    }
}

impl<C: Component, T: TextMeasurer> UiDriver<C, T> {
    #[track_caller]
    pub fn control_snapshot(&self, id: &str) -> ControlSnapshot {
        ControlSnapshot::read(self.scene(), self.layout(), self.input(), &self.path(id))
            .unwrap_or_else(|| panic!("no interaction state for {id}"))
    }

    /// Paste a supplied HTML and plain-text pair through the editor's
    /// clipboard policy. Respects read-only fields and never uses the OS.
    pub fn paste_html(&mut self, plain: &str, html: &str) -> bool {
        let scene = self.scene();
        if !plain.is_empty()
            && self
                .input()
                .allows_text_clipboard(scene, TextCommand::Paste)
            && let Some(context) =
                TextEditContext::for_clipboard(self.input(), scene, TextCommand::Paste)
            && context.is_current(self.input(), scene)
            && let Some(fragment) = context.formatted_paste(scene, plain, html)
        {
            let _focus = self.focus_requests.enter();
            let _scroll = self.scroll_requests.enter();
            let changed = self.input.insert_formatted_text(
                &mut self.component,
                self.frame.scene(),
                &fragment,
                self.now,
            );
            self.refresh();
            return changed;
        }
        self.text_clipboard(TextCommand::Paste, &mut plain.to_owned())
    }

    /// The validators are the same as those used for native clipboard replies.
    /// The clipboard is supplied by the test and never touches the system.
    pub fn text_clipboard(&mut self, command: TextCommand, clipboard: &mut String) -> bool {
        use xrack_layout::EditAction;
        let scene = self.scene();
        if !self.input().allows_text_clipboard(scene, command) {
            return false;
        }
        if let Some(node) = self.input().focused_text_client(scene) {
            let Some(client) = node.text_client().filter(|c| !c.composing) else {
                return false;
            };
            let selected =
                &client.text[client.anchor.min(client.focus)..client.anchor.max(client.focus)];
            if command == TextCommand::Copy && !selected.is_empty() {
                *clipboard = selected.to_owned();
                return true;
            }
            if CustomEditContext::capture(self.input(), scene).is_none() {
                return false;
            }
            let event = match command {
                TextCommand::Cut if !selected.is_empty() => TextClientEvent::Commit(""),
                TextCommand::Paste if !clipboard.is_empty() => TextClientEvent::Commit(clipboard),
                _ => return false,
            };
            let changed = node.send_text_event(event);
            if changed && command == TextCommand::Cut {
                *clipboard = selected.to_owned();
            }
            self.refresh();
            return changed;
        }
        let Some(context) = TextEditContext::for_clipboard(self.input(), scene, command) else {
            return false;
        };
        match command {
            TextCommand::Copy => {
                *clipboard = context.clipboard_text();
                true
            }
            TextCommand::Cut if self.edit_focused(EditAction::Delete) => {
                *clipboard = context.clipboard_text();
                true
            }
            TextCommand::Paste if !clipboard.is_empty() => self.edit_focused_from(
                EditAction::Insert(clipboard),
                xrack_layout::EditSource::Paste,
            ),
            _ => false,
        }
    }
}
