#![cfg(test)]

use remote_image_ui::ImageViewer;
use runfiles::Runfiles;
use std::{rc::Rc, time::Duration};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::{
    CanvasFrameResult, CanvasImageRequest, Component, Image, ImageFormat, Node, WindowRegistrations,
};
use xrack_testing::{Size, UiDriver};

const BLUE: Image = Image::Embedded {
    format: ImageFormat::Rgba8,
    bytes: &[0, 0, 255, 255],
    size: [1, 1],
};
const RED: Image = Image::Embedded {
    format: ImageFormat::Rgba8,
    bytes: &[255, 0, 0, 255],
    size: [1, 1],
};

fn pending_resource(scene: &Node) -> Option<(Rc<WindowRegistrations>, CanvasImageRequest)> {
    if let Some(registrations) = scene.window_registrations()
        && let Some(request) = registrations
            .canvas
            .as_ref()
            .and_then(|canvas| canvas.pending_images().next())
            .cloned()
    {
        return Some((registrations, request));
    }
    scene.children.iter().find_map(pending_resource)
}

fn respond(
    registrations: &WindowRegistrations,
    request: &CanvasImageRequest,
    image: Image,
    error: &str,
) {
    let mut result = CanvasFrameResult::new(request.id);
    result.image = image;
    result.error = error.into();
    assert!(registrations.canvas.as_ref().unwrap().finish_image(result));
}

fn exercise<C: Component>(component: C, set_url: impl Fn(&mut C, &str)) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 480.0));
    let first = "https://example.org/blue.png";
    let superseded = "https://example.org/red.png";
    let failing = "https://example.org/temporarily-unavailable.png";
    let display = |scene: &Node| {
        scene
            .find("photo")
            .unwrap()
            .image("source")
            .unwrap_or_default()
    };
    assert_eq!(
        ui.node("status-label").text("text"),
        Some("Enter an image URL")
    );
    assert!(pending_resource(ui.scene()).is_none());

    ui.update(|component| set_url(component, first));
    assert_eq!(ui.node("status-label").text("text"), Some("Loading image"));
    ui.advance_frame(Duration::from_millis(16));
    let (resource, request) = pending_resource(ui.scene()).unwrap();
    assert_eq!(request.source, first);
    assert_eq!(request.size, [640, 480]);
    respond(&resource, &request, BLUE, "");
    ui.update(|_| {});
    assert_eq!(ui.node("status-label").text("text"), Some("Image ready"));
    assert_eq!(display(ui.scene()), BLUE);

    ui.update(|component| set_url(component, superseded));
    ui.advance_frame(Duration::from_millis(16));
    let (old_resource, old_request) = pending_resource(ui.scene()).unwrap();
    assert_eq!(old_request.source, superseded);
    assert_eq!(display(ui.scene()), BLUE);
    ui.update(|component| set_url(component, failing));
    assert!(pending_resource(ui.scene()).is_none());
    respond(&old_resource, &old_request, RED, "");
    ui.advance_frame(Duration::from_millis(16));
    assert_eq!(display(ui.scene()), BLUE);
    let (resource, request) = pending_resource(ui.scene()).unwrap();
    assert_eq!(request.source, failing);
    respond(&resource, &request, Image::Empty, "HTTP 503");
    ui.update(|_| {});
    assert_eq!(
        ui.node("status-label").text("text"),
        Some("Image unavailable")
    );
    assert_eq!(display(ui.scene()), Image::Empty);

    ui.click("retry");
    ui.advance_frame(Duration::from_millis(16));
    let (resource, retry) = pending_resource(ui.scene()).unwrap();
    assert_ne!(retry.id, request.id);
    assert_eq!(retry.source, failing);
    respond(&resource, &retry, RED, "");
    ui.update(|_| {});
    assert_eq!(display(ui.scene()), RED);

    ui.click("clear");
    ui.advance_frame(Duration::from_millis(16));
    assert_eq!(display(ui.scene()), Image::Empty);
    assert_eq!(
        ui.node("status-label").text("text"),
        Some("Enter an image URL")
    );
    assert!(pending_resource(ui.scene()).is_none());
}

#[test]
fn remote_image_lifecycle_matches_aot_and_interpreter() -> Result<(), Box<dyn std::error::Error>> {
    exercise(ImageViewer::new(), |ui, url| {
        ui.set_selected_url(url.into())
    });
    exercise(interpreted_viewer()?, |ui, url| {
        ui.set("selected-url", HostValue::String(url.into()))
            .unwrap();
    });
    Ok(())
}

fn interpreted_viewer() -> Result<xrack_interpreter::Instance, Box<dyn std::error::Error>> {
    let file = Runfiles::create()?
        .rlocation(std::env::var("XRACK_REMOTE_IMAGE_SOURCE")?)
        .ok_or("missing remote image test source")?;
    let source = std::fs::read_to_string(&file)?;
    let compiled = xrack_compiler::compile(&source, file.to_str().ok_or("invalid XR path")?)?;
    Ok(load_mlir(&compiled.mlir)?.create("ImageViewer")?)
}

