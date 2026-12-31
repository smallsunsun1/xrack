"""Compare matching XRack TextArea and Qt Quick TextEdit offscreen frames.

Run the Bazel-built ui_text_benchmark executable from the repository root.
Only this driver needs the peer SDK. Timed work ends with a GPU fence.
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import json
import math
import os
import platform
import statistics
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

SIZE = (800, 480)
# Lossless 1x1 RGBA (8, 178, 175, 255). Both controls paint the object at
# 24x18 logical pixels. A screenshot must contain the swatch after each phase.
ICON = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAACXBIWXMAAA9hAAAPYQGoP6dpAAAADUlEQVQImWPg2LT+PwAEmAJpUWLSswAAAABJRU5ErkJggg=="


def source(count: int, kind: str) -> str:
    if kind == "nested":
        rows = "".join(
            f'<tr><td>Section {i}<table width="100%" cellpadding="3" border="1">'
            f"<tr><td>R{i:04}</td><td><b>水位</b> {i}</td></tr></table></td>"
            f'<td valign="middle"><a href="#item-{i}">Notes {i}</a></td></tr>'
            for i in range(count)
        )
        return f'<table width="100%" cellpadding="4" border="1">{rows}</table>'
    if kind == "grid":
        rows = "".join(
            f"<tr><td>R{i:04}</td><td><b>Field</b> {i}</td><td>文字 and <i>notes</i></td></tr>"
            for i in range(count)
        )
        return f'<p style="margin:0">Notes for Thursday</p><table width="100%" cellspacing="2" cellpadding="3" border="1">{rows}</table>'
    parts: list[str] = []
    for i in range(count):
        body = f"Log {i:04} · <b>Track {i % 47}</b> signal {i:06} · <i>North</i> to the river."
        if kind in {"mixed", "mixed_tail"}:
            body += "  清晨的渡口 مرحبا 👩‍💻"
        if kind == "wrap":
            body += (
                f" Plan {i * 103 + 315} changed. We will meet at the ticket counter under the red clock."
                * 2
            )
        if kind == "float":
            side = "left" if i % 2 == 0 else "right"
            body = (
                f'<img src="{ICON}" width="88" height="48" style="float:{side}" alt="Marker">'
                + body
                + " From the boardwalk we followed the old tracks toward the eastern harbor."
                + " The morning boats were still tied to the far end of the pier." * 2
            )
        if kind == "picture":
            body += (
                f' <img src="{ICON}" width="24" height="18" alt="Marker"> Station {i}'
            )
        if kind == "styled":
            parts.append(
                f'<p style="margin:0 0 4px 0;line-height:130%">{body} <span style="font-size:18px;font-weight:600;color:#21624d">渡口</span> <a href="#note-{i}">read</a></p>'
            )
        else:
            parts.append(f'<p style="margin:0">{body}</p>')
    return "".join(parts)


def barrier(folder: Path, phase: str) -> None:
    (folder / phase).touch()
    until = time.monotonic() + 20
    while not (folder / f"{phase}.ack").exists():
        if time.monotonic() > until:
            raise TimeoutError(phase)
        time.sleep(0.002)


def qt_run() -> None:
    import shiboken6
    from PySide6.QtCore import QCoreApplication, QEvent, QSize, Qt, QUrl, qVersion
    from PySide6.QtGui import (
        QColor,
        QGuiApplication,
        QImage,
        QKeyEvent,
        QRhi,
        QRhiColorAttachment,
        QRhiReadbackDescription,
        QRhiReadbackResult,
        QRhiRenderBuffer,
        QRhiTexture,
        QRhiTextureRenderTargetDescription,
    )
    from PySide6.QtQml import QQmlComponent, QQmlEngine
    from PySide6.QtQuick import (
        QQuickItem,
        QQuickRenderControl,
        QQuickRenderTarget,
        QQuickWindow,
        QSGRendererInterface,
    )

    folder = Path(os.environ["XRACK_RICH_WORKLOAD"])
    markup = (folder / "source.html").read_text(encoding="utf8")
    samples = int(os.environ["XRACK_RICH_FRAMES"])
    warm = int(os.environ["XRACK_RICH_WARMUP"])
    app = QGuiApplication([])
    if sys.platform == "win32":
        QQuickWindow.setGraphicsApi(QSGRendererInterface.GraphicsApi.Direct3D12)
    ctl = QQuickRenderControl()
    win = QQuickWindow(ctl)
    win.setGeometry(0, 0, *SIZE)
    win.setColor(QColor("white"))
    if not ctl.initialize():
        raise RuntimeError("Qt Quick RHI initialization failed")
    rhi = ctl.rhi()
    driver = rhi.driverInfo()
    size = QSize(*SIZE)
    tex = rhi.newTexture(
        QRhiTexture.Format.RGBA8,
        size,
        1,
        QRhiTexture.Flag.RenderTarget | QRhiTexture.Flag.UsedAsTransferSource,
    )
    depth = rhi.newRenderBuffer(QRhiRenderBuffer.Type.DepthStencil, size, 1)
    if not tex.create() or not depth.create():
        raise RuntimeError("Qt render buffers unavailable")
    target = rhi.newTextureRenderTarget(
        QRhiTextureRenderTargetDescription(QRhiColorAttachment(tex), depth)
    )
    desc = target.newCompatibleRenderPassDescriptor()
    target.setRenderPassDescriptor(desc)
    if not target.create():
        raise RuntimeError("Qt render target unavailable")
    win.setRenderTarget(QQuickRenderTarget.fromRhiRenderTarget(target))
    engine = QQmlEngine()
    component = QQmlComponent(engine)
    component.setData(
        b"""import QtQuick
    Flickable {
        width: 800; height: 480; clip: true
        contentWidth: width; contentHeight: body.height
        function plain(): string { return body.getText(0,body.length) }
        TextEdit {
            id: body; objectName: "body"
            font.family:"Segoe UI"; font.pixelSize:16; padding:0; color:"#101010"
            width:800; textFormat:TextEdit.RichText; wrapMode:TextEdit.Wrap
            cursorVisible:false; readOnly:false
        }
    }""",
        QUrl(),
    )
    view = component.create()
    if not view:
        raise RuntimeError(component.errorString())
    view.setParentItem(win.contentItem())
    field = view.findChild(QQuickItem, "body")
    field.setProperty("text", "<p>Warm up <b>text</b> with <i>italics</i> and 中文</p>")
    frames: list[dict[str, Any]] = []
    geometry: dict[str, Any] = {}
    last = 0
    tail = "XRACK_RICH_TAIL" in os.environ
    position = 0
    keys = [
        QKeyEvent(QEvent.Type.KeyPress, key, Qt.KeyboardModifier.NoModifier, value)
        for key, value in [(Qt.Key.Key_X, "x"), (Qt.Key.Key_Backspace, "")]
    ]
    for op, n in (
        ("prime", 4),
        ("load", 1),
        ("edit", samples + warm),
        ("scroll", samples + warm),
        ("width", samples + warm),
    ):
        if op == "edit":
            field.forceActiveFocus()
            field.setProperty("cursorPosition", position)
            if tail:
                view.setProperty("contentY", max(0, field.height() - 480))
        elif op == "scroll":
            field.setFocus(False)
        for tick in range(n):
            t0 = time.perf_counter_ns()
            if op == "load":
                field.setProperty("text", markup)
            elif op == "edit":
                QCoreApplication.sendEvent(field, keys[int(tick % 16 >= 8)])
            elif op == "scroll":
                p = tick % (2 * last)
                view.setProperty("contentY", min(p, 2 * last - p) * 12)
            elif op == "width":
                field.setWidth(480 + tick * 37 % 300)
                view.setProperty("contentY", 0)
            changed = time.perf_counter_ns()
            ctl.polishItems()
            ready = time.perf_counter_ns()
            ctl.beginFrame()
            ctl.sync()
            ctl.render()
            ctl.endFrame()
            submitted = time.perf_counter_ns()
            status = rhi.finish()
            done = time.perf_counter_ns()
            if status != QRhi.FrameOpResult.FrameOpSuccess:
                raise RuntimeError(
                    f"Qt GPU completion failed in {op} at frame {tick}: {status}"
                )
            if op == "load":
                text = view.plain()
                marker, offset = ("R0000", 2) if "R0000" in text else ("Log ", 4)
                index = (text.rindex(marker) if tail else text.index(marker)) + offset
                position = len(text[:index].encode("utf-16-le")) // 2
                (folder / "text.txt").write_text(text, encoding="utf8", newline="")
                geometry = {
                    "rows": field.property("lineCount"),
                    "height": field.height(),
                    "utf16": field.property("length"),
                }
                last = max(1, min(80, int((field.height() - 480) / 12)))
                barrier(folder, "loaded")
            if op == "edit" and tick == 0:
                (folder / "first-edit.txt").write_text(
                    view.plain(), encoding="utf8", newline=""
                )
            if op != "prime":
                frames.append(
                    {
                        "op": op,
                        "tick": tick,
                        "warm": tick < warm and op != "load",
                        "change": (changed - t0) / 1e6,
                        "prepare": (ready - changed) / 1e6,
                        "submit": (submitted - ready) / 1e6,
                        "wait": (done - submitted) / 1e6,
                        "total": (done - t0) / 1e6,
                    }
                )
            if tick + 1 == n:
                rb = QRhiReadbackResult()
                ctl.beginFrame()
                update = rhi.nextResourceUpdateBatch()
                update.readBackTexture(QRhiReadbackDescription(tex), rb)
                ctl.commandBuffer().resourceUpdate(update)
                ctl.endFrame()
                if rhi.finish() != QRhi.FrameOpResult.FrameOpSuccess:
                    raise RuntimeError("Qt GPU readback did not complete")
                image = QImage(rb.data, *SIZE, QImage.Format.Format_RGBA8888)
                if not image.save(str(folder / (op + ".png"))):
                    raise RuntimeError("Qt texture readback failed")
                if op in ("prime", "edit", "scroll"):
                    barrier(folder, "ready" if op == "prime" else op)
    result = {
        "engine": "Qt Quick " + qVersion(),
        "gpu": bytes(driver.deviceName).decode(),
        "api": rhi.backend().name,
        "geometry": geometry,
        "frames": frames,
        "textEnd": view.plain(),
    }
    (folder / "result.json").write_text(
        json.dumps(result, ensure_ascii=False), encoding="utf8"
    )
    barrier(folder, "complete")
    view.setParentItem(None)
    shiboken6.delete(view)
    ctl.invalidate()
    for resource in (target, desc, depth, tex):
        resource.destroy()
    shiboken6.delete(win)
    shiboken6.delete(ctl)
    del app


def stats(values: list[float]) -> dict[str, float]:
    samples = sorted(values)
    return {
        "p50": statistics.median(samples),
        "p95": samples[math.ceil(len(samples) * 0.95) - 1],
        "worst": samples[-1],
    }


def measure(
    binary: Path | None,
    folder: Path,
    markup: str,
    frames: int,
    warm: int,
    *,
    gpu_passes: bool = False,
    direct: bool = False,
    compact: bool = False,
) -> dict[str, Any]:
    import psutil

    folder.mkdir(parents=True, exist_ok=False)
    (folder / "source.html").write_text(markup, encoding="utf8")
    env = dict(
        os.environ,
        XRACK_RICH_WORKLOAD=str(folder.resolve()),
        XRACK_RICH_FRAMES=str(frames),
        XRACK_RICH_WARMUP=str(warm),
        QML_DISABLE_DISK_CACHE="1",
    )
    for switch, enabled in (
        ("XRACK_RICH_GPU_PASSES", gpu_passes),
        ("XRACK_RICH_DIRECT", direct),
        ("XRACK_RICH_COMPACT", compact),
    ):
        if enabled and binary:
            env[switch] = "1"
        else:
            env.pop(switch, None)
    if sys.platform == "win32":
        env.update(WGPU_BACKEND="dx12", QSG_RHI_BACKEND="d3d12", QT_SCALE_FACTOR="1")
    if folder.name.startswith(("picture-", "float-")):
        env["XRACK_RICH_ICON"] = ICON
    else:
        env.pop("XRACK_RICH_ICON", None)
    if folder.name.startswith("mixed_tail-"):
        env["XRACK_RICH_TAIL"] = "1"
    else:
        env.pop("XRACK_RICH_TAIL", None)
    args = (
        [
            str(binary),
            "--exact",
            "rich_editor_frames",
            "--nocapture",
            "--test-threads=1",
        ]
        if binary
        else [sys.executable, "-B", str(Path(__file__).resolve()), "--qt"]
    )
    with (
        (folder / "run.log").open("wb") as log,
        subprocess.Popen(
            args,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=log,
            stderr=subprocess.STDOUT,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        ) as child,
    ):
        proc = psutil.Process(child.pid)
        memory: dict[str, int] = {}
        cpu: dict[str, float] = {}
        try:
            for phase in ("ready", "loaded", "edit", "scroll", "complete"):
                until = time.monotonic() + 600
                while not (folder / phase).exists():
                    if child.poll() is not None or time.monotonic() > until:
                        raise RuntimeError(f"Worker stopped during {phase} in {folder}")
                    time.sleep(0.005)
                clock = proc.cpu_times()
                cpu[phase] = clock.user + clock.system
                info = proc.memory_info()
                memory[phase] = getattr(info, "private", info.rss)
                (folder / (phase + ".ack")).touch()
            if child.wait(timeout=45):
                raise RuntimeError(f"Worker exited with {child.returncode} in {folder}")
        finally:
            if child.poll() is None:
                child.terminate()
    result = json.loads((folder / "result.json").read_text(encoding="utf8"))
    if folder.name.startswith(("picture-", "float-")):
        from PySide6.QtGui import QImage

        swatches = {}
        for operation in ("load", "edit", "scroll", "width"):
            image = QImage(str(folder / (operation + ".png"))).convertToFormat(
                QImage.Format.Format_RGBA8888
            )
            if image.isNull():
                raise ValueError(f"Missing image readback in {folder}")
            count = bytes(image.constBits()).count(bytes([8, 178, 175, 255]))
            if count < 150:
                raise ValueError(
                    f"Inline object was not rendered in {folder}/{operation}.png"
                )
            swatches[operation] = count
        result["image_pixels"] = swatches
    result["memory"] = memory
    result["memory_metric"] = "private" if hasattr(info, "private") else "rss"
    result["process_cpu_seconds"] = cpu
    if binary and gpu_passes:
        read_passes(result, folder)
    result["summary"] = {
        op: stats(
            [x["total"] for x in result["frames"] if x["op"] == op and not x["warm"]]
        )
        for op in ("load", "edit", "scroll", "width")
    }
    result["folder"] = folder.name
    return result


def read_passes(sample: dict[str, Any], folder: Path) -> None:
    """Match complete measured UI intervals to the exact submission serial."""
    path = folder / "gpu-passes.csv"
    if not path.is_file():
        if sample.get("gpuTiming") == "requested":
            raise ValueError(f"Missing requested GPU timings in {folder}")
        return
    sequence = {frame["serial"]: frame for frame in sample["frames"]}
    with path.open(encoding="utf-8", newline="") as stream:
        for row in csv.DictReader(stream):
            item = sequence.get(int(row["frame"]))
            busy, span = int(row["ui_busy_ns"]), int(row["ui_span_ns"])
            if (
                item is None
                or "gpu_busy" in item
                or busy <= 0
                or busy > span
                or int(row["pass_count"]) < 1
            ):
                raise ValueError(f"Invalid GPU timestamp in {folder}")
            item.update(
                gpu_busy=busy / 1e6,
                gpu_span=span / 1e6,
                gpu_passes=int(row["pass_count"]),
            )


def sample_host(path: Path, stop: threading.Event) -> None:
    """Log machine-wide counters separately from the per-process frame timers."""
    import psutil

    with path.open("x", encoding="utf-8", newline="") as log:
        writer = csv.writer(log)
        writer.writerow(["unix_ns", "cpu_percent", "available_bytes"])
        psutil.cpu_percent()
        while not stop.wait(0.5):
            writer.writerow(
                [
                    time.time_ns(),
                    psutil.cpu_percent(),
                    psutil.virtual_memory().available,
                ]
            )
            log.flush()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--xrack", required=True, type=Path)
    parser.add_argument("--before", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument(
        "--cases", nargs="+", default=["mixed:48", "mixed:512", "wrap:256", "grid:48"]
    )
    parser.add_argument(
        "--current-only",
        nargs="+",
        default=[],
        help="Additional cases to run without the older binary, such as nested:24.",
    )
    parser.add_argument("--frames", type=int, default=48)
    parser.add_argument("--warmup", type=int, default=16)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument(
        "--first-run",
        type=int,
        default=0,
        help="Start at this zero-based rotation to repeat a complete interrupted trial in a new directory.",
    )
    parser.add_argument(
        "--gpu-passes",
        action="store_true",
        help="Collect UI pass timestamps on XRack. Run separately from ordinary fence timings.",
    )
    parser.add_argument(
        "--xrack-only",
        action="store_true",
        help="Use only the native worker. Non-image workloads need no Qt installation.",
    )
    parser.add_argument(
        "--compare-ink",
        action="store_true",
        help="Rotate a second XRack worker with editor command replay disabled. Verify its readbacks.",
    )
    parser.add_argument(
        "--compare-memory",
        action="store_true",
        help="Add an XRack worker that requests smaller GPU allocations and verify all four readbacks.",
    )
    args = parser.parse_args()
    if args.gpu_passes and args.frames + args.warmup > 1365:
        parser.error("Too many frames for a single timestamp capture")
    if min(args.frames, args.runs) <= 0 or min(args.first_run, args.warmup) < 0:
        parser.error("Use positive counts and nonnegative warm-up and rotation.")
    engines: dict[str, Path | None] = {
        "qt": None,
        "xrack": args.xrack.resolve(strict=True),
    }
    if args.xrack_only:
        del engines["qt"]
    if args.before:
        engines["before"] = args.before.resolve(strict=True)
    digests: dict[str, str] = {}
    for name, binary in engines.items():
        if binary:
            with binary.open("rb") as stream:
                digests[name] = hashlib.file_digest(stream, "sha256").hexdigest()
    if len(set(digests.values())) != len(digests):
        parser.error("The old and new executable have identical contents.")
    if args.compare_ink:
        engines["direct"] = engines["xrack"]
        digests["direct"] = digests["xrack"]
    if args.compare_memory:
        engines["compact"] = engines["xrack"]
        digests["compact"] = digests["xrack"]
    workloads = args.cases + args.current_only
    if len(workloads) != len(set(workloads)):
        parser.error("Each workload must appear only once")
    args.output.mkdir(parents=True, exist_ok=True)
    # Record the planned rotations independently. A worker may exit after a
    # complete workload but before the next, leaving valid, partial JSON.
    manifest = {
        "os": platform.platform(),
        "cpu": platform.processor() or platform.machine(),
        "cores": os.cpu_count(),
        "viewport": SIZE,
        "frames": args.frames,
        "warmup": args.warmup,
        "gpu_passes": args.gpu_passes,
        "runs": list(range(args.first_run, args.first_run + args.runs)),
        "cases": {
            case: [k for k in engines if k != "before" or case not in args.current_only]
            for case in workloads
        },
    }
    with (args.output / "manifest.json").open("x", encoding="utf8") as file:
        json.dump(manifest, file, indent=2)
    stop = threading.Event()
    with ThreadPoolExecutor(max_workers=1) as pool:
        sampler = pool.submit(sample_host, args.output / "host.csv", stop)
        try:
            compare(args, engines, digests, workloads)
        finally:
            stop.set()
            sampler.result()


def compare(
    args: argparse.Namespace,
    engines: dict[str, Path | None],
    digests: dict[str, str],
    workloads: list[str],
) -> None:
    device = None
    all_results: list[dict[str, Any]] = []
    for case in workloads:
        kind, amount = case.split(":")
        if (
            kind
            not in {
                "mixed",
                "mixed_tail",
                "styled",
                "grid",
                "wrap",
                "latin",
                "picture",
                "float",
                "nested",
            }
            or not 1 <= int(amount) <= 100000
        ):
            raise ValueError(case)
        content = source(int(amount), kind)
        for run in range(args.first_run, args.first_run + args.runs):
            order = [
                k for k in engines if k != "before" or case not in args.current_only
            ]
            start = run % len(order)
            order = order[start:] + order[:start]
            reference = None
            rendered: dict[str, bytes] | None = None
            for name in order:
                folder = args.output / f"{kind}-{amount}-{run}-{name}"
                result = measure(
                    engines[name],
                    folder,
                    content,
                    args.frames,
                    args.warmup,
                    gpu_passes=args.gpu_passes,
                    direct=name == "direct",
                    compact=name == "compact",
                )
                if (args.compare_ink or args.compare_memory) and name in (
                    "xrack",
                    "direct",
                    "compact",
                ):
                    expected = "compact" if name == "compact" else "performance"
                    if args.compare_memory and result.get("memoryHint") != expected:
                        raise ValueError(
                            "Worker did not confirm the requested allocation hint"
                        )
                    if result.get("ink", {}).get("enabled") != (name != "direct"):
                        raise ValueError(
                            "Worker did not confirm the requested replay mode"
                        )
                    textures = {
                        op: (folder / f"{op}.png").read_bytes()
                        for op in ("load", "scroll", "edit", "width")
                    }
                    if rendered is not None and textures != rendered:
                        raise ValueError(
                            f"Rendering controls changed a readback for {case}, rotation {run}"
                        )
                    rendered = textures
                if sys.platform == "win32":
                    if result["api"].lower() not in {"dx12", "d3d12"}:
                        raise RuntimeError(f"Expected Direct3D 12 in {folder}")
                    if device is not None and device != result["gpu"]:
                        raise RuntimeError(f"Different graphics adapters in {folder}")
                    device = result["gpu"]
                result["binary_sha256"] = digests.get(name)
                result["source_sha256"] = hashlib.sha256(
                    content.encode("utf8")
                ).hexdigest()
                original = (folder / "text.txt").read_text(encoding="utf8")
                normalized = original.translate(
                    str.maketrans({c: "\n" for c in "\u2028\u2029\ufdd0\ufdd1"})
                )
                if reference is not None and normalized != reference:
                    raise ValueError(f"Text differs for {case} in {folder}")
                reference = normalized
                marker, offset = (
                    ("R0000", 2) if kind in {"grid", "nested"} else ("Log ", 4)
                )
                at = (
                    original.rindex(marker)
                    if kind == "mixed_tail"
                    else original.index(marker)
                ) + offset
                if (folder / "first-edit.txt").read_text(encoding="utf8") != original[
                    :at
                ] + "x" + original[at:]:
                    raise ValueError(
                        f"Keystroke did not edit the requested position in {folder}"
                    )
                partial = (args.frames + args.warmup) % 16
                remaining = min(partial, 16 - partial)
                if (
                    result.pop("textEnd")
                    != original[:at] + "x" * remaining + original[at:]
                ):
                    raise ValueError(f"Final text differs after edits in {folder}")
                result.update(name=name, case=case, run=run)
                print(
                    case,
                    run,
                    name,
                    result["geometry"],
                    {k: round(v["p50"], 3) for k, v in result["summary"].items()},
                    flush=True,
                )
                all_results.append(result)
                temporary = args.output / "samples.tmp"
                temporary.write_text(
                    json.dumps(all_results, indent=2, allow_nan=False), encoding="utf8"
                )
                temporary.replace(args.output / "samples.json")


if __name__ == "__main__":
    if sys.argv[1:] == ["--qt"]:
        qt_run()
    else:
        main()
