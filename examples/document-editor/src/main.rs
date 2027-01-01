//! The same UI is a standalone Cargo app and a Bazel test fixture.
mod storage;

use std::{cell::RefCell, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;
use xrack::{
    DocumentBlockKind, DocumentError, DocumentMark, DocumentSection, RichDocument, StyledText,
    TextStyle,
};

#[cfg(not(xrack_bazel))]
xrack::include_modules!();
#[cfg(xrack_bazel)]
use document_editor_ui::{EditCommand, Editor, PageSection, RichPad, TextPreview};

#[cfg(test)]
mod derive_example;
#[cfg(test)]
#[cfg(xrack_bazel)]
mod parity;

const SAMPLE: &str = "# A field guide to small things\n\nSelect text in **more than one paragraph**, then choose Bold or Italic. The caret follows the new letter widths.\n\nA red kite turns above the river. A second kite appears over the trees. See the [bird index](#birds).\n\nTry searching for *kite*, replacing all matches and undoing the change. Click the word counter to switch units.";

// One EditorState owns the saved snapshot, all pictures and a single undo
// history. The TextArea edits only the section identified by active.
struct EditorState {
    doc: RichDocument,
    active: xrack::DocumentBlockId,
    saved: Vec<DocumentBlockKind>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectionUpdate {
    Keep,
    Restore,
    ReplaceDocument,
}

impl EditorState {
    fn new(doc: RichDocument) -> Result<Self, DocumentError> {
        let active = doc.section_selection()?.0;
        let saved = doc.blocks().iter().map(|b| b.kind.clone()).collect();
        Ok(Self { doc, active, saved })
    }

    fn mark_saved(&mut self, ui: &mut Editor) {
        self.saved = self.doc.blocks().iter().map(|b| b.kind.clone()).collect();
        ui.set_modified(false);
    }

    fn publish(
        &mut self,
        ui: &mut Editor,
        selection: SelectionUpdate,
        status: &str,
    ) -> Result<(), DocumentError> {
        let (first, anchor, focus) = self.doc.section_selection()?;
        if selection == SelectionUpdate::ReplaceDocument
            || (selection == SelectionUpdate::Restore && self.active != first)
        {
            new_document_revision(ui);
        }
        self.active = first;
        let parts = self.doc.sections()?;
        let illustrated = parts
            .iter()
            .any(|p| matches!(p, DocumentSection::Image { .. }));
        let (mut words, mut characters) = (0usize, 0usize);
        let (mut texts, mut pictures) = (0i64, 0i64);
        let mut rows = Vec::new();
        for part in parts {
            match part {
                DocumentSection::Text { first: id, content } => {
                    texts += 1;
                    let text = content.text();
                    words += text.unicode_words().count();
                    characters += text.graphemes(true).count();
                    if id == first {
                        if ui.get_formatted() != content {
                            ui.set_formatted(content.clone());
                        }
                        ui.set_active_section(texts);
                    }
                    if illustrated {
                        rows.push(PageSection {
                            ordinal: texts,
                            active: id == first,
                            content,
                            ..Default::default()
                        });
                    }
                }
                DocumentSection::Image { source, alt, .. } => {
                    pictures += 1;
                    let [w, h] = source.size();
                    rows.push(PageSection {
                        picture: true,
                        ordinal: pictures,
                        description: alt,
                        aspect: f64::from(h) / f64::from(w.max(1)),
                        asset: source.into(),
                        ..Default::default()
                    });
                }
            }
        }
        let model = ui.model_sections();
        if model.len() != rows.len() {
            ui.set_sections(rows);
        } else {
            for (index, row) in rows.into_iter().enumerate() {
                model.set_row(index, row);
            }
        }
        ui.set_words(words as i64);
        ui.set_characters(characters as i64);
        ui.set_undo_ready(self.doc.can_undo());
        ui.set_redo_ready(self.doc.can_redo());
        ui.set_status(status.to_owned());
        ui.set_modified(!self.doc.blocks().iter().map(|b| &b.kind).eq(&self.saved));
        if selection != SelectionUpdate::Keep {
            ui.invoke_select_range(anchor as i64, focus as i64);
        }
        Ok(())
    }

    fn select(&mut self, anchor: i64, caret: i64) -> Result<(), DocumentError> {
        self.doc
            .select_section(self.active, index(anchor)?, index(caret)?)
    }

    fn section(&self, row: i64) -> Result<DocumentSection, DocumentError> {
        self.doc
            .sections()?
            .into_iter()
            .nth(index(row)?)
            .ok_or(DocumentError::UnknownBlock)
    }

    fn command(
        &mut self,
        ui: &mut Editor,
        command: EditCommand,
        a: i64,
        b: i64,
    ) -> Result<(), DocumentError> {
        use EditCommand::*;
        if !matches!(command, Undo | Redo) {
            self.select(a, b)?;
        }
        let doc = &mut self.doc;
        let mut selection = SelectionUpdate::Restore;
        let status = match command {
            Undo | Redo => {
                let undo = matches!(command, Undo);
                let changed = if undo { doc.undo() } else { doc.redo() };
                if !changed {
                    return Ok(());
                }
                selection = SelectionUpdate::ReplaceDocument;
                if undo {
                    "undo".to_owned()
                } else {
                    "redo".to_owned()
                }
            }
            Find => {
                if !doc.find_in_sections(&ui.get_query(), true)? {
                    ui.set_status("not-found".into());
                    return Ok(());
                }
                "match".to_owned()
            }
            Replace => {
                let query = ui.get_query();
                let text = ui.get_draft();
                let current = text.get(index(a.min(b))?..index(a.max(b))?);
                if query.is_empty()
                    || (current != Some(query.as_str()) && !doc.find_in_sections(&query, true)?)
                {
                    ui.set_status("not-found".into());
                    return Ok(());
                }
                doc.replace_selection(&ui.get_replacement())?;
                "replace-one".to_owned()
            }
            ReplaceAll => {
                let count = doc.replace_all_in_sections(&ui.get_query(), &ui.get_replacement())?;
                ui.set_replacements(count as i64);
                "replace-all".to_owned()
            }
            style => {
                if a == b {
                    ui.set_status("select-first".into());
                    return Ok(());
                }
                match style {
                    Bold => doc.toggle_mark(DocumentMark::Bold)?,
                    Italic => doc.toggle_mark(DocumentMark::Italic)?,
                    Strike => doc.toggle_mark(DocumentMark::Strikethrough)?,
                    Mono => doc.toggle_mark(DocumentMark::Monospace)?,
                    Ink => doc.set_text_color(Some(ui.get_ink()))?,
                    ResetInk => doc.set_text_color(None)?,
                    Underline => doc.toggle_mark(DocumentMark::Underline)?,
                    Clear => doc.apply_style(TextStyle::default())?,
                    _ => return Ok(()),
                }
                "formatted".to_owned()
            }
        };
        self.publish(ui, selection, &status)
    }
}

fn index(n: i64) -> Result<usize, DocumentError> {
    usize::try_from(n).map_err(|_| DocumentError::InvalidPosition)
}
fn new_document_revision(ui: &mut Editor) {
    ui.set_document_revision(ui.get_document_revision().wrapping_add(1));
}

fn editor(doc: RichDocument) -> Result<Editor, DocumentError> {
    let mut ui = Editor::new();
    let mut state = EditorState::new(doc)?;
    state.publish(&mut ui, SelectionUpdate::Keep, "ready")?;
    let session = Rc::new(RefCell::new(state));
    connect_files(&mut ui, session.clone());
    connect_images(&mut ui, session.clone());
    let edits = session.clone();
    let weak = ui.as_weak();
    ui.on_edit(move |value, anchor, caret| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let mut state = edits.borrow_mut();
        let id = state.active;
        // Identical adjacent graphemes can have different styles. Keep the
        // actual pre-edit selection for both the replacement and undo.
        if let Err(err) = state
            .select(anchor, caret)
            .and_then(|_| state.doc.sync_styled_section(id, &value))
            .and_then(|_| state.publish(&mut ui, SelectionUpdate::Keep, "editing"))
        {
            let _ = state.publish(&mut ui, SelectionUpdate::Restore, &err.to_string());
        }
    });
    let weak = ui.as_weak();
    ui.on_command(move |action, a, b| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        if let Err(err) = session.borrow_mut().command(&mut ui, action, a, b) {
            ui.set_status(err.to_string());
        }
    });
    let weak = ui.as_weak();
    ui.on_show_link(move |href| {
        if let Some(mut ui) = weak.upgrade() {
            ui.set_status(href);
        }
    });
    Ok(ui)
}

