"""Run the same read-only text query through the CLI and MCP against a real Live host."""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
SAMPLE = "Liveα🚀"
SCENE = r"""
    property <styled-text> document <- Strings.from-html("<p><b>Liveα🚀</b> <a href='#port'>dock</a></p><p><a name='port'></a>Next</p><p>Last</p>");
    notes := TextArea {
        x: 12px; y: 14px; width: 380px; height: 112px;
        cursor-width: 2px;
        text <- Strings.plain-text(root.document);
        styled-content <- root.document;
    }
    hidden-input := LineEdit {
        x: 12px; y: 140px; width: 250px; height: 36px;
        input-type: password;
        text: "secret-value";
    }
    otp := LineEdit {
        x: 12px; y: 190px; width: 250px; height: 36px;
        input-purpose: one-time-code;
        text: "private-otp";
    }
    summary := StyledText {
        x: 12px; y: 245px; width: 360px; height: 52px;
        text: @markdown("**Liveα🚀** [guide](#help)");
    }
}
"""


def require(ok: object, message: str) -> None:
    if not ok:
        raise AssertionError(message)


@contextmanager
def live(binary: Path, root: Path) -> Iterator[tuple[int, Callable[[], str | None]]]:
    if sys.platform == "win32":
        sys.path.insert(0, str(ROOT / "tests" / "support"))
        from windows_desktop import isolated_desktop, run, stopped

        with isolated_desktop() as desktop, run(binary, desktop, root) as proc:
            yield proc.pid, lambda: stopped(proc)
    else:
        with subprocess.Popen([binary], cwd=root, stdin=subprocess.DEVNULL) as process:
            try:
                yield (
                    process.pid,
                    lambda: None if process.poll() is None else str(process.returncode),
                )
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(5)
                    except subprocess.TimeoutExpired:
                        process.kill()


def tool(
    binary: Path, root: Path, *args: str, stream: str | None = None
) -> list[dict[str, Any]]:
    result = subprocess.run(
        [binary, "--workspace", root, *args],
        cwd=root,
        input=stream,
        text=True,
        encoding="utf8",
        timeout=35,
        check=False,
        capture_output=True,
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
    )
    if result.returncode != 0:
        raise RuntimeError(
            f"{binary.name} stopped with code {result.returncode}. {result.stderr[:350]} {result.stdout[:200]}"
        )
    if stream is None:
        return [json.loads(result.stdout)]
    return [json.loads(line) for line in result.stdout.splitlines() if line.strip()]


def session(
    dev: Path, root: Path, pid: int, exit_code: Callable[[], str | None]
) -> str:
    deadline = time.monotonic() + 65
    while time.monotonic() < deadline:
        if (code := exit_code()) is not None:
            raise RuntimeError(f"Live host exited before registration with {code}")
        info = tool(dev, root, "session", "list", "--json")[0]
        for item in info["data"]["sessions"]:
            if item["pid"] != pid:
                continue
            ops = item["capabilities"]
            require(
                "ui.text@1" in ops and "ui.click@1" not in ops,
                "Expected a read-only Live host",
            )
            return item["sessionId"]
        time.sleep(0.2)
    raise TimeoutError("No session for the private test host")


