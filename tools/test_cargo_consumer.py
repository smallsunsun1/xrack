#!/usr/bin/env python3
"""Run the standalone Cargo example using a staged host compiler package."""

import argparse
from contextlib import contextmanager, nullcontext
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from threading import Thread
import tomllib

import compiler_bundles as bundles
import femtovg_bundle
import mlir_bundles
import media_bundles


def check_interpreter(app, compiler, env):
    (app / "src").mkdir(parents=True)
    shutil.copytree(bundles.ROOT / "examples/cargo-consumer/ui", app / "ui")
    (app / "Cargo.toml").write_text(f"""[package]
name = "xrack-mlir-consumer"
version = "0.0.0"
edition = "2024"

[dependencies]
xrack = {{ version = "={bundles.workspace_version()}", features = ["interpreter"] }}
""")
    (app / "src/main.rs").write_text("""extern crate xrack as xrack_runtime;

mod compiled;
mod compiled_split;

use xrack::{Component, interpreter::{HostValue, load_mlir_file}};

fn main() {
    let program = load_mlir_file("counter.mlir").unwrap();
    let mut interpreted = program.create("Counter").unwrap();
    let mut compiled = compiled::Counter::new();
    let check = |interpreted: &xrack::interpreter::Instance, compiled: &compiled::Counter, count| {
        assert_eq!(compiled.get_count(), count);
        assert_eq!(compiled.get_doubled(), count * 2);
        assert_eq!(interpreted.get("count"), Ok(HostValue::Int(compiled.get_count())));
        assert_eq!(interpreted.get("doubled"), Ok(HostValue::Int(compiled.get_doubled())));
        let interpreted_scene = interpreted.try_render().unwrap();
        let compiled_scene = compiled.render();
        assert_eq!(interpreted_scene.kind, "Window");
        let expected = format!("Count: {count}");
        for scene in [&*interpreted_scene, &compiled_scene] {
            assert_eq!(scene.at_path(&[0, 0]).unwrap().text("text"), Some(expected.as_str()));
        }
    };

    check(&interpreted, &compiled, 0);
    assert!(interpreted.dispatch("increment", "clicked"));
    assert!(compiled.dispatch("increment", "clicked"));
    check(&interpreted, &compiled, 1);
    interpreted.set("count", HostValue::Int(21)).unwrap();
    compiled.set_count(21);
    check(&interpreted, &compiled, 21);
    assert!(interpreted.reset("count").is_err());
    check(&interpreted, &compiled, 21);
    interpreted.set("count", HostValue::Int(0)).unwrap();
    compiled.set_count(0);
    check(&interpreted, &compiled, 0);
    assert_eq!(interpreted.take_error(), None);

    let program = load_mlir_file("split.mlir").unwrap();
    let interpreted = program.create("SplitProbe").unwrap();
    let mut compiled = compiled_split::SplitProbe::new();
    let initial = compiled.save_split_state("work").unwrap();
    assert_eq!(interpreted.save_split_state("work").unwrap(), initial);
    let saved = "xrack-split/2;sidebar=90;body=-";
    assert!(compiled.restore_split_state("work", saved));
    let saved = compiled.save_split_state("work").unwrap();
    assert_eq!(interpreted.restore_split_state("work", &saved), Ok(true));
    assert_eq!(interpreted.restore_split_state("work", &saved), Ok(true));
    assert_eq!(interpreted.get("edits"), Ok(HostValue::Int(1)));
    assert_eq!(compiled.get_edits(), 1);
    assert_eq!(interpreted.restore_split_state("work", &initial), Ok(true));
    let reset = interpreted.save_split_state("work").unwrap();
    assert!(compiled.restore_split_state("work", &reset));
    assert_eq!(interpreted.get("edits"), Ok(HostValue::Int(compiled.get_edits())));
    println!("interpreted and compiled counter and split layout agree");
}
""")
    (app / "ui/split.xr").write_text("""export component SplitProbe inherits Window {
    out property <int> edits: 0;
    work := SplitView {
        fill-pane <- body;
        resized() => { root.edits += 1; }
        sidebar := Rectangle {}
        body := Rectangle {}
    }
}
""", encoding="utf-8")
    for fixture, rust in (("counter", "compiled"), ("split", "compiled_split")):
        source = app / f"ui/{fixture}.xr"
        for mode, output in (("mlir", f"{fixture}.mlir"), ("rust", f"src/{rust}.rs")):
            subprocess.run(
                (compiler, source, "--emit", mode, "-o", app / output),
                cwd=app, env=env, check=True,
            )


@contextmanager
def media_server(directory):
    class Handler(SimpleHTTPRequestHandler):
        def log_message(self, *_args):
            pass

    handler = partial(Handler, directory=directory)
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/live.m3u8"
        finally:
            server.shutdown()
            thread.join()


