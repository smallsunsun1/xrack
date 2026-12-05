use native_modules_ui::{BrowserDemo, DocumentDemo};
use std::{cell::RefCell, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;
use xrack_interpreter::{Instance, Program};
use xrack_platform_winit::{
    EmbeddedAccessibility, EmbeddedPoint, EmbeddedPointer, WebViewOptions, offscreen_view, run,
    run_desktop,
};
use xrack_runtime::{
    DocumentBlockKind, DocumentPosition, DocumentSelection, RichDocument, StyledText, TextStyle,
};

fn paragraph(document: &RichDocument) -> StyledText {
    match &document.blocks()[0].kind {
        DocumentBlockKind::Paragraph(text) => text.clone(),
        DocumentBlockKind::Image { .. } => StyledText::from_plain_text(""),
    }
}

fn edit(document: &mut RichDocument, draft: &str) -> Result<(), String> {
    let text = paragraph(document);
    let old = text.text();
    if old == draft {
        return Ok(());
    }
    let prefix: usize = old
        .graphemes(true)
        .zip(draft.graphemes(true))
        .take_while(|(a, b)| a == b)
        .map(|(grapheme, _)| grapheme.len())
        .sum();
    let suffix: usize = old[prefix..]
        .graphemes(true)
        .rev()
        .zip(draft[prefix..].graphemes(true).rev())
        .take_while(|(a, b)| a == b)
        .map(|(grapheme, _)| grapheme.len())
        .sum();
    let block = document.blocks()[0].id;
    let selection = DocumentSelection {
        anchor: DocumentPosition {
            block,
            byte: prefix,
        },
        focus: DocumentPosition {
            block,
            byte: old.len() - suffix,
        },
    };
    document
        .replace(selection, &draft[prefix..draft.len() - suffix])
        .map_err(|err| err.to_string())
}

fn bold(document: &mut RichDocument, start: i64, end: i64) -> Result<(), String> {
    let block = document.blocks()[0].id;
    let position = |byte| usize::try_from(byte).map(|byte| DocumentPosition { block, byte });
    let selection = DocumentSelection {
        anchor: position(start).map_err(|err| err.to_string())?,
        focus: position(end).map_err(|err| err.to_string())?,
    };
    document
        .select(selection)
        .and_then(|()| {
            document.apply_style(TextStyle {
                bold: true,
                ..TextStyle::default()
            })
        })
        .map_err(|err| err.to_string())
}

fn document_ui() -> DocumentDemo {
    let mut ui = DocumentDemo::new();
    let document = Rc::new(RefCell::new(RichDocument::from_text(
        "Select and format this text",
    )));
    let initial = paragraph(&document.borrow());
    ui.set_draft(initial.text().to_owned());
    ui.set_preview_text(initial);
    let weak = ui.as_weak();
    let edits = document.clone();
    ui.on_edit_paragraph(move |text| {
        let mut doc = edits.borrow_mut();
        if let Err(error) = edit(&mut doc, &text) {
            eprintln!("{error}");
        } else if let Some(mut ui) = weak.upgrade() {
            ui.set_preview_text(paragraph(&doc));
        }
    });
    let weak = ui.as_weak();
    let styles = document.clone();
    ui.on_bold_selection(move |start, end| {
        let mut doc = styles.borrow_mut();
        if let Err(error) = bold(&mut doc, start, end) {
            eprintln!("{error}");
        } else if let Some(mut ui) = weak.upgrade() {
            ui.set_preview_text(paragraph(&doc));
        }
    });
    for redo in [false, true] {
        let weak = ui.as_weak();
        let history = document.clone();
        let callback = move || {
            let mut doc = history.borrow_mut();
            let changed = if redo { doc.redo() } else { doc.undo() };
            if changed && let Some(mut ui) = weak.upgrade() {
                let text = paragraph(&doc);
                ui.set_draft(text.text().to_owned());
                ui.set_preview_text(text);
            }
        };
        if redo {
            ui.on_redo_edit(callback)
        } else {
            ui.on_undo_edit(callback)
        };
    }
    ui
}

fn interpreted(name: &str) -> Result<Instance, String> {
    let prepared =
        xrack_compiler::prepare_preview(include_str!("demo.xr"), "demo.xr", Default::default())
            .map_err(|err| err.to_string())?;
    Program::from_module(&prepared.module)
        .and_then(|program| program.create(name))
        .map_err(|err| err.to_string())
}

fn embedded_check() -> Result<(), String> {
    let mut aot = offscreen_view(document_ui(), [960, 488], 2.0)?;
    let instance = interpreted("DocumentDemo")?;
    instance
        .set("draft", "Select and format this text".to_owned().into())
        .map_err(|err| err.to_string())?;
    let mut interp = offscreen_view(instance, [960, 488], 2.0)?;
    let point = EmbeddedPoint { x: 104.0, y: 33.0 };
    for view in [&mut aot, &mut interp] {
        view.set_focused(true);
        view.snapshot()?;
        view.pointer(EmbeddedPointer::Down(point));
        view.pointer(EmbeddedPointer::Up(point));
        if !view.begin_composition(1)
            || !view.update_composition(1, "世界".into())
            || !view.commit_composition(1, "世界")
        {
            return Err("embedded text composition failed".into());
        }
        view.resize([720, 420], 1.5)?;
        let pixels = view.snapshot()?;
        if pixels.rgba.len() != 720 * 420 * 4
            || pixels.layout.bounds.width != 480.0
            || pixels.layout.bounds.height != 280.0
        {
            return Err("embedded resize or pixel readback failed".into());
        }
        let frame = view.frame_context().ok_or("embedded frame is absent")?.0;
        if !frame
            .scene()
            .find("entry")
            .and_then(|entry| entry.text("text"))
            .is_some_and(|text| text.contains("世界"))
        {
            return Err("embedded composition was not applied".into());
        }
        if EmbeddedAccessibility::default().update(view).is_none() {
            return Err("embedded accessibility update is absent".into());
        }
    }
    println!(
        "Embedded AOT and interpreter passed pointer, IME, resize, readback and accessibility"
    );
    Ok(())
}

fn browser(url: String) -> Result<(), String> {
    let mut handle = None;
    run_desktop(|desktop| {
        let window = desktop.open(BrowserDemo::new())?;
        handle = Some(window.attach_web_view(WebViewOptions {
            anchor: "browser-slot".to_owned(),
            url,
            enable_messages: false,
        })?);
        Ok(())
    })
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn web_check(use_interpreter: bool) -> Result<(), String> {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        time::{Duration, Instant},
    };
    use xrack_platform_winit::{DesktopWindow, WebView, WebViewStatus};

    let server = TcpListener::bind("127.0.0.1:0").map_err(|err| err.to_string())?;
    let url = format!(
        "http://{}/",
        server.local_addr().map_err(|err| err.to_string())?
    );
    std::thread::spawn(move || {
        for connection in server.incoming() {
            let Ok(mut stream) = connection else { break };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut request = String::new();
            {
                let mut reader = BufReader::new(&stream);
                if reader.read_line(&mut request).is_err() {
                    continue;
                }
                let mut header = String::new();
                while reader.read_line(&mut header).is_ok_and(|bytes| bytes > 2) {
                    header.clear();
                }
            }
            let body = if request.starts_with("GET /frame ") {
                r#"<script>
                    const send = window.xrackPostMessage
                        ?? window.webkit?.messageHandlers?.xrack?.postMessage.bind(window.webkit.messageHandlers.xrack)
                        ?? window.chrome?.webview?.postMessage.bind(window.chrome.webview);
                    if (send) send("iframe");
                    </script>"#
            } else {
                r#"<!doctype html><meta charset="utf-8"><title>XRack native WebView</title>
                    <iframe src="/frame"></iframe>
                    <script>
                    const send = window.xrackPostMessage
                        ?? window.webkit?.messageHandlers?.xrack?.postMessage.bind(window.webkit.messageHandlers.xrack)
                        ?? window.chrome?.webview?.postMessage.bind(window.chrome.webview);
                    window.addEventListener("xrack", (event) => send("reply:" + event.data));
                    window.addEventListener("load", () => send("ready"));
                    </script>"#
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });

    let outcome = Rc::new(RefCell::new(None));
    let report = outcome.clone();
    run_desktop(move |desktop| {
        let browser = Rc::new(RefCell::new(None::<(DesktopWindow, WebView)>));
        let state = browser.clone();
        let start = Instant::now();
        let poll = move || {
            if report.borrow().is_some() {
                return;
            }
            let state = state.borrow();
            let Some((window, web)) = state.as_ref() else {
                return;
            };
            let result = match (web.status(), web.take_message()) {
                (WebViewStatus::Failed(error), _) => Some(Err(error)),
                (_, Some(message)) if message == "ready" => {
                    web.post_message("你好 🧪").err().map(Err)
                }
                (_, Some(message)) if message == "reply:你好 🧪" => Some(
                    web.is_visible()
                        .then_some(())
                        .ok_or("WebView anchor is not visible".into()),
                ),
                (_, Some(message)) => Some(Err(format!("unexpected WebView message: {message}"))),
                _ if start.elapsed() > Duration::from_secs(12) => {
                    Some(Err("WebView message timed out".into()))
                }
                _ => None,
            };
            if let Some(result) = result {
                *report.borrow_mut() = Some(result);
                let _ = window.close();
            }
        };
        let window = if use_interpreter {
            let ui = interpreted("BrowserDemo")?;
            ui.set("watch-page", true.into())
                .map_err(|err| err.to_string())?;
            ui.on(
                "poll-page",
                Rc::new(move |_| {
                    poll();
                    Ok(None)
                }),
            )
            .map_err(|err| err.to_string())?;
            desktop.open(ui)?
        } else {
            let mut ui = BrowserDemo::new();
            ui.set_watch_page(true);
            ui.on_poll_page(poll);
            desktop.open(ui)?
        };
        let web = window.attach_web_view(WebViewOptions {
            anchor: "browser-slot".into(),
            url,
            enable_messages: true,
        })?;
        *browser.borrow_mut() = Some((window, web));
        Ok(())
    })?;
    outcome
        .take()
        .ok_or("WebView window closed before the round trip")??;
    println!("WebView exchanged Unicode messages and ignored the iframe");
    Ok(())
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        None => run(document_ui()),
        Some("--embedded-check") => embedded_check(),
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        Some("--web-check") => web_check(args.next().as_deref() == Some("--interpret")),
        Some("--web") => browser(args.next().ok_or("pass a URL to --web")?),
        Some(_) => Err(
            "usage: native_modules [--embedded-check | --web URL | --web-check [--interpret]]"
                .into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_layout::{FocusObservers, Size};
    use xrack_runtime::{Component, Value};
    use xrack_testing::UiDriver;

    fn format_selection(driver: &mut UiDriver<impl Component>) -> StyledText {
        driver.click("entry");
        driver.edit_focused(xrack_layout::EditAction::SelectAll);
        FocusObservers::default().sync(driver.input(), driver.scene(), driver.layout(), true);
        driver.click("bold");
        driver
            .node("document-preview")
            .styled_text("text")
            .unwrap()
            .clone()
    }

    #[test]
    fn selection_formats_the_same_text_in_aot_and_interpreter() {
        let instance = interpreted("DocumentDemo").unwrap();
        let initial = "Select and format this text";
        instance.set("draft", initial.to_owned().into()).unwrap();
        let document = Rc::new(RefCell::new(RichDocument::from_text(initial)));
        let weak = instance.as_weak();
        instance
            .on(
                "bold-selection",
                Rc::new(move |values| {
                    let [Value::Int(start), Value::Int(end)] = values else {
                        return Err("missing offsets".into());
                    };
                    let mut document = document.borrow_mut();
                    bold(&mut document, *start, *end)?;
                    let instance = weak.upgrade().ok_or("document has closed")?;
                    instance
                        .set("preview-text", Value::StyledText(paragraph(&document)))
                        .map_err(|err| err.to_string())?;
                    Ok(None)
                }),
            )
            .unwrap();
        let viewport = Size::new(480.0, 244.0);
        let aot = format_selection(&mut UiDriver::headless(document_ui(), viewport));
        let interpreter = format_selection(&mut UiDriver::headless(instance, viewport));
        assert_eq!(aot.text(), interpreter.text());
        assert_eq!(aot.runs(), interpreter.runs());
        assert_eq!(aot.runs().len(), 1);
        assert!(aot.runs()[0].style.bold);
        assert_eq!(aot.runs()[0].end, initial.len());
    }
}
