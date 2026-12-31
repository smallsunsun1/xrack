//! Run only on the private desktop created by check-imm.py. Windows owns the
//! input context and delivers the events. The test supplies the conversion.
use crate::{
    Application, LocalExecutor, Target,
    desktop::{self, DesktopEvent},
};
use std::sync::Arc;
use std::{
    fs::File,
    io::Write,
    path::Path,
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_NCACTIVATE};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::Input::{
        Ime::{
            CPS_CANCEL, CPS_COMPLETE, HIMC, ImmAssociateContext, ImmCreateContext,
            ImmDestroyContext, ImmGetContext, ImmNotifyIME, ImmReleaseContext,
            ImmSetCompositionStringW, ImmSetOpenStatus, NI_COMPOSITIONSTR, SCS_SETSTR,
        },
        KeyboardAndMouse::{GetFocus, SetFocus},
    },
};
use winit::{
    application::ApplicationHandler,
    event::{Ime, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::run_on_demand::EventLoopExtRunOnDemand,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowId},
};
use xrack_layout::TextPosition;
use xrack_runtime::{Component, InputRoute, Node, StyledText};

struct Editor {
    value: StyledText,
    edits: usize,
    revision: i64,
}

impl Component for Editor {
    fn render(&self) -> Node {
        let mut field = Node::new("TextArea", Some("draft"));
        field.set_property("document-revision", self.revision.into());
        field.set_editable_styled_text(self.value.clone());
        let mut root = Node::new("Window", None);
        for node in [&mut root, &mut field] {
            node.set_property("width", xrack_runtime::Length(560.).into());
            node.set_property("height", xrack_runtime::Length(160.).into());
        }
        root.children.push(field);
        root
    }
    fn dispatch(&mut self, _: &str, _: &str) -> bool {
        false
    }
    fn route_input(&mut self, scene: &Node, _: &[usize], event: InputRoute<'_>) -> bool {
        let Some(value) =
            event
                .event()
                .styled_update(&scene.children[0], &self.value, self.revision)
        else {
            return false;
        };
        self.value = value;
        self.edits += 1;
        true
    }
}

struct Session {
    window: Arc<Window>,
    hwnd: HWND,
    context: HIMC,
    previous: HIMC,
}

impl Session {
    fn new(window: Arc<Window>, app: &mut Application<Editor>) -> Self {
        window.set_visible(false);
        let RawWindowHandle::Win32(handle) = window.window_handle().unwrap().as_raw() else {
            panic!("expected HWND")
        };
        let hwnd = handle.hwnd.get() as HWND;
        // SAFETY: This test thread owns the hidden window. A private desktop
        // receives no foreground activation. Supply the non-client notification
        // to our own event loop without switching desktops or sending keys.
        unsafe {
            SetFocus(hwnd);
            assert_eq!(GetFocus(), hwnd);
            SendMessageW(hwnd, WM_NCACTIVATE, 1, -1);
        }
        assert!(window.has_focus(), "Private test window needs active focus");
        app.refresh_after_update(true);
        select_emoji(app);
        // SAFETY: This private HWND and the new context belong to this test
        // thread. Never change the open status of the inherited context.
        unsafe {
            let context = ImmCreateContext();
            assert!(!context.is_null());
            let previous = ImmAssociateContext(hwnd, context);
            let session = Self {
                window,
                hwnd,
                context,
                previous,
            };
            assert_ne!(ImmSetOpenStatus(context, 1), 0);
            session
        }
    }

    fn verify_context(&self) {
        // SAFETY: Read the current association on the HWND owner thread and
        // release the borrowed reference before testing its identity.
        unsafe {
            let current = ImmGetContext(self.hwnd);
            if !current.is_null() {
                ImmReleaseContext(self.hwnd, current);
            }
            assert_eq!(
                current, self.context,
                "XRack replaced the active IME context"
            );
        }
    }