fn connect_files(ui: &mut Editor, session: Rc<RefCell<EditorState>>) {
    let weak = ui.as_weak();
    let current = session.clone();
    ui.on_load_file(move |path| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let result = storage::read(path.as_ref()).and_then(|doc| {
            let mut next = EditorState::new(doc).map_err(std::io::Error::other)?;
            next.publish(&mut ui, SelectionUpdate::ReplaceDocument, "opened")
                .map_err(std::io::Error::other)?;
            *current.borrow_mut() = next;
            Ok(())
        });
        if let Err(error) = result {
            ui.set_status(error.to_string());
        }
    });
    let weak = ui.as_weak();
    ui.on_save_file_to(move |path| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let mut state = session.borrow_mut();
        match storage::save(path.as_ref(), &state.doc) {
            Ok(()) => {
                if std::path::Path::new(&path)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("xrdoc"))
                {
                    state.mark_saved(&mut ui);
                    ui.set_status("saved".into());
                } else {
                    ui.set_status("exported".into());
                }
            }
            Err(error) => ui.set_status(error.to_string()),
        }
    });
}

fn connect_images(ui: &mut Editor, session: Rc<RefCell<EditorState>>) {
    let current = session.clone();
    let weak = ui.as_weak();
    let insert = move |path: String, anchor: i64, caret: i64, inline: bool| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let mut state = current.borrow_mut();
        let file = std::path::Path::new(&path);
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let picture = storage::picture(file, &state.doc)?;
            let alt = file
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            storage::check_alt(alt)?;
            state.select(anchor, caret)?;
            if inline {
                let [w, h] = picture.size().map(f64::from);
                let factor = (96. / w).min(64. / h).min(1.);
                let image = xrack::InlineImage::new(
                    picture.into(),
                    alt,
                    (w * factor).max(1.),
                    (h * factor).max(1.),
                )?;
                state
                    .doc
                    .replace_selection_with_styled_text(&StyledText::from_inline_image(image))?;
            } else {
                state.doc.insert_image_at_selection(picture, alt)?;
            }
            state.publish(&mut ui, SelectionUpdate::ReplaceDocument, "inserted")?;
            Ok(())
        })();
        if let Err(error) = result {
            ui.set_status(error.to_string());
        }
    };
    let block = insert.clone();
    ui.on_insert_picture(move |path, anchor, caret| block(path, anchor, caret, false));
    ui.on_insert_inline_picture(move |path, anchor, caret| insert(path, anchor, caret, true));
    let current = session.clone();
    let weak = ui.as_weak();
    ui.on_edit_section(move |row| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let mut state = current.borrow_mut();
        let result = (|| -> Result<(), DocumentError> {
            let DocumentSection::Text { first, .. } = state.section(row)? else {
                return Err(DocumentError::InvalidPosition);
            };
            state.doc.select_section(first, 0, 0)?;
            state.publish(&mut ui, SelectionUpdate::Restore, "editing")
        })();
        if let Err(error) = result {
            ui.set_status(error.to_string());
        }
    });
    let current = session.clone();
    let weak = ui.as_weak();
    ui.on_remove_picture(move |row| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let mut state = current.borrow_mut();
        let result = (|| -> Result<(), DocumentError> {
            let DocumentSection::Image { id, .. } = state.section(row)? else {
                return Err(DocumentError::ExpectedImage);
            };
            state.doc.remove_image(id)?;
            state.publish(&mut ui, SelectionUpdate::ReplaceDocument, "removed")
        })();
        if let Err(error) = result {
            ui.set_status(error.to_string());
        }
    });
    let weak = ui.as_weak();
    ui.on_describe_picture(move |row, description| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let mut state = session.borrow_mut();
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let DocumentSection::Image { id, .. } = state.section(row)? else {
                return Err(DocumentError::ExpectedImage.into());
            };
            storage::check_alt(&description)?;
            state.doc.set_image_alt(id, description)?;
            state.publish(&mut ui, SelectionUpdate::Keep, "described")?;
            Ok(())
        })();
        if let Err(error) = result {
            ui.set_status(error.to_string());
        }
    });
}

