#!/usr/bin/env python3
"""Validate and publish native XRack VSIX files."""

import argparse
import io
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import stat
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile

from compiler_bundles import ROOT, lsp_runtime_dlls, workspace_version
import media_bundles

TARGETS = {
    "aarch64-apple-darwin": "darwin-arm64",
    "aarch64-unknown-linux-gnu": "linux-arm64",
    "x86_64-unknown-linux-gnu": "linux-x64",
    "aarch64-pc-windows-msvc": "win32-arm64",
    "x86_64-pc-windows-msvc": "win32-x64",
}
RUNTIME_CRATES = (
    "xrack-syntax",
    "xrack-core",
    "xrack-runtime",
    "xrack-assets",
    "xrack-layout",
    "xrack-pdf",
    "xrack-painter",
    "xrack-renderer-wgpu",
)
SAMPLE = """export component PreviewProbe inherits Window {
    width <- 120px;
    height <- 80px;
    in-out property <int> count: 21;
    out property <int> doubled <- count * 2;
    Text { text <- "Count: " + root.doubled; }
    field := LineEdit { y: 22px; width: 116px; height: 28px; }
    Button {
        y: 52px; height: 26px;
        focus-on-tab-navigation <- !field.input-method-composing;
        text <- field.visual-focus ? "Editing" : "Save";
    }
}
"""
SERVER_NAMES = ("xrack-lsp", "xrack-preview")


def manifest(workspace: Path) -> dict[str, object]:
    path = workspace / "crates/xrack-lsp/vscode/package.json"
    return json.loads(path.read_text(encoding="utf-8"))


def check_tag(tag: str, extension: dict[str, object], workspace: Path) -> None:
    version = extension["version"]
    if not re.fullmatch(r"(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}", version):
        raise ValueError(f"expected a stable VS Code extension version, got {version!r}")
    cargo_version = workspace_version(workspace)
    if version != cargo_version:
        raise ValueError(f"extension version {version!r} differs from Cargo version {cargo_version!r}")
    if tag != f"v{version}":
        raise ValueError(f"expected v{version} for this release, got {tag!r}")


def vsix_name(extension, target):
    return f'{extension["name"]}-{extension["version"]}-{target}.vsix'


def verify_vsix(package, extension, target):
    with zipfile.ZipFile(package) as archive:
        if archive.testzip() is not None:
            raise ValueError(f"{package}: corrupt VSIX")
        metadata = ET.fromstring(archive.read("extension.vsixmanifest"))
        identity = metadata.find("{*}Metadata/{*}Identity")
        expected = {
            "Id": extension["name"],
            "Publisher": extension["publisher"],
            "Version": extension["version"],
            "TargetPlatform": target,
        }
        if identity is None or any(identity.get(key) != value for key, value in expected.items()):
            raise ValueError(f"{package}: VSIX identity does not match the release target")
        packed_manifest = json.loads(archive.read("extension/package.json"))
        if any(packed_manifest.get(key) != extension[key] for key in ("name", "publisher", "version")):
            raise ValueError(f"{package}: extension manifest does not match the release")
        suffix = ".exe" if target.startswith("win32-") else ""
        host = next(host for host, platform in TARGETS.items() if platform == target)
        media = archive.getinfo("extension/server/" + media_bundles.library_name(host))
        if not media.file_size:
            raise ValueError(f"{package}: empty media library")
        for dll in lsp_runtime_dlls(host):
            if not archive.getinfo("extension/server/" + dll).file_size:
                raise ValueError(f"{package}: empty allocator DLL {dll}")
        for name in ("xrackc", *SERVER_NAMES):
            binary = archive.getinfo("extension/server/" + name + suffix)
            mode = binary.external_attr >> 16
            if binary.file_size == 0 or (not suffix and not (mode & stat.S_IXUSR)):
                raise ValueError(f"{package}: invalid executable {binary.filename}")
        for path in (
            "extension/" + extension["icon"],
            "extension/preview-host.rs",
            "extension/live-client.js",
            "extension/xrack-mcp.js",
            "extension/debugger.js",
            "extension/ui-test.js",
            "extension/optimization-report.js",
            "extension/preview-sdk/Cargo.toml",
            "extension/preview-sdk/crates/xrack-runtime/build.rs",
            "extension/preview-sdk/crates/xrack-runtime/schema/mod.rs",
            "extension/preview-sdk/crates/xrack-runtime/schema/fields.rs",
            "extension/preview-sdk/crates/xrack-syntax/src/item_schema/fields.rs",
            *(f"extension/preview-sdk/crates/{crate}/src/lib.rs" for crate in RUNTIME_CRATES),
        ):
            if archive.getinfo(path).file_size == 0:
                raise ValueError(f"{package}: empty file {path}")