def prepare_media(app):
    (app / "src").mkdir(parents=True)
    (app / "Cargo.toml").write_text(f"""[package]
name = "xrack-media-consumer"
version = "0.0.0"
edition = "2024"

[dependencies]
xrack = {{ version = "={bundles.workspace_version()}", features = ["media"] }}

[build-dependencies]
xrack-build = "={bundles.workspace_version()}"
""")
    (app / "build.rs").write_text('fn main() { xrack_build::compile("video.xr").unwrap(); }\n')
    shutil.copyfile(bundles.ROOT / "examples/video/video.xr", app / "video.xr")
    shutil.copyfile(bundles.ROOT / "crates/xrack-media/tests/sync.mp4", app / "sync.mp4")
    media = bundles.ROOT / "crates/xrack-media/tests"
    shutil.copytree(media / "hls", app / "hls")
    playlist = (app / "hls/vod.m3u8").read_text().replace(
        "#EXT-X-PLAYLIST-TYPE:VOD\n", "#EXT-X-PLAYLIST-TYPE:EVENT\n"
    ).replace("#EXT-X-ENDLIST\n", "")
    (app / "hls/live.m3u8").write_text(playlist)
    (app / "src/main.rs").write_text("""use std::{thread, time::{Duration, Instant}};
use xrack::{Component, MediaQueue};

xrack::include_modules!();

fn main() {
    xrack::install_media();
    let mut ui = VideoDemo::new();
    ui.set_video_source(std::env::current_dir().unwrap().join("sync.mp4").to_str().unwrap().into());
    ui.set_start_playing(true);
    let mut queue = MediaQueue::default();
    let wait = |queue: &mut MediaQueue, ui: &VideoDemo, done: fn(&VideoDemo) -> bool| {
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            let scene = ui.render_shared();
            let registrations = scene.find("player").unwrap().window_registrations();
            queue.sync(registrations.as_deref().and_then(|window| window.media.as_ref()));
            queue.advance(Instant::now());
            assert!(ui.get_error().is_empty(), "{}", ui.get_error());
            if done(ui) { break; }
            assert!(Instant::now() < until, "media clock did not advance");
            thread::sleep(Duration::from_millis(10));
        }
    };
    wait(&mut queue, &ui, |ui| ui.get_position() > 0.1);
    ui.invoke_pause();
    ui.invoke_seek(2.1);
    wait(&mut queue, &ui, |ui| ui.get_ready() && ui.get_position() == 2.1);
    assert!(!ui.get_playing());
    let live_url = std::env::var("XRACK_TEST_HLS").unwrap();
    ui.set_video_source(live_url.into());
    wait(&mut queue, &ui, |ui| {
        ui.get_ready() && ui.get_is_live() && ui.get_position() > 0.1
    });
    ui.invoke_pause();
    let rewind = ui.get_seek_start() + 0.2;
    ui.invoke_seek(rewind);
    wait(&mut queue, &ui, |ui| ui.get_ready() && ui.get_position() < 0.5);
    ui.invoke_go_live();
    wait(&mut queue, &ui, |ui| ui.get_playing() && ui.get_at_live_edge());
    println!("bundled media played MP4 and live HLS with seek and go-live");
}
""")


def stage_media(workspace, archives, version, host):
    commit = subprocess.check_output(("git", "rev-parse", "HEAD"), cwd=bundles.ROOT, text=True).strip()
    bundles.install_bundle(workspace, archives, version, host, commit)
    archive, _ = bundles.verified_archive(archives, version, host)
    media_bundles.stage_bundle(workspace, archive, host)