#[cfg(feature = "gpu")]
mod gpu {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::{TcpListener, TcpStream},
        sync::mpsc,
        time::Instant,
    };
    use xrack_layout::Interaction;
    use xrack_renderer_wgpu::{RenderDevice, Renderer};

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><rect width="8" height="4" fill="#2677df"/></svg>"##;

    fn load<C: Component>(
        component: C,
        set: impl FnOnce(&mut C, String),
        url: &str,
        renderer: &mut Renderer,
    ) -> Result<Vec<u8>, String> {
        let mut ui = UiDriver::headless(component, Size::new(390.0, 480.0));
        ui.update(|ui| set(ui, url.into()));
        ui.advance_frame(Duration::from_millis(16));
        let input = Interaction::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snapshot = renderer.snapshot(ui.scene(), 390, 480, 1.0, &input)?;
            let status = ui.node("status-label").text("text");
            if status == Some("Image ready") {
                return Ok(snapshot.rgba);
            }
            if status == Some("Image unavailable") || Instant::now() >= deadline {
                return Err(format!("image did not become ready for {url}: {status:?}"));
            }
            renderer.finish_canvas_frame(ui.scene(), &snapshot.layout);
            ui.update(|_| {});
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn read_request(stream: &mut TcpStream) -> std::io::Result<String> {
        // The listener polls for shutdown. On macOS an accepted socket
        // inherits its nonblocking mode and can report WouldBlock before
        // the client has written the final header.
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let path = line
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .to_owned();
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                break;
            }
        }
        Ok(path)
    }

    #[test]
    fn an_accepted_socket_waits_for_the_remaining_request_headers() -> std::io::Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let mut client = TcpStream::connect(listener.local_addr()?)?;
        let (mut stream, _) = listener.accept()?;
        // Force the inherited mode even on systems that reset it at accept.
        stream.set_nonblocking(true)?;
        client.write_all(b"GET /delayed.svg HTTP/1.1\r\n")?;
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(25));
            client.write_all(b"Host: localhost\r\n\r\n")
        });
        let request = read_request(&mut stream);
        sender.join().unwrap()?;
        assert_eq!(request?, "/delayed.svg");
        Ok(())
    }

    #[test]
    fn the_async_loader_draws_and_reuses_fresh_pixels_across_backends()
    -> Result<(), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let base = format!("http://{}", listener.local_addr()?);
        let (requests, received) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        let server = std::thread::spawn(move || -> std::io::Result<()> {
            while let Err(mpsc::TryRecvError::Empty) = stopped.try_recv() {
                let (mut stream, _) = match listener.accept() {
                    Ok(connection) => connection,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                let path = read_request(&mut stream)?;
                let header = match path.as_str() {
                    "/no-store.svg" => "max-age=60, no-store",
                    "/no-cache.svg" => "max-age=60, no-cache",
                    _ => "max-age=60",
                };
                if requests.send(path).is_err() {
                    return Ok(());
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: image/svg+xml\r\nCache-Control: {header}\r\nConnection: close\r\n\r\n{SVG}",
                    SVG.len()
                )?;
            }
            Ok(())
        });

        // Also join on a failed load, so a server I/O error is visible.
        let comparison = compare_loads(&base, &received);
        let _ = stop.send(());
        server.join().unwrap()?;
        comparison?;
        assert!(received.try_recv().is_err());
        Ok(())
    }

    fn compare_loads(
        base: &str,
        received: &mpsc::Receiver<String>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let device = pollster::block_on(RenderDevice::request(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        let mut renderer = Renderer::with_device(device)?;
        let aot = |renderer: &mut Renderer, url: &str| {
            load(
                ImageViewer::new(),
                ImageViewer::set_selected_url,
                url,
                renderer,
            )
        };
        let interpreter =
            |renderer: &mut Renderer, url: &str| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
                Ok(load(
                    interpreted_viewer()?,
                    |ui, url| ui.set("selected-url", HostValue::String(url)).unwrap(),
                    url,
                    renderer,
                )?)
            };
        let url = format!("{base}/cached.svg");
        let first = aot(&mut renderer, &url)?;
        assert_eq!(received.try_recv()?, "/cached.svg");
        let repeat = interpreter(&mut renderer, &url)?;
        assert!(
            received.try_recv().is_err(),
            "the second mount downloaded again"
        );
        assert_eq!(first, repeat);
        assert!(
            first
                .chunks_exact(4)
                .any(|pixel| pixel == [0x26, 0x77, 0xdf, 0xff])
        );
        renderer.trim_render_caches();
        assert_eq!(aot(&mut renderer, &url)?, first);
        assert_eq!(received.try_recv()?, "/cached.svg");

        for path in ["/no-store.svg", "/no-cache.svg"] {
            let url = format!("{base}{path}");
            assert_eq!(aot(&mut renderer, &url)?, first);
            assert_eq!(interpreter(&mut renderer, &url)?, first);
            assert_eq!(received.try_recv()?, path);
            assert_eq!(received.try_recv()?, path);
        }
        Ok(())
    }
}
