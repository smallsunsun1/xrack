//! A third-party control. Only its public fields and signals cross the UI boundary.
mod drawing;
mod editing;

use std::rc::Rc;
use xrack::{
    Color, CustomItem, CustomItemContext, CustomItemData, CustomItemEvent, CustomItemRect,
    CustomItemRegistration, CustomItemRole, CustomItemUpdate, DocumentModel, EventResult, KeyPhase,
    PaintNode, PaintNodeContext, Signal, TextClient, TextDocument, ui::Property,
};
use xrack_macros::{XRackEnum, XRackItem, XRackValue};

#[derive(Clone, Copy, PartialEq, Debug, Default, XRackEnum)]
pub enum EditorTone {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, PartialEq, Debug, XRackValue)]
pub struct EditorStyle {
    pub tone: EditorTone,
    pub accent: Color,
}

#[derive(Clone, PartialEq, XRackValue)]
pub struct LineNote {
    pub line: i64,
    pub message: String,
}

#[derive(XRackItem)]
#[xrack(
    implementation = "editor.source",
    accessible_name = "Source code",
    slots = "header,overlay"
)]
pub struct CodeEditor {
    #[property(in_out)]
    text: Property<String>,
    #[property(in_out)]
    style: Property<EditorStyle>,
    #[property]
    notes: xrack::VecModel<LineNote>,
    #[property(in_out)]
    bookmarks: Property<xrack::VecModel<i64>>,
    #[property]
    locked: bool,
    #[signal]
    cursor_changed: Signal<(i32, i32)>,
    #[signal]
    style_changed: Signal<EditorStyle>,
    document: TextDocument,
    document_revision: u64,
    published: Option<Rc<String>>,
    anchor: usize,
    caret: usize,
    marked: String,
    marked_cursor: usize,
    first: usize,
    column: usize,
    focused: bool,
    dragging: bool,
}

impl Default for CodeEditor {
    fn default() -> Self {
        Self {
            text: Property::default(),
            style: Property::new(EditorStyle {
                tone: EditorTone::Dark,
                accent: Color(0x65dbc2ff),
            }),
            notes: Default::default(),
            bookmarks: Property::default(),
            locked: false,
            cursor_changed: Signal::new(),
            style_changed: Signal::new(),
            document: TextDocument::new(""),
            document_revision: 0,
            published: None,
            anchor: 0,
            caret: 0,
            marked: String::new(),
            marked_cursor: 0,
            first: 0,
            column: 0,
            focused: false,
            dragging: false,
        }
    }
}
pub fn register() -> Result<CustomItemRegistration, String> {
    xrack::register_item(CodeEditor::default)
}

impl CustomItem for CodeEditor {
    fn polish_mut(&mut self, _: CustomItemData<'_>) {
        let source = self.text.shared();
        if self
            .published
            .as_ref()
            .is_none_or(|s| !Rc::ptr_eq(s, &source))
        {
            if self.document.shared_text().as_ref() != source.as_str() {
                self.document = TextDocument::new(&source);
                self.document_revision = self.document_revision.wrapping_add(1);
                self.caret = 0;
                self.anchor = 0;
                self.first = 0;
                self.column = 0;
                self.marked.clear();
            }
            self.published = Some(source);
        }
    }
    fn measure(&self, _: CustomItemData<'_>, _: [f32; 2]) -> [f32; 2] {
        [520., 320.]
    }
    fn focusable(&self, _: CustomItemData<'_>) -> bool {
        true
    }
    fn role(&self, _: CustomItemData<'_>) -> CustomItemRole {
        CustomItemRole::Group
    }
    fn update_effects(&self, _: CustomItemData<'_>, _: CustomItemData<'_>) -> CustomItemUpdate {
        CustomItemUpdate::Paint
    }
    fn arrange(&self, ctx: CustomItemContext<'_>, children: &mut [CustomItemRect]) {
        let width = ctx.placement.bounds.width;
        for i in ctx.slot_indices("header") {
            children[i] = CustomItemRect::new(0., 0., width, drawing::HEADER);
        }
        for i in ctx.slot_indices("overlay") {
            children[i] = CustomItemRect::new((width - 142.).max(0.), 5., 132., 30.);
        }
    }
    fn text_input(&self, _: CustomItemData<'_>) -> Option<TextClient> {
        Some(TextClient {
            revision: self.document_revision,
            text: self.document.shared_text(),
            anchor: self.anchor,
            focus: self.caret,
            caret: self.caret_rect(),
            multiline: true,
            read_only: self.locked,
            composing: !self.marked.is_empty(),
        })
    }
    fn event_mut(&mut self, cx: CustomItemContext<'_>, event: CustomItemEvent<'_>) -> EventResult {
        let before = self.document.revision();
        let handled = match event {
            CustomItemEvent::Text(change) => self.edit(change),
            CustomItemEvent::Key(KeyPhase::Pressed, key) => self.key(key),
            CustomItemEvent::Focus(focus) => {
                self.focused = !matches!(focus, xrack::FocusEvent::Lost(_));
                if !self.focused {
                    self.marked.clear();
                    self.dragging = false;
                }
                true
            }
            CustomItemEvent::Pointer(p) => self.pointer(p),
            CustomItemEvent::Wheel(w) => {
                let by = if w.is_line {
                    w.lines_y * 3.
                } else {
                    w.delta_y.0 / drawing::LEADING as f64
                };
                self.first = self
                    .first
                    .saturating_add_signed(-by.round() as isize)
                    .min(self.document.paragraph_count() - 1);
                cx.request_update(CustomItemUpdate::Paint);
                return EventResult::Accept;
            }
            _ => false,
        };
        if !handled {
            return EventResult::Reject;
        }
        if before != self.document.revision() {
            self.document_revision = self.document_revision.wrapping_add(1);
            let value = self.document.shared_text();
            if !self.text.set(value.to_string()) {
                return EventResult::Reject;
            }
            self.published = Some(self.text.shared());
        }
        let (line, col) = self.position();
        let rows =
            ((cx.placement.bounds.height - drawing::HEADER) / drawing::LEADING).max(1.) as usize;
        self.first = self.first.min(line).max((line + 1).saturating_sub(rows));
        let cols = ((cx.placement.bounds.width - drawing::LEFT) / drawing::CELL).max(1.) as usize;
        self.column = self.column.min(col).max((col + 1).saturating_sub(cols));
        let _ = self.cursor_changed.emit(&(line as i32 + 1, col as i32 + 1));
        cx.request_update(CustomItemUpdate::Paint);
        EventResult::Accept
    }
    fn update_paint_node(&self, ctx: PaintNodeContext<'_>, node: &mut PaintNode) {
        self.draw(ctx, node);
    }
}
