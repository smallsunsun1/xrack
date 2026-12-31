//! A real, hidden winit window and the OS input context on its owning thread.
//! This test verifies the candidate and composition rectangles given to Windows.
//! It never injects keyboard input or changes the user's active keyboard.
use windows_sys::Win32::{
    Foundation::HWND,
    UI::Input::{
        Ime::{
            CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, HIMC, ImmGetCandidateWindow,
            ImmGetCompositionWindow, ImmGetContext, ImmReleaseContext,
        },
        KeyboardAndMouse::GetKeyboardLayout,
    },
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::{run_on_demand::EventLoopExtRunOnDemand, windows::EventLoopBuilderExtWindows},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowId},
};
use xrack_layout::{Interaction, Size, TextPosition, layout};
use xrack_renderer_wgpu::TextSystem;
use xrack_runtime::{Length, Node, StyledText};

struct Context(HWND, HIMC);
impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: this is the context borrowed from this window on this thread.
        unsafe {
            ImmReleaseContext(self.0, self.1);
        }
    }
}

fn check(window: &Window, text: &mut TextSystem, origin: f64) {
    let RawWindowHandle::Win32(handle) = window.window_handle().unwrap().as_raw() else {
        panic!("expected HWND")
    };
    let native = handle.hwnd.get() as HWND;
    window.set_ime_allowed(true);
    // SAFETY: the window is alive on its creating thread for the duration of this scope.
    let context = Context(native, unsafe { ImmGetContext(native) });
    assert!(
        !context.1.is_null(),
        "No input context on this Windows desktop"
    );
    // SAFETY: thread ID zero asks only for the current thread's input locale.
    let language = unsafe { GetKeyboardLayout(0) } as usize & 0xffff;
    eprintln!(
        "Windows keyboard language 0x{language:04X}, scale {}",
        window.scale_factor()
    );

    for (case,rich) in [
        ("inline",StyledText::from_markdown("**Draft 北风** 👩‍💻 العربية").unwrap()),
        ("quote",StyledText::from_html(r#"<blockquote><p style="line-height:150%;text-indent:12px"><span style="font-weight:600;letter-spacing:1px">Draft 北风</span> 👩‍💻 العربية</p></blockquote>"#).unwrap()),
        ("table",StyledText::from_html(r#"<table width="100%" cellpadding="4"><tr><td colspan="2">Title</td></tr><tr><td>Left</td><td width="75%">First<br>Draft 北风 👩‍💻 العربية</td></tr></table>"#).unwrap()),
    ] {
        let mut root = Node::new("Window", None);
        let mut area = Node::new("TextArea", Some("editor"));
        let start=rich.text().find("Draft").unwrap();
    let value = rich.text().to_owned();
    for (prop, number) in [
        ("x", origin),
        ("y", 20.),
        ("width", 410.),
        ("height", 140.),
        ("font-size", 22.),
    ] {
        area.set_property(prop, Length(number).into());
    }
    area.set_property("text", value.clone().into());
    area.set_property("styled-content", rich.into());
    root.children.push(area);
    let rects = layout(&root, Size::new(650., 240.), text);
    let mut input = Interaction::default();
    let target = input.accessibility_target(&root, &rects, &[0]).unwrap();
    input.focus_target(&root, &rects, target);
    input.sync_editor(&root);
    let mut previous = None;
    for (prefix, marked) in [
        ("Draft ", "拼音"),
        ("Draft 北风 ", "👩‍💻"),
        ("Draft 北风 👩‍💻 ", "مرحبا"),
    ] {
        let edit = input.editor.as_mut().unwrap();
        edit.place_caret(
            &value,
            TextPosition {
                offset: start+prefix.len(),
                trailing: false,
            },
            false,
        );
        edit.set_preedit(marked.into(), Some((marked.len(), marked.len())));
        let rect = text
            .editor_ime_area(&mut input, &root, &rects, true)
            .unwrap();
        let point = crate::application::ImeBackend::new(window).origin(rect);
        let size = LogicalSize::new(rect.width, rect.height);
        window.set_ime_cursor_area(point, size);
        let mut candidates = CANDIDATEFORM::default();
        let mut composition = COMPOSITIONFORM::default();
        // SAFETY: the input context is valid and both outputs are writable.
        unsafe {
            assert_ne!(ImmGetCandidateWindow(context.1, 0, &mut candidates), 0);
            assert_ne!(ImmGetCompositionWindow(context.1, &mut composition), 0);
        }
        let PhysicalPosition { x, y } = point.to_physical::<i32>(window.scale_factor());
        let PhysicalSize { width, height } = size.to_physical::<i32>(window.scale_factor());
        assert_eq!(candidates.dwStyle, CFS_EXCLUDE);
        assert_eq!(
            (candidates.ptCurrentPos.x, candidates.ptCurrentPos.y),
            (x, y)
        );
        let clip = candidates.rcArea;
        assert_eq!(
            (clip.left, clip.top, clip.right, clip.bottom),
            (x, y, x + width, y + height)
        );
        assert_eq!(composition.dwStyle, CFS_POINT);
        assert_eq!(
            (composition.ptCurrentPos.x, composition.ptCurrentPos.y),
            (x, y + height)
        );
        assert_ne!(previous, Some((x, y)));
        previous = Some((x, y));
        assert!(rect.height>=1. && rect.x>=origin as f32 && rect.x<origin as f32+411.);
        assert_eq!(root.children[0].text("text"),Some(value.as_str()));
        eprintln!("{case} marked text {marked}, candidate at {x},{y}, area {width}x{height}");
    }
    }
    drop(context);
    window.set_ime_allowed(false);
}

#[derive(Default)]
struct Probe(bool);
impl ApplicationHandler<crate::desktop::DesktopEvent> for Probe {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let mut text = TextSystem::system().unwrap();
        let open = || {
            el.create_window(
                Window::default_attributes()
                    .with_title("XRack input test")
                    .with_visible(false)
                    .with_inner_size(LogicalSize::new(650., 240.)),
            )
            .unwrap()
        };
        let first = open();
        let second = open();
        check(&first, &mut text, 0.);
        check(&second, &mut text, 110.);
        check(&first, &mut text, 0.);
        self.0 = true;
        el.exit();
    }
    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

#[test]
#[ignore = "requires an interactive Windows desktop with an installed IME"]
fn windows_ime_rectangles_follow_rich_text_between_windows() {
    let mut events = EventLoop::<crate::desktop::DesktopEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .unwrap();
    let mut probe = Probe::default();
    events.run_app_on_demand(&mut probe).unwrap();
    assert!(probe.0);
    if let Some(log) = std::env::var_os("XRACK_TEST_IMM_LOG") {
        super::windows_composition::check(&mut events, std::path::Path::new(&log));
    }
}