    fn send(&self, step: Step) {
        self.verify_context();
        // SAFETY: Keep the private context active and the UTF-16 source
        // alive throughout the synchronous call. Lengths are bytes.
        let accepted = unsafe {
            match step {
                Step::Mark(text) => {
                    let value: Vec<u16> = text.encode_utf16().collect();
                    ImmSetCompositionStringW(
                        self.context,
                        SCS_SETSTR,
                        value.as_ptr().cast(),
                        (2 * value.len()) as u32,
                        std::ptr::null(),
                        0,
                    )
                }
                Step::Cancel => ImmNotifyIME(self.context, NI_COMPOSITIONSTR, CPS_CANCEL, 0),
                Step::Replace | Step::Complete => {
                    ImmNotifyIME(self.context, NI_COMPOSITIONSTR, CPS_COMPLETE, 0)
                }
            }
        };
        assert_ne!(accepted, 0, "Windows refused {step:?}");
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: Restore the previous association before either owner is dropped.
        unsafe {
            ImmAssociateContext(self.hwnd, self.previous);
            ImmDestroyContext(self.context);
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Mark(&'static str),
    Cancel,
    Replace,
    Complete,
}

const STEPS: &[Step] = &[
    Step::Mark("拼🚀音"),
    Step::Cancel,
    Step::Mark("过期"),
    Step::Replace,
    Step::Mark("ni"),
    Step::Mark("nihao"),
    Step::Mark("你好"),
    Step::Complete,
];

struct Probe {
    proxy: EventLoopProxy<DesktopEvent>,
    app: Application<Editor>,
    session: Option<Session>,
    log: File,
    index: usize,
    stale_seen: bool,
    waiting: Option<Instant>,
}

impl ApplicationHandler<DesktopEvent> for Probe {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.session.is_some() {
            return;
        }
        let window = desktop::mount_ime_test(&mut self.app, self.proxy.clone(), el)
            .unwrap_or_else(|error| panic!("Could not mount IME test window: {error}"));
        self.app.focus_active = true;
        self.app.input.set_editor_window_active(true);
        self.app.input.focused = Some(Target::from_node(
            vec![0],
            &self.app.frame.scene().children[0],
            true,
            None,
        ));
        self.session = Some(Session::new(window, &mut self.app));
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let Some(&step) = STEPS.get(self.index) else {
            el.exit();
            return;
        };
        if let Some(start) = self.waiting {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "Missing IME event for {step:?}"
            );
        } else {
            if matches!(step, Step::Replace) {
                // Keep text, styling, selection and editor identity identical.
                // Only the revision tells the two documents apart.
                self.app.component.revision += 1;
                self.app.refresh_after_update(true);
                select_emoji(&mut self.app);
            }
            self.waiting = Some(Instant::now());
            session.send(step);
        }
        el.set_control_flow(ControlFlow::WaitUntil(
            Instant::now() + Duration::from_millis(30),
        ));
    }

    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let WindowEvent::Ime(ime) = event else { return };
        if self.session.as_ref().is_none_or(|s| s.window.id() != id) {
            return;
        }
        writeln!(self.log, "Received {ime:?}").unwrap();
        self.app.handle_ime(ime.clone());
        self.session.as_ref().unwrap().verify_context();
        let Some(&step) = STEPS.get(self.index).filter(|_| self.waiting.is_some()) else {
            return;
        };
        let editor = self.app.input.editor.as_ref().unwrap();
        let field = &self.app.component;
        if !matches!(step, Step::Complete) {
            assert_eq!(field.edits, 0);
            assert_eq!(field.value.text(), "A🚀B العربية");
            assert_eq!(editor.selection(field.value.text()), 1.."A🚀".len());
        }
        match (step, ime) {
            (Step::Mark(expected), Ime::Preedit(text, _)) if text == expected => {
                assert_eq!(editor.preedit, expected);
                assert_eq!(editor.preedit_cursor, Some(expected.len()));
            }
            (Step::Cancel, Ime::Disabled) => assert!(!editor.is_composing()),
            (Step::Replace, Ime::Commit(text)) if text == "过期" => {
                self.stale_seen = true;
                return;
            }
            (Step::Replace, Ime::Disabled) => {
                assert!(self.stale_seen && !editor.is_composing());
            }
            (Step::Complete, Ime::Disabled) => {
                assert_eq!(field.edits, 1);
                assert_eq!(field.value.text(), "A你好B العربية");
                assert!(field.value.spans(1.."A你好".len()).all(|(_, s, _)| s.bold));
            }
            _ => return,
        }
        self.index += 1;
        self.waiting = None;
    }
}

fn select_emoji(app: &mut Application<Editor>) {
    app.input.sync_editor(app.frame.scene());
    app.input.editor.as_mut().unwrap().set_selection(
        app.component.value.text(),
        1,
        TextPosition {
            offset: "A🚀".len(),
            trailing: true,
        },
    );
}

pub(super) fn check(events: &mut EventLoop<DesktopEvent>, output: &Path) {
    let field = Editor {
        value: StyledText::from_html("<b>A🚀B</b> العربية").unwrap(),
        edits: 0,
        revision: 1,
    };
    let app = Application::new(field, LocalExecutor::new(|| {}));
    let initial = app.component.value.clone();
    let mut probe = Probe {
        proxy: events.create_proxy(),
        app,
        session: None,
        log: File::create_new(output).unwrap(),
        index: 0,
        stale_seen: false,
        waiting: None,
    };
    events.run_app_on_demand(&mut probe).unwrap();
    assert_eq!(probe.index, STEPS.len());
    assert_eq!(probe.app.component.edits, 1);
    let app = &mut probe.app;
    assert_eq!(
        app.frame.scene().children[0].editable_styled_text(),
        Some(&app.component.value)
    );
    assert!(
        app.input
            .replay_text_edit(&mut app.component, app.frame.scene(), false)
    );
    assert_eq!(app.component.value, initial);
    app.refresh_after_update(true);
    assert!(
        !app.input
            .replay_text_edit(&mut app.component, app.frame.scene(), false)
    );
    writeln!(
        probe.log,
        "Passed Windows IMM preedit, cancellation, stale revision, single styled commit and undo."
    )
    .unwrap();
}