#[derive(clap::Parser)]
#[command(about = "Edit text, Markdown, supported HTML and XRack documents")]
struct Options {
    /// Try live Markdown and HTML input without opening or saving a document.
    #[arg(long, conflicts_with_all = ["input", "export"])]
    text_demo: bool,
    /// Edit a formatted note directly in XR, without opening or saving a file.
    #[arg(long,conflicts_with_all=["text_demo","input","export"])]
    rich_demo: bool,
    /// Import Markdown and HTML images in the text flow, preserving editable lists.
    #[arg(long,requires="input",conflicts_with_all=["text_demo","rich_demo"])]
    inline_images: bool,
    /// Render the initial view to a PNG and exit.
    #[arg(long, value_name = "PNG")]
    snapshot: Option<std::path::PathBuf>,
    /// Export a new .xrdoc, .html or .md file without opening a window.
    #[arg(
        long,
        value_name = "FILE",
        requires = "input",
        conflicts_with = "snapshot"
    )]
    export: Option<std::path::PathBuf>,
    /// Override the interface language for this window.
    #[arg(long, value_parser=["en-US","zh-CN"])]
    locale: Option<String>,
    /// Document to open.
    input: Option<std::path::PathBuf>,
}

fn main() -> Result<(), String> {
    use clap::Parser;
    let args = Options::parse();
    if args.text_demo {
        return display(TextPreview::new(), &args, [1920, 1200]);
    }
    if args.rich_demo {
        return display(RichPad::new(), &args, [1920, 1448]);
    }
    let document = if let Some(path) = &args.input {
        storage::read_with_options(path, args.inline_images).map_err(|e| e.to_string())?
    } else {
        let initial = StyledText::from_markdown(SAMPLE).map_err(|e| e.to_string())?;
        RichDocument::from_styled_text(initial).map_err(|e| e.to_string())?
    };
    if let Some(path) = args.export {
        return storage::export_new(&path, &document)
            .map_err(|e| format!("{}: {e}", path.display()));
    }
    let _registration = word_meter::register()?;
    let ui = editor(document).map_err(|e| e.to_string())?;
    display(ui, &args, [1840, 1400])
}