def inspect(dev: Path, mcp: Path, root: Path, key: str) -> None:
    cli = tool(
        dev,
        root,
        "ui",
        "text",
        "--session",
        key,
        "--node",
        "root/#notes",
        "--limit",
        "1",
        "--json",
    )[0]["data"]
    require(
        cli["count"] >= 3 and cli["nextOffset"] == 1, "Incorrect wrapping or page limit"
    )
    require(
        cli["layout"]["space"] == "logical-window" and cli["items"][0]["visible"],
        "Missing viewport",
    )
    require(
        cli["format"]["anchors"] == 1 and cli["format"]["links"] == 1,
        "Missing named target or link",
    )
    committed = cli["input"]["committed"]
    expected = f"{SAMPLE} dock\nNext\nLast"
    require(
        committed
        == {
            "bytes": len(expected.encode()),
            "utf16": len(expected.encode("utf-16-le")) // 2,
        },
        "Incorrect offsets",
    )
    generation = cli["generation"]
    snapshot = cli["snapshotId"]
    queries = [
        {"nodeKey": "root/#notes", "limit": 1},
        {
            "nodeKey": "root/#notes",
            "offset": 1,
            "limit": 1,
            "generation": generation,
            "snapshotId": snapshot,
        },
        {"nodeKey": "root/#notes", "offset": 1, "snapshotId": snapshot + "0"},
        {"nodeKey": "root/#notes", "generation": generation + 1},
        {"nodeKey": "root/#hidden-input"},
        {"nodeKey": "root/#otp"},
        {"nodeKey": "root/#summary"},
    ]
    messages = [
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "Live text probe", "version": "1"},
            },
        },
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
    ]
    for i, query in enumerate(queries, 2):
        messages.append(
            {
                "jsonrpc": "2.0",
                "id": i,
                "method": "tools/call",
                "params": {
                    "name": "xrack_ui_text",
                    "arguments": {"sessionId": key, **query},
                },
            }
        )
    replies = tool(
        mcp, root, stream="".join(json.dumps(message) + "\n" for message in messages)
    )
    results = {
        r["id"]: r["result"]["structuredContent"]
        for r in replies
        if r.get("id", 1) >= 2
    }
    require(results[2]["data"] == cli, "CLI and MCP observed different snapshots")
    require(
        results[3]["data"]["items"][0]["index"] == 1
        and results[3]["data"]["snapshotId"] == snapshot,
        "Missing continuation",
    )
    for i, expected_error in enumerate(
        ("CURSOR_STALE", "REVISION_CONFLICT", "DENIED", "DENIED"), 4
    ):
        require(
            results[i]["error"]["code"] == expected_error,
            f"Missing {expected_error} in reply {i}",
        )
    require(results[8]["data"]["format"]["links"] == 1, "Missing StyledText data")
    output = json.dumps(replies, ensure_ascii=False)
    for item in (SAMPLE, "#port", "#help", "secret-value", "private-otp"):
        require(item not in output, "A text query exposed content")
    print(
        "Passed real Live CLI and MCP reads, styled text, pagination, snapshot conflicts and private fields."
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bazel-bin", required=True, type=Path)
    args = parser.parse_args()
    suffix = ".exe" if sys.platform == "win32" else ""

    def binary(name: str) -> Path:
        return (args.bazel_bin / (name + suffix)).resolve(strict=True)

    app = binary("examples/async_demo/async_demo_live")
    dev = binary("crates/xrack-devtools/xrack-dev")
    mcp = binary("crates/xrack-devtools/xrack-mcp")
    # Use the existing Live example's public contract, without its timer or
    # background changes while comparing two separate client processes.
    template = (ROOT / "examples/async_demo/async.xr").read_text(encoding="utf8")
    api, marker, _ = template.partition("startup := Timer")
    require(marker, "Missing AsyncDemo fixture")
    with tempfile.TemporaryDirectory(prefix="xr-text-") as folder:
        root = Path(folder).resolve()
        entry = root / "sample.xr"
        entry.write_text(api + SCENE, encoding="utf8")
        for name in (
            "XRACK_CONTROL_UI",
            "XRACK_LIVE_PROJECT",
            "XRACK_RECORD_UI",
            "XRACK_DEBUG_VALUES",
            "XRACK_PROFILE_UI",
        ):
            os.environ.pop(name, None)
        os.environ.update(
            HOME=str(root),
            USERPROFILE=str(root),
            XRACK_DEVTOOLS_PROJECT=str(root),
            XRACK_LIVE_FILE=str(entry),
        )
        with live(app, root) as (pid, exit_code):
            inspect(dev, mcp, root, session(dev, root, pid, exit_code))


if __name__ == "__main__":
    main()