def lsp_message(method, **fields):
    body = json.dumps({"jsonrpc": "2.0", "method": method, **fields}).encode()
    return f"Content-Length: {len(body)}\r\n\r\n".encode() + body


def check_lsp_protocol(package: Path, server: Path, stage: Path) -> None:
    text = "// xrack: turn-grid\nS . G\n. . .\n[markers]\nspawn scout 0 1\nwaypoint slow 1 1 cost=0"
    document = {"uri": stage.as_uri()}
    messages = b"".join((
        lsp_message("initialize", id=1, params={}),
        lsp_message("initialized", params={}),
        lsp_message("textDocument/didOpen", params={
            "textDocument": {**document, "languageId": "xrack-stage", "version": 1, "text": text},
        }),
        lsp_message("textDocument/completion", id=2, params={
            "textDocument": document,
            "position": {"line": 5, "character": text.splitlines()[5].index("cost=") + len("cost=")},
        }),
        lsp_message("textDocument/documentSymbol", id=3, params={"textDocument": document}),
        lsp_message("xrack/stageGrid", id=5, params={"textDocument": {**document, "version": 1}}),
        lsp_message("textDocument/didChange", params={
            "textDocument": {**document, "version": 2},
            "contentChanges": [{"text": text.replace("cost=0", "cost=2")}],
        }),
        lsp_message("xrack/stageGrid", id=6, params={"textDocument": {**document, "version": 1}}),
        lsp_message("xrack/stageEditObjects", id=7, params={
            "textDocument": {**document, "version": 1},
            "action": {"kind": "moveMarker", "marker": "scout", "cell": 5},
        }),
        lsp_message("xrack/stageEditObjects", id=8, params={
            "textDocument": {**document, "version": 2},
            "action": {"kind": "moveAnchor", "anchor": "G", "cell": 5},
        }),
        lsp_message("textDocument/didClose", params={"textDocument": document}),
        lsp_message("shutdown", id=4),
        lsp_message("exit"),
    ))
    stream = io.BytesIO(subprocess.run(
        (server,), input=messages, stdout=subprocess.PIPE, check=True, timeout=30
    ).stdout)
    results = {}
    diagnostics = []
    while header := stream.readline():
        if not header.startswith(b"Content-Length: ") or stream.readline() != b"\r\n":
            raise ValueError(f"{package}: invalid language server message header")
        message = json.loads(stream.read(int(header.split(b":", 1)[1])))
        if "id" in message:
            results[message["id"]] = message.get("result")
        if message.get("method") == "textDocument/publishDiagnostics":
            diagnostics.append(message["params"])
    capabilities = results[1]["capabilities"]
    grid = results[5]["layout"]
    if not capabilities.get("definitionProvider") or not capabilities.get("semanticTokensProvider"):
        raise ValueError(f"{package}: language server capabilities are missing")
    if not (
        [report.get("version") for report in diagnostics] == [1, 2, None]
        and [item["code"] for item in diagnostics[0]["diagnostics"]] == ["turn-cost"]
        and all(not report["diagnostics"] for report in diagnostics[1:])
        and any(item["label"] == "cost=2" for item in results[2]["items"])
        and [item["name"] for item in results[3]] == ["scout", "slow"]
        and grid["columns"] == 3 and grid["rows"] == 2
        and not grid["cells"][0]["paintable"] and not grid["cells"][3]["paintable"]
        and grid["cells"][1]["paintable"] and results[6] is None
        and results[7] is None and results[8]["version"] == 2
        and [edit["newText"] for edit in results[8]["edits"]] == [".", "G"]
    ):
        raise ValueError(f"{package}: stage language server smoke test failed: {diagnostics}")


def check_preview_protocol(package, preview, source, mlir):
    requests = [
        ({"type": "load", "filename": str(source), "text": SAMPLE}, "PreviewProbe"),
        ({"type": "activate"}, None),
        ({"type": "load_mlir", "filename": str(mlir), "component": "PreviewProbe"}, "PreviewProbe"),
        ({"type": "activate"}, None),
    ]
    output = subprocess.run(
        (preview, "--check"),
        input="".join(json.dumps(request) + "\n" for request, _ in requests).encode(),
        stdout=subprocess.PIPE,
        check=True,
        timeout=60,
    ).stdout
    replies = io.BytesIO(output)
    for request, component in requests:
        length = int.from_bytes(replies.read(4), "big")
        header = replies.read(length)
        if not header or len(header) != length:
            raise ValueError(f"{package}: incomplete preview reply to {request['type']}")
        reply = json.loads(header)
        if reply["error"] or reply["unsupported"] or reply["component"] != component or reply["image_length"]:
            raise ValueError(f"{package}: interpreter smoke test for {request['type']} failed: {reply}")
    if replies.read(1):
        raise ValueError(f"{package}: trailing data after preview replies")