fn display(
    ui: impl xrack::Component + 'static,
    args: &Options,
    pixels: [u32; 2],
) -> Result<(), String> {
    if let Some(path) = &args.snapshot {
        if let Some(locale) = &args.locale {
            let context = xrack::LocaleContext::default();
            context.set_locale(locale)?;
            xrack::ComponentExt::set_locale_context(&ui, context);
        }
        let mut view = xrack::offscreen_view(ui, pixels, 2.0)?;
        return view.snapshot()?.save_png(path);
    }
    xrack::run_desktop(move |desktop| {
        desktop.set_gpu_memory_hint(xrack::GpuMemoryHint::Compact)?;
        if let Some(locale) = &args.locale {
            desktop.set_locale(locale)?;
        }
        desktop.open(ui)?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack::layout::Size;
    use xrack_testing::UiDriver;

    pub(super) fn by_name(node: &xrack::Node, labels: &[&str]) -> Option<Vec<usize>> {
        if !node.is_visible() {
            return None;
        }
        if node
            .text("accessible-name")
            .is_some_and(|text| labels.iter().any(|label| text.contains(label)))
        {
            return Some(Vec::new());
        }
        node.materialized_children().find_map(|(index, child)| {
            let mut path = by_name(child, labels)?;
            path.insert(0, index);
            Some(path)
        })
    }

    #[test]
    fn draft_paste_preserves_nested_tables_links_and_same_text_marks_in_document_history() {
        let _registration = word_meter::register().unwrap();
        let mut ui = UiDriver::headless(
            editor(RichDocument::from_text("Test")).unwrap(),
            Size::new(920., 700.),
        );
        ui.update(|app| app.invoke_select_range(4, 0));
        assert!(ui.paste_html("Test", "<b>Test</b>"));
        let marked = ui.component().get_formatted();
        assert!(marked.runs()[0].style.bold);
        ui.click("undo");
        assert!(ui.component().get_formatted().runs().is_empty());
        ui.click("redo");
        assert_eq!(ui.component().get_formatted(), marked);
        ui.update(|app| app.invoke_select_range(0, 4));
        let html = "<table><tr><td>A<table><tr><td><a href='#b'>B</a></td></tr></table></td><td>C</td></tr></table>";
        assert!(ui.paste_html("\nA\nB\n\nC\n", html));
        let doc = ui.component().get_formatted();
        assert_eq!(doc.tables().count(), 2);
        assert_eq!(doc.links()[0].href, "#b");
        ui.click("undo");
        assert_eq!(ui.component().get_formatted(), marked);
        ui.update(|app| app.invoke_select_range(0, 4));
        assert!(ui.paste_html("safe", "<b>different</b>"));
        assert_eq!(ui.component().get_draft(), "safe");
    }

    #[test]
    fn inline_image_picker_replaces_a_selection_in_flow_and_undo_restores_it() {
        let _registration = word_meter::register().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("map.png");
        image::RgbImage::from_pixel(320, 160, image::Rgb([16, 120, 225]))
            .save(&path)
            .unwrap();
        let save = folder.path().join("copy.xrdoc");
        let mut app = editor(RichDocument::from_text("left old right")).unwrap();
        app.invoke_insert_inline_picture(path.to_string_lossy().into_owned(), 8, 5);
        assert_eq!(
            app.get_draft(),
            "left \u{fffc} right",
            "{}",
            app.get_status()
        );
        let rich = app.get_formatted();
        assert!(app.get_modified());
        assert_eq!(rich.plain_text_with_alternatives(), "left map right");
        let image = rich.inline_image_at(5).unwrap();
        assert_eq!((image.width(), image.height()), (96., 48.));
        assert_eq!(app.get_sections().len(), 0);
        let mut ui = UiDriver::headless(app, Size::new(1040., 820.));
        ui.click("undo");
        assert_eq!(ui.component().get_draft(), "left old right");
        assert!(!ui.component().get_modified());
        ui.click("redo");
        assert_eq!(ui.component().get_formatted(), rich);
        ui.update(|app| app.invoke_save_file_to(save.to_string_lossy().into_owned()));
        assert_eq!(storage::read(&save).unwrap().styled_text().unwrap(), rich);
    }

    #[test]
    fn picture_editing_keeps_sections_accessible_and_saved_content_intact() {
        let _registration = word_meter::register().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("coast.png");
        image::RgbImage::from_pixel(20, 2, image::Rgb([16, 120, 225]))
            .save(&path)
            .unwrap();
        let save = folder.path().join("copy.xrdoc");
        let mut app = editor(RichDocument::from_text("left right")).unwrap();
        app.invoke_insert_picture(path.to_string_lossy().into_owned(), 4, 5);
        assert_eq!(app.get_sections().len(), 3, "{}", app.get_status());
        assert_eq!(app.get_draft(), "right");
        assert_eq!(app.get_active_section(), 2);
        assert_eq!(app.get_document_revision(), 1);
        assert!(app.get_modified());
        let mut ui = UiDriver::headless(app, Size::new(1040., 820.));
        let image = by_name(ui.scene(), &["coast"]).expect("image name");
        assert_eq!(
            ui.scene().at_path(&image).unwrap().kind,
            xrack::ItemKind::Image
        );
        let describe = by_name(ui.scene(), &["Edit description of image", "的替代文本"])
            .expect("description button");
        ui.click_at_path(&describe);
        ui.click("alt-field");
        ui.fill_focused("Blue coast · 蓝色海岸");
        ui.click("alt-apply");
        assert_eq!(
            ui.component().get_sections()[1].description,
            "Blue coast · 蓝色海岸"
        );
        assert!(by_name(ui.scene(), &["Blue coast"]).is_some());
        let edit = by_name(ui.scene(), &["Edit section", "编辑第"]).expect("section action");
        ui.click_at_path(&edit);
        assert_eq!(ui.component().get_draft(), "left");
        ui.fill_focused("left kite");
        ui.update(|app| {
            app.set_query("right".into());
            app.set_replacement("next".into());
        });
        ui.click("next");
        assert_eq!(ui.component().get_active_section(), 2);
        assert_eq!(
            ui.component().get_selected_end() - ui.component().get_selected_start(),
            5
        );
        ui.click("replace");
        assert_eq!(ui.component().get_draft(), "next");
        ui.update(|app| app.invoke_save_file_to(save.to_string_lossy().into_owned()));
        assert!(
            !ui.component().get_modified(),
            "{}",
            ui.component().get_status()
        );
        let remove = by_name(ui.scene(), &["Remove image", "移除图片"]).expect("remove image");
        ui.click_at_path(&remove);
        assert_eq!(ui.component().get_draft(), "left kite\nnext");
        assert!(ui.component().get_modified());
        ui.click("undo");
        assert!(!ui.component().get_modified());
        assert_eq!(ui.component().get_sections().len(), 3);
        ui.update(|app| app.invoke_load_file(save.to_string_lossy().into_owned()));
        assert!(!ui.component().get_undo_ready());
        assert_eq!(ui.component().get_sections()[0].content.text(), "left kite");
        assert_eq!(
            ui.component().get_sections()[1].description,
            "Blue coast · 蓝色海岸"
        );
        assert_eq!(ui.component().get_sections()[2].content.text(), "next");
        assert!(!ui.component().get_modified());
    }

    #[test]
    fn native_style_changes_reuse_geometry_and_keep_private_data_out_of_xr() {
        use word_meter::{MeterStyle, WordMeter};
        use xrack::{Color, CustomItemDrawing, Node};
        let fields = Rc::new(RefCell::new(None));
        let handles = fields.clone();
        let _guard = xrack::register_item(move || {
            let meter = WordMeter::default();
            handles.replace(Some((meter.style(), meter.show_characters(), meter.goal())));
            meter
        })
        .unwrap();
        let mut app = Editor::new();
        app.set_words(12);
        app.set_characters(90);
        let mut ui = UiDriver::headless(app, Size::new(920., 600.));
        let (style, show, goal) = fields.take().unwrap();
        assert_eq!(goal.get(), 100);
        assert!(!goal.set(200));
        fn draw(node: &Node, expected: Color, reused: bool) -> Rc<()> {
            node.with_custom_item_paint(&node.custom_item().unwrap(), [188., 34.], true, 1., |paint, hit| {
                assert_eq!(reused, hit);
                assert!(matches!(&paint.drawings()[0], CustomItemDrawing::Fill {color,..} if *color == expected));
                paint.prepared_path(0, || ())
            })
        }
        let old = ui.node("meter").clone();
        let path = draw(&old, MeterStyle::default().track, false);
        assert!(Rc::ptr_eq(
            &path,
            &draw(&old, MeterStyle::default().track, true)
        ));
        let ink = Color(0xbb0022ff);
        ui.update(|_| {
            assert!(style.set(MeterStyle {
                track: ink,
                ..Default::default()
            }))
        });
        let node = ui.node("meter");
        assert_eq!(old.widget_route(), node.widget_route());
        assert!(old.same_frame_inputs(node));
        assert_ne!(
            old.int("__custom-paint-revision"),
            node.int("__custom-paint-revision")
        );
        assert!(Rc::ptr_eq(&path, &draw(node, ink, false)));
        assert!(!node.properties.contains_key("style"));
        ui.update(|_| assert!(show.set(true)));
        assert!(ui.component().get_show_characters());
        assert!(!Rc::ptr_eq(&path, &draw(ui.node("meter"), ink, false)));
        ui.click("meter");
        assert!(!show.get());
        assert_eq!(ui.component().get_last_count(), 12);
        drop(ui);
        assert!(!show.set(true));
        assert!(!style.set(MeterStyle::default()));
    }

    #[test]
    fn document_persistence_tracks_style_changes_and_keeps_failed_opens_intact() {
        let _registration = word_meter::register().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder
            .path()
            .join("draft.xrdoc")
            .to_string_lossy()
            .into_owned();
        let mut ui = editor(RichDocument::from_text("a\nb")).unwrap();
        ui.invoke_command(EditCommand::Bold, 0, 3);
        assert!(ui.get_modified());
        ui.invoke_save_file_to(path.clone());
        assert!(!ui.get_modified());
        ui.invoke_command(EditCommand::Undo, 0, 0);
        assert!(ui.get_modified());
        ui.invoke_load_file(format!("{path}.missing"));
        assert!(ui.get_formatted().runs().is_empty());
        assert!(ui.get_modified());
        ui.invoke_load_file(path);
        assert!(!ui.get_modified());
        assert!(!ui.get_undo_ready());
        assert_eq!(ui.get_formatted().runs().len(), 2);
    }

    #[test]
    fn ime_replaces_the_selected_run_even_when_neighboring_graphemes_are_identical() {
        let _registration = word_meter::register().unwrap();
        let text = StyledText::from_html("<p>雪<b>雪</b>雪</p>").unwrap();
        let expected = text.with_preedit(3..6, "雪雪").unwrap();
        let doc = RichDocument::from_styled_text(text.clone()).unwrap();
        let mut ui = UiDriver::headless(editor(doc).unwrap(), Size::new(920., 700.));
        ui.update(|app| app.invoke_select_range(6, 3));
        assert_eq!(ui.component().get_caret(), 3);
        assert!(ui.begin_composition(11));
        assert!(ui.update_composition(11, "xue"));
        assert_eq!(ui.component().get_formatted(), text);
        assert!(ui.finish_composition(11, "雪雪"));
        assert_eq!(ui.component().get_formatted(), expected);
        ui.click("undo");
        assert_eq!(ui.component().get_formatted(), text);
        assert_eq!(ui.component().get_caret(), 3);
        assert_eq!(ui.component().get_selected_end(), 6);
    }

    #[test]
    fn color_picker_preserves_reverse_selection_and_records_one_edit() {
        let _registration = word_meter::register().unwrap();
        let mut ui = UiDriver::headless(
            editor(RichDocument::from_text("North\nSouth")).unwrap(),
            Size::new(920., 600.),
        );
        ui.update(|app| app.invoke_select_range(9, 1));
        ui.click("bold");
        let bold = ui.component().get_formatted();
        assert_eq!(ui.component().get_caret(), 1);
        ui.click("pick-ink");
        ui.fill_focused("#1953AD");
        ui.escape();
        assert_eq!(ui.component().get_formatted(), bold);
        assert_eq!(ui.component().get_caret(), 1);
        assert_eq!(ui.component().get_selected_end(), 9);
        ui.click("pick-ink");
        ui.fill_focused("#1953AD");
        let mut path = ui.path("ink-picker");
        path.extend([1, 1]);
        ui.click_at_path(&path);
        let colored = ui.component().get_formatted();
        assert_eq!(colored.runs().len(), 2);
        assert!(
            colored
                .runs()
                .iter()
                .all(|run| run.style.bold && run.style.color == Some(xrack::Color(0x1953adff)))
        );
        assert_eq!(ui.component().get_caret(), 1);
        ui.click("undo");
        assert_eq!(ui.component().get_formatted(), bold);
        ui.click("redo");
        assert_eq!(ui.component().get_formatted(), colored);
        ui.click("reset-ink");
        assert_eq!(ui.component().get_formatted(), bold);
        ui.click("mono");
        assert!(
            ui.component()
                .get_formatted()
                .runs()
                .iter()
                .all(|r| r.style.bold && r.style.monospace)
        );
    }

    #[test]
    fn rich_text_toolbar_matches_mixed_reverse_selection_undo_and_redo() {
        let _registration = word_meter::register().unwrap();
        let formatted = StyledText::from_markdown("**North** and South").unwrap();
        let mut view = UiDriver::headless(
            editor(RichDocument::from_styled_text(formatted).unwrap()).unwrap(),
            Size::new(920., 700.),
        );
        view.update(|ui| ui.invoke_select_range(15, 0));
        let mixed = view
            .node("bold")
            .text("accessible-description")
            .unwrap()
            .to_string();
        assert!(!mixed.is_empty());
        assert!(view.node("bold").text("text").unwrap().contains('−'));
        view.click("bold");
        let active = view
            .node("bold")
            .text("accessible-description")
            .unwrap()
            .to_string();
        assert!(!active.is_empty() && active != mixed);
        assert_eq!(view.component().get_caret(), 0);
        assert_eq!(view.component().get_selected_end(), 15);
        view.click("undo");
        assert_eq!(
            view.node("bold").text("accessible-description"),
            Some(mixed.as_str())
        );
        view.click("redo");
        assert_eq!(
            view.node("bold").text("accessible-description"),
            Some(active.as_str())
        );
    }

    #[test]
    fn two_paragraph_edits_selection_and_history_share_one_surface() {
        let _registration = word_meter::register().unwrap();
        let initial = "Rain\nWind\nSun";
        let mut ui = UiDriver::headless(
            editor(RichDocument::from_text(initial)).unwrap(),
            Size::new(920., 600.),
        );
        ui.update(|app| app.invoke_select_range(1, 8));
        assert_eq!(ui.focused(), Some("body"));
        ui.click("bold");
        assert_eq!(ui.component().get_formatted().runs().len(), 2);
        ui.click("italic");
        assert!(
            ui.component()
                .get_formatted()
                .runs()
                .iter()
                .all(|r| r.style.bold && r.style.italic)
        );
        ui.click("undo");
        assert!(
            ui.component()
                .get_formatted()
                .runs()
                .iter()
                .all(|r| r.style.bold && !r.style.italic)
        );
        ui.click("redo");
        assert!(
            ui.component()
                .get_formatted()
                .runs()
                .iter()
                .all(|r| r.style.italic)
        );
        ui.click("body");
        ui.fill_focused("北风\n北风\n👩‍💻");
        assert_eq!(ui.component().get_characters(), 7);
        ui.update(|app| {
            app.set_query("北风".into());
            app.set_replacement("风".into());
        });
        ui.click("next");
        assert_eq!(
            ui.component().get_selected_end() - ui.component().get_selected_start(),
            6
        );
        ui.click("all");
        assert_eq!(ui.component().get_draft(), "风\n风\n👩‍💻");
        ui.click("undo");
        assert_eq!(ui.component().get_draft(), "北风\n北风\n👩‍💻");
        ui.click("meter");
        assert!(ui.component().get_show_characters());
        assert_eq!(ui.component().get_last_count(), 7);
    }
}