def check_renderer_dependency(app: Path, expected: str) -> None:
    with (app / "Cargo.lock").open("rb") as lock:
        packages = tomllib.load(lock)["package"]
    renderer: str = "xrack-renderer-wgpu" if expected == "xrack-painter" else femtovg_bundle.RENDERER
    if not any(
        package["name"] == renderer
        and any(
            dependency.split()[0] == expected
            for dependency in package.get("dependencies", ())
        )
        for package in packages
    ):
        raise ValueError(f"Cargo consumer did not resolve {expected} for the renderer")
    if expected == "xrack-painter" and any(
        package["name"] in ("femtovg", femtovg_bundle.PACKAGE) for package in packages
    ):
        raise ValueError("Cargo consumer still resolves an external 2D renderer")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path, nargs="?")
    parser.add_argument("host", choices=bundles.hosts())
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--interpreter", action="store_true")
    mode.add_argument("--media", action="store_true")
    mode.add_argument("--desktop-notes", dest="desktop_example", action="store_const", const="desktop-notes",
                      help="build and test the standalone notes app")
    mode.add_argument("--inspection-workbench", dest="desktop_example", action="store_const",
                      const="inspection-workbench", help="build and test the standalone inspection workbench")
    parser.add_argument("--published", action="store_true", help="test the published media crates from crates.io")
    args = parser.parse_args()
    if args.published:
        if not args.media or args.archives is not None:
            parser.error("--published requires --media and no archive directory")
    elif args.archives is None:
        parser.error("an archive directory is required")
    archives = args.archives.resolve() if args.archives else None
    root = bundles.ROOT
    version = bundles.workspace_version()
    with (root / "rust-toolchain.toml").open("rb") as toolchain:
        channel = tomllib.load(toolchain)["toolchain"]["channel"]
    with tempfile.TemporaryDirectory(prefix="xrack-cargo-consumer-") as directory:
        stage = Path(directory)
        workspace = stage / "sdk"
        app = stage / "app"
        env = {
            **os.environ,
            "RUSTUP_TOOLCHAIN": channel,
            "CARGO_TARGET_DIR": os.environ.get("CARGO_TARGET_DIR", str(stage / "build")),
        }
        for key in ("XRACKC", "XRACK_ANTLR_DIR", "XRACK_MLIR_BINDINGS", "XRACK_MEDIA_LIBRARY", "OUT_DIR"):
            env.pop(key, None)
        renderer_package: Path | None = None
        if not args.published:
            bundles.stage_workspace(workspace)
            if femtovg_bundle.has_patches(root):
                renderer_package = femtovg_bundle.stage_renderer(workspace)
                femtovg_bundle.update_lock(workspace, env=env)
        renderer_dependency: str
        if renderer_package:
            renderer_dependency = femtovg_bundle.PACKAGE
        elif (root / "crates/xrack-painter/Cargo.toml").is_file():
            renderer_dependency = "xrack-painter"
        else:
            renderer_dependency = "femtovg"
        if args.interpreter:
            archive, _ = bundles.verified_archive(archives, version, args.host)
            commit = subprocess.check_output(("git", "rev-parse", "HEAD"), cwd=root, text=True).strip()
            bundles.install_bundle(workspace, archives, version, args.host, commit)
            mlir_bundles.stage_bundle(workspace, archive, args.host)
            compiler = bundles.extract_compiler(archive, stage)
            check_interpreter(app, compiler, env)
            expected = "interpreted and compiled counter and split layout agree"
        elif args.media:
            prepare_media(app)
            env["XRACK_MEDIA_TEST_AUDIO"] = "1"
            expected = "bundled media played MP4 and live HLS with seek and go-live"
            if not args.published:
                stage_media(workspace, archives, version, args.host)
        else:
            commit = subprocess.check_output(("git", "rev-parse", "HEAD"), cwd=root, text=True).strip()
            bundles.install_bundle(workspace, archives, version, args.host, commit)
            example = args.desktop_example or "cargo-consumer"
            shutil.copytree(root / "examples" / example, app)
            expected = "count=1, doubled=2"
        command = ["cargo", "run", "--release"]
        if not args.published:
            # Patch the standalone registry graph to the exact staged release sources.
            patches = {path.parent.name: path.parent for path in (workspace / "crates").glob("*/Cargo.toml")
                       if path.parent.name not in ("xrack-compiler", "xrack-codegen", "xrack-lsp", "xrack-preview")}
            if renderer_package is not None:
                patches[femtovg_bundle.PACKAGE] = renderer_package
            if args.interpreter:
                patches.pop("xrack-build")
            for host in bundles.hosts():
                if not args.interpreter or "windows" in host:
                    patches[bundles.crate_name(host)] = workspace / "bundles/compiler" / host
                compiler_tail = bundles.compiler_tail_package(workspace, host)
                if compiler_tail is not None:
                    patches[bundles.compiler_tail_crate_name(host)] = compiler_tail
                patches[f"xrack-mlir-bin-{host}"] = workspace / "bundles/mlir" / host
                patches[f"xrack-media-bin-{host}"] = workspace / "bundles/media" / host
            for name, directory in patches.items():
                path = directory.as_posix()
                command.extend(("--config", f"patch.crates-io.{name}.path={json.dumps(path)}"))
            if args.interpreter or args.media:
                names = [f"xrack-media-bin-{args.host}" if args.media else f"xrack-mlir-bin-{args.host}"]
                if args.interpreter:
                    names.append(bundles.crate_name(args.host))
                    if bundles.compiler_tail_package(workspace, args.host) is not None:
                        names.append(bundles.compiler_tail_crate_name(args.host))
                packages = ["cargo", "package", "--locked", "--no-verify", "--allow-dirty"]
                for name in names:
                    packages.extend(("-p", name))
                subprocess.run(packages, cwd=workspace, env=env, check=True)
                for name in names:
                    artifact = Path(env["CARGO_TARGET_DIR"]) / "package" / f"{name}-{version}.crate"
                    if artifact.stat().st_size > 10_000_000:
                        raise ValueError(f"{artifact.name} exceeds the crates.io package size limit")
        if args.desktop_example:
            subprocess.run(["cargo", "test", *command[2:]], cwd=app, env=env, check=True)
            subprocess.run(["cargo", "build", *command[2:]], cwd=app, env=env, check=True)
            check_renderer_dependency(app, renderer_dependency)
            return
        with media_server(app / "hls") if args.media else nullcontext() as url:
            if url:
                env["XRACK_TEST_HLS"] = url
            result = subprocess.run(command, cwd=app, env=env, check=True, text=True, stdout=subprocess.PIPE)
        print(result.stdout, end="")
        if result.stdout.strip() != expected:
            raise SystemExit("unexpected Cargo consumer output")
        if not args.published:
            check_renderer_dependency(app, renderer_dependency)
        if not (args.interpreter or args.media):
            subprocess.run(["cargo", "test", *command[2:]], cwd=app, env=env, check=True)


if __name__ == "__main__":
    main()
