//! The same UI is a standalone Cargo app and a Bazel test fixture.
mod storage;

use std::{cell::RefCell, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;
use xrack::{DocumentError, DocumentMark, RichDocument, StyledText, TextStyle};

#[cfg(not(xrack_bazel))]
xrack::include_modules!();
#[cfg(xrack_bazel)]
use document_editor_ui::{EditCommand, Editor};

#[cfg(test)]
mod derive_example;
#[cfg(all(test, xrack_bazel))]
mod parity;

const SAMPLE: &str = "# A field guide to small things\n\nSelect text in **more than one paragraph**, then choose Bold or Italic. The caret follows the new letter widths.\n\nA red kite turns above the river. A second kite appears over the trees.\n\nTry searching for *kite*, replacing all matches and undoing the change. Click the word counter to switch units.";

fn publish(
    ui: &mut Editor,
    doc: &RichDocument,
    restore: bool,
    status: &str,
) -> Result<(), DocumentError> {
    let styled = doc.styled_text()?;
    let text = styled.text();
    if ui.get_draft() != text {
        ui.set_draft(text.to_owned());
    }
    ui.set_words(text.unicode_words().count() as i64);
    ui.set_characters(text.graphemes(true).count() as i64);
    ui.set_formatted(styled);
    ui.set_undo_ready(doc.can_undo());
    ui.set_redo_ready(doc.can_redo());
    ui.set_status(status.to_owned());
    if restore {
        let (anchor, focus) = doc.selection_offsets()?;
        ui.invoke_select_range(anchor as i64, focus as i64);
    }
    Ok(())
}

fn command(
    ui: &mut Editor,
    doc: &mut RichDocument,
    command: EditCommand,
    a: i64,
    b: i64,
) -> Result<(), DocumentError> {
    use EditCommand::*;
    let index = |n: i64| usize::try_from(n).map_err(|_| DocumentError::InvalidPosition);
    if !matches!(command, Undo | Redo) {
        doc.select_offsets(index(a)?, index(b)?)?;
    }
    let status = match command {
        Undo => {
            doc.undo();
            "Undo".to_owned()
        }
        Redo => {
            doc.redo();
            "Redo".to_owned()
        }
        Find => {
            if !doc.find_next(&ui.get_query(), true)? {
                ui.set_status("No matches".to_owned());
                return Ok(());
            }
            "Match selected".to_owned()
        }
        Replace => {
            let query = ui.get_query();
            let text = doc.plain_text()?;
            if query.is_empty()
                || (&text[index(a.min(b))?..index(a.max(b))?] != query
                    && !doc.find_next(&query, true)?)
            {
                ui.set_status("No matches".to_owned());
                return Ok(());
            }
            doc.replace_selection(&ui.get_replacement())?;
            "Replaced one match".to_owned()
        }
        ReplaceAll => {
            let count = doc.replace_all(&ui.get_query(), &ui.get_replacement())?;
            format!("Replaced {count} matches")
        }
        style => {
            if a == b {
                ui.set_status("Select text to format".to_owned());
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
            "Selection formatted".to_owned()
        }
    };
    publish(ui, doc, true, &status)
}

fn editor(doc: RichDocument) -> Result<Editor, DocumentError> {
    let mut ui = Editor::new();
    let saved = Rc::new(RefCell::new(doc.styled_text()?));
    publish(&mut ui, &doc, false, "Ready")?;
    let session = Rc::new(RefCell::new(doc));
    connect_files(&mut ui, session.clone(), saved.clone());
    let initial = saved.clone();
    let edits = session.clone();
    let weak = ui.as_weak();
    ui.on_edit(move |value| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let mut doc = edits.borrow_mut();
        if let Err(err) = doc
            .sync_text(&value)
            .and_then(|_| publish(&mut ui, &doc, false, "Editing"))
        {
            ui.set_status(err.to_string());
        }
        ui.set_modified(ui.get_formatted() != *initial.borrow());
    });
    let weak = ui.as_weak();
    ui.on_command(move |action, a, b| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        if let Err(err) = command(&mut ui, &mut session.borrow_mut(), action, a, b) {
            ui.set_status(err.to_string());
        }
        ui.set_modified(ui.get_formatted() != *saved.borrow());
    });
    Ok(ui)
}

fn connect_files(
    ui: &mut Editor,
    session: Rc<RefCell<RichDocument>>,
    saved: Rc<RefCell<StyledText>>,
) {
    let weak = ui.as_weak();
    let latest = saved.clone();
    ui.on_load_file(move |path| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let result = storage::read(path.as_ref()).and_then(|next| {
            publish(&mut ui, &next, true, "Opened").map_err(std::io::Error::other)?;
            *session.borrow_mut() = next;
            *latest.borrow_mut() = ui.get_formatted();
            ui.set_modified(false);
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
        let snapshot = ui.get_formatted();
        match storage::save(path.as_ref(), &snapshot) {
            Ok(()) => {
                *saved.borrow_mut() = snapshot;
                ui.set_modified(false);
                ui.set_status("Saved".into());
            }
            Err(error) => ui.set_status(error.to_string()),
        }
    });
}

fn main() -> Result<(), String> {
    let _registration = word_meter::register()?;
    let mut args = std::env::args_os().skip(1).peekable();
    let snapshot = if args.peek().is_some_and(|arg| arg == "--snapshot") {
        args.next();
        Some(args.next().ok_or("expected a PNG output path")?)
    } else {
        None
    };
    let document = if let Some(path) = args.next() {
        storage::read(path.as_ref()).map_err(|e| e.to_string())?
    } else {
        let initial = StyledText::from_markdown(SAMPLE).map_err(|e| e.to_string())?;
        RichDocument::from_styled_text(initial).map_err(|e| e.to_string())?
    };
    let ui = editor(document).map_err(|e| e.to_string())?;
    if let Some(path) = snapshot {
        let mut view = xrack::offscreen_view(ui, [1840, 1200], 2.0)?;
        return view.snapshot()?.save_png(path);
    }
    xrack::run(ui)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack::layout::Size;
    use xrack_testing::UiDriver;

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