def smoke_test(package: Path, directory: Path, suffix: str, media_sample: Path) -> None:
    with zipfile.ZipFile(package) as archive:
        compiler, lsp, preview = (
            Path(archive.extract(f"extension/server/{name}{suffix}", directory))
            for name in ("xrackc", *SERVER_NAMES)
        )
        media = next(name for name in archive.namelist()
                     if name.startswith("extension/server/") and "xrack_media_ffmpeg." in name)
        archive.extract(media, directory)
        if suffix:
            for name in archive.namelist():
                folder, _, filename = name.rpartition("/")
                if folder == "extension/server" and "mimalloc" in filename and filename.endswith(".dll"):
                    archive.extract(name, directory)
    compiler.chmod(0o755)
    lsp.chmod(0o755)
    preview.chmod(0o755)
    source = directory / "sync.mp4"
    shutil.copyfile(media_sample, source)
    media_env = os.environ.copy()
    for name in ("XRACK_MEDIA_LIBRARY", "RUNFILES_DIR", "RUNFILES_MANIFEST_FILE"):
        media_env.pop(name, None)
    media = subprocess.check_output((preview, "--check-media", source), text=True,
                                    env=media_env, timeout=30)
    if media.strip() != "media=160x90":
        raise ValueError(f"{package}: bundled media smoke test failed: {media}")
    probe = directory / "probe.xr"
    compiled = json.loads(subprocess.run(
        (compiler, probe, "--emit", "preview"),
        input=json.dumps({"text": SAMPLE}).encode(),
        stdout=subprocess.PIPE,
        check=True,
        timeout=60,
    ).stdout)
    if compiled["components"] != ["PreviewProbe"] or "__xrack_preview_component" not in compiled["rust"]:
        raise ValueError(f"{package}: preview compiler smoke test failed")
    probe.write_text(SAMPLE, encoding="utf-8")
    mlir = probe.with_suffix(".mlir")
    subprocess.run((compiler, probe, "--emit", "mlir", "-o", mlir), check=True, timeout=60)
    check_preview_protocol(package, preview, probe, mlir)
    check_lsp_protocol(package, lsp, directory / "probe.xrstage")


def release_packages(directory, extension):
    expected = {vsix_name(extension, target): target for target in TARGETS.values()}
    found = {path.name for path in directory.glob("*.vsix")}
    if found != expected.keys():
        raise ValueError(f"VSIX set mismatch. Missing {sorted(expected.keys() - found)}; unexpected {sorted(found - expected.keys())}")
    for name, target in expected.items():
        verify_vsix(directory / name, extension, target)
    return [directory / name for name in expected]


def verified_release_packages(directory: Path, extension: dict[str, object], workspace: Path) -> list[Path]:
    tools = workspace / "tools"
    if (tools / "vsce/pnpm-lock.yaml").is_file():
        return release_packages(directory, extension)

    # Earlier tags shipped a different fallback SDK. Use that tag's archive
    # validator while keeping the current Bazel-managed publication tools.
    sys.path.insert(0, str(tools))
    try:
        legacy = runpy.run_path(str(tools / "package_vscode.py"))
        return legacy["release_packages"](directory, extension)
    finally:
        sys.path.pop(0)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--vsce-runfile")
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("check-tag")
    check.add_argument("tag")
    verify = commands.add_parser("verify")
    verify.add_argument("tag")
    verify.add_argument("--packages", required=True, type=Path)
    publish = commands.add_parser("publish")
    publish.add_argument("tag")
    publish.add_argument("--packages", required=True, type=Path)
    publish.add_argument("--skip-duplicate", action="store_true")
    args = parser.parse_args()
    workspace = Path(
        os.environ.get("XRACK_RELEASE_SOURCE_ROOT")
        or os.environ.get("BUILD_WORKSPACE_DIRECTORY")
        or ROOT
    )
    extension = manifest(workspace)
    check_tag(args.tag, extension, workspace)
    if args.command == "verify":
        for archive in verified_release_packages(args.packages, extension, workspace):
            print(f"Verified {archive.name}")
    if args.command == "publish":
        from python.runfiles import runfiles

        files = runfiles.Create()
        if files is None or not args.vsce_runfile:
            parser.error("publish with bazel run //tools:publish_vscode -- publish")
        vsce = files.Rlocation(args.vsce_runfile)
        if not vsce:
            raise ValueError("Bazel vsce runfile missing")
        packages = verified_release_packages((workspace / args.packages).resolve(), extension, workspace)
        retry = ("--skip-duplicate",) if args.skip_duplicate else ()
        subprocess.run(
            (
                vsce,
                "publish", "--oidc", *retry, "--packagePath", *packages,
            ),
            cwd=workspace,
            env={**os.environ, "JS_BINARY__NO_CD_BINDIR": "1"},
            check=True,
        )



if __name__ == "__main__":
    main()
