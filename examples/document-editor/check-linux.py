"""Exercise Draft's AT-SPI provider in an isolated D-Bus session."""

from __future__ import annotations

import argparse
import json
import os
import re
import secrets
import select
import shutil
import subprocess
import tempfile
import time
from collections.abc import Iterator
from contextlib import contextmanager, nullcontext
from pathlib import Path
from typing import BinaryIO

import dbus
import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib

ALT = "Morning mountains · 清晨"
TEXT = "06:20 wind 中文 👩‍💻 العربية"


@contextmanager
def child(
    *command: str, env: dict[str, str] | None = None, stderr: BinaryIO | None = None
) -> Iterator[subprocess.Popen[bytes]]:
    process = subprocess.Popen(command, stdout=subprocess.PIPE, env=env, stderr=stderr)
    try:
        yield process
    finally:
        if command[0] == "fcitx5" and process.poll() is None:
            subprocess.run(["fcitx5-remote", "-e"], timeout=5, check=False)
        else:
            process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
        if process.stdout:
            process.stdout.close()


def enable_accessibility(bus: subprocess.Popen[bytes]) -> None:
    # Never change the desktop's accessibility preferences or attach to an
    # existing reader. Only the probe and its child use this session address.
    if bus.stdout is None or not (address := bus.stdout.readline().decode().strip()):
        raise RuntimeError("Cannot create a private D-Bus session")
    os.environ["DBUS_SESSION_BUS_ADDRESS"] = address
    private = dbus.bus.BusConnection(address)
    service = private.get_object("org.a11y.Bus", "/org/a11y/bus")
    props = dbus.Interface(service, dbus.PROPERTIES_IFACE)
    props.Set("org.a11y.Status", "IsEnabled", True)
    props.Set("org.a11y.Status", "ScreenReaderEnabled", True)
    os.environ["AT_SPI_BUS_ADDRESS"] = str(
        dbus.Interface(service, "org.a11y.Bus").GetAddress()
    )


def descendants(parent: Atspi.Accessible) -> Iterator[Atspi.Accessible]:
    for i in range(parent.get_child_count()):
        node = parent.get_child_at_index(i)
        if node is not None:
            yield node
            yield from descendants(node)


def poll() -> None:
    while GLib.MainContext.default().iteration(False):
        pass
    time.sleep(0.08)


def read_window(
    desktop: Atspi.Accessible, app: subprocess.Popen[bytes], label: str
) -> list[Atspi.Accessible]:
    deadline = time.monotonic() + 35
    while time.monotonic() < deadline:
        if app.poll() is not None:
            raise RuntimeError(f"Application exited early with status {app.returncode}")
        poll()
        try:
            for i in range(desktop.get_child_count()):
                window = desktop.get_child_at_index(i)
                if window is not None and window.get_process_id() == app.pid:
                    window.clear_cache()
                    nodes = list(descendants(window))
                    if any(node.get_name() == label for node in nodes):
                        return nodes
        except GLib.Error as error:
            # An invoked control can disappear while AT-SPI enumerates
            # a replacement toolbar. Retry against the same process only.
            if error.domain != "atspi_error":
                raise
            desktop.clear_cache()
    raise TimeoutError(f"Missing AT-SPI window or control {label}")


def check_text(nodes: list[Atspi.Accessible]) -> None:
    editable = read_only = False
    for node in nodes:
        if (
            "Text" not in node.get_interfaces()
            or Atspi.Text.get_text(node, 0, -1) != TEXT
        ):
            continue
        states = node.get_state_set()
        editable |= states.contains(Atspi.StateType.EDITABLE) and bool(node.get_name())
        read_only |= states.contains(Atspi.StateType.READ_ONLY)
        for offset, start, end, key, value in [
            (0, 0, 5, "weight", "700"),
            (7, 6, 10, "style", "italic"),
        ]:
            attrs, first, last = Atspi.Text.get_attribute_run(node, offset, False)
            if attrs.get(key) != value or (first, last) != (start, end):
                raise AssertionError(
                    f"Incorrect {key} range {first}..{last} with {attrs}"
                )
    if not (editable and read_only):
        raise AssertionError("Missing mixed-script editable text or read-only preview")


def check_actions(nodes: list[Atspi.Accessible], meter: str) -> None:
    if not any(
        node.get_role() == Atspi.Role.IMAGE and node.get_name() == ALT for node in nodes
    ):
        raise AssertionError("Missing named image")
    toggle = next(node for node in nodes if node.get_name() == meter)
    before = toggle.get_description()
    if toggle.get_role() != Atspi.Role.TOGGLE_BUTTON or not toggle.do_action(0):
        raise AssertionError("Counter activation failed")
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        poll()
        toggle.clear_cache()
        if toggle.get_state_set().contains(Atspi.StateType.PRESSED) and (
            toggle.get_description() and toggle.get_description() != before
        ):
            return
    raise AssertionError("The counter failed to publish its new state and description")


def run(*command: str) -> str:
    return subprocess.check_output(command, text=True, timeout=8).strip()


def settle(delay: float = 0.25) -> None:
    deadline = time.monotonic() + delay
    while time.monotonic() < deadline:
        poll()


@contextmanager
def pinyin_desktop(path: Path, *, ibus: bool = False) -> Iterator[None]:
    """Use a fresh authenticated display. Never type into an existing X server."""
    display = str(20000 + secrets.randbelow(10000))
    authority = path / "Xauthority"
    authority.touch(mode=0o600)
    os.environ.update(
        HOME=str(path),
        DISPLAY=f":{display}",
        XAUTHORITY=str(authority),
        XMODIFIERS="@im=ibus" if ibus else "@im=fcitx",
        XDG_RUNTIME_DIR=str(path),
        XDG_CONFIG_HOME=str(path / "config"),
        XDG_DATA_HOME=str(path / "data"),
        XDG_CACHE_HOME=str(path / "cache"),
        XDG_SESSION_TYPE="x11",
    )
    if ibus:
        os.environ.update(
            IBUS_ADDRESS=f"unix:path={path / 'ibus-socket'}",
            GTK_IM_MODULE="ibus",
        )
    for variable in (
        "WAYLAND_DISPLAY",
        "FCITX_CONFIG_HOME",
        "FCITX_DATA_HOME",
        "AT_SPI_BUS_ADDRESS",
    ):
        os.environ.pop(variable, None)
    subprocess.run(
        ["xauth", "-q", "-f", str(authority)],
        input=f"add :{display} MIT-MAGIC-COOKIE-1 {secrets.token_hex(16)}\n",
        text=True,
        check=True,
    )
    profile = path / "config" / "fcitx5" / "profile"
    profile.parent.mkdir(parents=True)
    profile.write_text(
        "[Groups/0]\nName=Default\nDefault Layout=us\nDefaultIM=pinyin\n"
        "[Groups/0/Items/0]\nName=keyboard-us\nLayout=\n"
        "[Groups/0/Items/1]\nName=pinyin\nLayout=\n[GroupOrder]\n0=Default\n",
        encoding="utf-8",
    )
    with child(
        "Xvfb",
        f":{display}",
        "-noreset",
        "-screen",
        "0",
        "1280x800x24",
        "-auth",
        str(authority),
        "-nolisten",
        "tcp",
        "-nolisten",
        "unix",
        "-displayfd",
        "1",
    ) as server:
        if not server.stdout or not select.select([server.stdout], [], [], 15)[0]:
            raise TimeoutError("Xvfb did not start")
        if (
            server.stdout.readline().decode().strip() != display
            or server.poll() is not None
        ):
            raise RuntimeError("The test does not own a private X display")
        yield


def key(window: str, *names: str) -> None:
    if run("xdotool", "getwindowfocus") != window:
        raise RuntimeError("Focus left the test window")
    run("xdotool", "key", "--delay", "65", *names)
    settle()


def focus(
    window: str, node: Atspi.Accessible, origin: tuple[int, int] = (0, 0)
) -> None:
    run("xdotool", "windowraise", window, "windowfocus", window)
    settle()
    node.clear_cache()
    rect = Atspi.Component.get_extents(node, Atspi.CoordType.WINDOW)
    run(
        "xdotool",
        "mousemove",
        "--window",
        window,
        str(origin[0] + rect.x + 12),
        str(origin[1] + rect.y + rect.height // 2),
        "click",
        "1",
    )
    deadline = time.monotonic() + 4
    while time.monotonic() < deadline:
        poll()
        node.clear_cache()
        if node.get_state_set().contains(Atspi.StateType.FOCUSED):
            settle()
            return
    raise AssertionError(
        f"Failed to focus {node.get_name()} at {rect.x}, {rect.y} in window {window}"
    )


def wait_for_input_method(engine: subprocess.Popen[bytes]) -> None:
    """Wait for the private Fcitx process to own its bus name and handle requests."""
    bus = dbus.bus.BusConnection(os.environ["DBUS_SESSION_BUS_ADDRESS"])
    deadline = time.monotonic() + 24
    while time.monotonic() < deadline:
        if engine.poll() is not None:
            raise RuntimeError("Fcitx exited during initialization")
        if bus.name_has_owner("org.fcitx.Fcitx5"):
            try:
                if run("fcitx5-remote") in ("0", "1", "2"):
                    return
            except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
                pass
        poll()
    raise RuntimeError("Fcitx did not respond on the private session bus")


@contextmanager
def x11_engine(ibus: bool) -> Iterator[None]:
    if not ibus:
        with child(
            "fcitx5",
            "-u",
            "classicui",
            "--disable",
            "wayland,waylandim,clipboard,notifications,notificationitem,kimpanel,spell",
        ) as engine:
            wait_for_input_method(engine)
            yield
        return

    # Keep the daemon, settings and engine selection on a fresh socket.
    config = shutil.which("ibus-memconf")
    if not config:
        raise RuntimeError("Add the directory containing ibus-memconf to PATH")
    socket = Path(os.environ["XDG_RUNTIME_DIR"]) / "ibus-socket"
    address = f"unix:path={socket}"
    if socket.exists() or os.environ.get("IBUS_ADDRESS") != address:
        raise RuntimeError("IBus requires a fresh private socket")
    with child(
        "ibus-daemon",
        "--xim",
        "--cache=none",
        f"--config={config}",
        "--emoji-extension=disable",
        f"--address={address}",
    ) as engine:
        try:
            deadline = time.monotonic() + 24
            while time.monotonic() < deadline and engine.poll() is None:
                if socket.is_socket() and "@server=ibus" in run(
                    "xprop", "-root", "XIM_SERVERS"
                ):
                    yield
                    return
                poll()
            raise RuntimeError("IBus did not register on the private X server")
        finally:
            if engine.poll() is None and socket.is_socket():
                subprocess.run(["ibus", "exit"], timeout=5, check=False)


def activate_pinyin(window: str, *, ibus: bool = False) -> None:
    if ibus:
        # The first switch can finish before the input context is ready to report its engine.
        subprocess.run(["ibus", "engine", "libpinyin"], timeout=24, check=False)
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            if (
                subprocess.run(
                    ["ibus", "engine"],
                    check=False,
                    capture_output=True,
                    text=True,
                    timeout=5,
                ).stdout.strip()
                == "libpinyin"
            ):
                return
            poll()
        raise AssertionError("IBus did not activate Intelligent Pinyin")
    toggled = False
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        # Language model loading can delay even the first status request.
        try:
            active = (
                run("fcitx5-remote", "-n") == "pinyin" and run("fcitx5-remote") == "2"
            )
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            poll()
            continue
        if active:
            return
        if not toggled:
            key(window, "ctrl+space")
            toggled = True
        poll()
    raise AssertionError("Fcitx did not activate the Pinyin input method")


def candidate(ibus: bool) -> tuple[int, int] | None:
    title = "^ibus-ui-gtk3$" if ibus else "^Fcitx5 Input Window$"
    window = subprocess.run(
        ["xdotool", "search", "--onlyvisible", "--name", title],
        check=False,
        capture_output=True,
        text=True,
        timeout=5,
    )
    if window.returncode == 1 and not window.stderr:
        return None
    window.check_returncode()
    geometry = run(
        "xdotool", "getwindowgeometry", "--shell", window.stdout.splitlines()[-1]
    )
    fields = dict(line.split("=", 1) for line in geometry.splitlines() if "=" in line)
    return int(fields["X"]), int(fields["Y"])


def settled_candidate(ibus: bool) -> tuple[int, int]:
    # The GTK panel can become visible while the final preedit draw is still
    # in flight. The first syllable can hold its own position while the
    # second is converted. Require a quiet interval, then independently
    # check the position against the committed text in check_inline_mark.
    deadline = time.monotonic() + 5
    position = candidate(ibus)
    since = time.monotonic()
    while time.monotonic() < deadline:
        if position and (not ibus or time.monotonic() - since >= 0.64):
            return position
        poll()
        current = candidate(ibus)
        if current != position:
            position = current
            since = time.monotonic()
    raise AssertionError(f"Missing or unstable X11 candidate at {position}")


def body(node: Atspi.Accessible) -> str:
    node.clear_cache()
    return Atspi.Text.get_text(node, 0, -1)


def wait_for_edit(
    node: Atspi.Accessible, before: str, expected: str, glyph: int | None = None
) -> None:
    """Allow publication lag, but reject any unexpected intermediate edit."""
    deadline = time.monotonic() + 5
    changed = False
    while True:
        current = body(node)
        if current == expected:
            changed = True
            if glyph is None:
                return
            rect = Atspi.Text.get_character_extents(node, glyph, Atspi.CoordType.WINDOW)
            if rect.height > 0:
                return
        elif changed or current != before:
            raise AssertionError(f"Unexpected edit: {current!r}, expected {expected!r}")
        if time.monotonic() >= deadline:
            raise AssertionError(
                f"Timed out waiting for {expected!r} and glyph {glyph}, got {current!r}"
            )
        poll()


def place_caret(node: Atspi.Accessible, index: int) -> None:
    """AT-SPI accepts the action before the editor publishes its text runs."""
    if not Atspi.Text.set_caret_offset(node, index):
        raise AssertionError("Cannot place the test caret")
    deadline = time.monotonic() + 5
    while True:
        node.clear_cache()
        offset = Atspi.Text.get_caret_offset(node)
        rect = Atspi.Text.get_character_extents(node, index, Atspi.CoordType.WINDOW)
        if offset == index and rect.height > 0:
            return
        if time.monotonic() >= deadline:
            raise AssertionError(
                f"Requested character {index}, got caret {offset} and height {rect.height}"
            )
        poll()


def compose(
    window: str, node: Atspi.Accessible, index: int, syllables: str, *, ibus: bool
) -> tuple[int, int]:
    before = body(node)
    place_caret(node, index)
    # Both offsets belong to the committed text. An inline mark temporarily
    # hides its character rectangles while the candidate is being composed.
    glyph = Atspi.Text.get_character_extents(node, index, Atspi.CoordType.SCREEN)
    relative = Atspi.Text.get_character_extents(node, index, Atspi.CoordType.WINDOW)
    if glyph.height <= 0 or Atspi.Text.get_caret_offset(node) != index:
        raise AssertionError(f"No committed caret geometry for character {index}")
    key(window, *syllables)
    position = settled_candidate(ibus)
    if body(node) != before:
        raise AssertionError("Preedit changed the committed document")
    x, y = position
    lines = run("xdotool", "getwindowgeometry", "--shell", window).splitlines()
    bounds = dict(line.split("=", 1) for line in lines if "=" in line)
    if (glyph.x - relative.x, glyph.y - relative.y) != (
        int(bounds["X"]),
        int(bounds["Y"]),
    ):
        raise AssertionError(
            "AT-SPI did not update screen coordinates after moving the window"
        )
    # The leading edge of an RTL character is on its right.
    distance = min(abs(x - glyph.x), abs(x - glyph.x - glyph.width))
    # Fcitx draws the mark in its popup. IBus positions the popup at the
    # end of an inline mark. Check the latter against the real glyphs on commit.
    if (
        not ibus and distance > 4
    ) or not glyph.y + glyph.height <= y <= glyph.y + 3 * glyph.height:
        raise AssertionError(f"Misplaced candidate at {position} for character {index}")
    print(f"Candidate at {position} for character {index}, committed text unchanged")
    return position


def check_inline_mark(
    node: Atspi.Accessible, last: int, position: tuple[int, int]
) -> None:
    # Each tested Pinyin conversion ends with a left-to-right Chinese glyph.
    glyph = Atspi.Text.get_character_extents(node, last, Atspi.CoordType.SCREEN)
    end = (glyph.x + glyph.width, glyph.y + glyph.height)
    if glyph.width <= 0 or any(
        abs(a - b) > 4 for a, b in zip(end, position, strict=True)
    ):
        raise AssertionError(
            f"IBus candidate {position} did not follow the inline mark at {end}"
        )
    print(f"IBus inline mark ends at {end}, candidate at {position}")


def cancel_conversion(
    window: str, text: Atspi.Accessible, original: str, position: int, *, ibus: bool
) -> None:
    key(window, "Escape")
    # The IME window and accessible text runs are published by separate processes.
    deadline = time.monotonic() + 3
    while True:
        if body(text) != original:
            raise AssertionError(f"Escape changed the document at character {position}")
        rect = Atspi.Text.get_character_extents(text, position, Atspi.CoordType.SCREEN)
        caret = Atspi.Text.get_caret_offset(text)
        popup = candidate(ibus)
        if rect.height > 0 and caret == position and popup is None:
            return
        if time.monotonic() >= deadline:
            raise AssertionError(
                f"Escape at {position} left caret {caret}, character height {rect.height}, "
                f"candidate {popup}"
            )
        poll()


def check_ibus_burst(window: str, field: Atspi.Accessible, original: str) -> None:
    """Queued keystrokes must survive commit without reopening the input context."""
    index = 5
    for delay in (10, 35, 65):
        place_caret(field, index)
        if run("xdotool", "getwindowfocus") != window:
            raise RuntimeError("Focus left the test window")
        keys = [*"nihao", "space"] * 4
        run("xdotool", "key", "--delay", str(delay), *keys)
        states = [original[:index] + "你好" * n + original[index:] for n in range(5)]
        # The XIM server and AT-SPI deliver separate asynchronous updates.
        # Each commit advances by one complete word, with one undo per commit.
        progress = 0
        deadline = time.monotonic() + 6
        while True:
            current = body(field)
            if current not in states[progress:]:
                raise AssertionError(f"Unexpected commit at {delay} ms: {current!r}")
            count = states.index(current)
            if count > progress:
                progress = count
                deadline = time.monotonic() + 6
            if count == 4 and Atspi.Text.get_caret_offset(field) == index + 8:
                rect = Atspi.Text.get_character_extents(
                    field, index, Atspi.CoordType.SCREEN
                )
                if rect.height > 0 and candidate(True) is None:
                    break
            if time.monotonic() >= deadline:
                raise AssertionError(f"Incomplete burst at {delay} ms: {current!r}")
            poll()
        for count in range(3, -1, -1):
            key(window, "ctrl+z")
            wait_for_edit(field, states[count + 1], states[count])
        print(f"IBus retained four conversions and four undos at {delay} ms")


def window_id(process: subprocess.Popen[bytes], title: str) -> str:
    return run(
        "xdotool",
        "search",
        "--all",
        "--onlyvisible",
        "--pid",
        str(process.pid),
        "--name",
        title,
    ).splitlines()[0]


def check_table(executable: Path, desktop: Atspi.Accessible, *, ibus: bool) -> None:
    with child(str(executable), "--cells") as app:
        nodes = read_window(desktop, app, "Network team")
        window = window_id(app, "Inventory")
        run("xdotool", "windowfocus", window)
        exercise_cells(window, nodes, ibus=ibus)


def exercise_cells(
    window: str,
    nodes: list[Atspi.Accessible],
    trace: Path | None = None,
    *,
    ibus: bool = False,
) -> None:
    cells = [
        node
        for node in nodes
        if node.get_role() == Atspi.Role.TABLE_CELL
        and node.get_name() == "Network team"
    ]
    if len(cells) != 2:
        raise AssertionError("Expected two equal owner cells in the inventory example")
    for cell, syllables in zip(cells, ("zhong", "nihao"), strict=True):
        rect = Atspi.Component.get_extents(cell, Atspi.CoordType.WINDOW)
        run(
            "xdotool",
            "mousemove",
            "--window",
            window,
            str(rect.x + 8),
            str(rect.y + rect.height // 2),
            "click",
            "--repeat",
            "2",
            "--delay",
            "92",
            "1",
        )
        settle()
        cell.clear_cache()
        if not cell.get_state_set().contains(Atspi.StateType.FOCUSED) or (
            trace is None and candidate(ibus)
        ):
            raise AssertionError("Changing rows failed to close the old candidate")
        activate_pinyin(window, ibus=ibus)
        if trace is not None:
            wayland_mark(window, trace, syllables)
        else:
            key(window, *syllables)
            settled_candidate(ibus)
    key(window, "space")
    if trace is None:
        deadline = time.monotonic() + 5
        while candidate(ibus):
            if time.monotonic() >= deadline:
                raise AssertionError("The candidate stayed open after conversion")
            poll()
    key(window, "Return")
    deadline = time.monotonic() + 5
    while True:
        for cell in cells:
            cell.clear_cache()
        values = [cell.get_name() for cell in cells]
        if values == ["Network team", "你好"]:
            break
        if values != ["Network team", "Network team"] or time.monotonic() >= deadline:
            raise AssertionError(
                f"Unexpected table values after conversion: {values!r}"
            )
        poll()
    protocol = "Wayland" if trace else "X11"
    print(f"Passed {protocol} Pinyin switching between two equal table cells.")


def pinyin_fields(
    desktop: Atspi.Accessible, process: subprocess.Popen[bytes], locale: str
) -> tuple[Atspi.Accessible, Atspi.Accessible]:
    zh = locale == "zh-CN"
    nodes = read_window(
        desktop, process, "显示字符数" if zh else "Show character count"
    )
    document = "文档" if zh else "Document"
    search = "在文档中查找" if zh else "Find in document"
    return (
        next(node for node in nodes if node.get_name() == document),
        next(node for node in nodes if node.get_name() == search),
    )


def exercise_pinyin(
    executable: Path,
    path: Path,
    desktop: Atspi.Accessible,
    records: Path | None,
    *,
    locale: str,
    ibus: bool,
) -> None:
    first = path / "first.md"
    second = path / "second.md"
    first.write_text("**ABC** 中文 👩‍💻 العربية", encoding="utf-8")
    second.write_text("**Other** 文档 · 中文", encoding="utf-8")

    def editor(
        process: subprocess.Popen[bytes],
    ) -> tuple[str, Atspi.Accessible, Atspi.Accessible]:
        field, search = pinyin_fields(desktop, process, locale)
        return window_id(process, "Draft"), field, search

    with x11_engine(ibus):
        with (
            child(str(executable), "--locale", locale, str(first)) as one,
            child(str(executable), "--locale", locale, str(second)) as two,
        ):
            w, text, search = editor(one)
            other, destination, _ = editor(two)
            run("xdotool", "windowmove", other, "235", "85")
            original = body(text)
            focus(w, text)
            activate_pinyin(w, ibus=ibus)
            for position in (1, 5, 10, 14):
                popup = compose(w, text, position, "nihao", ibus=ibus)
                cancel_conversion(w, text, original, position, ibus=ibus)
                if ibus:
                    # A canceled mark has no committed bounds. Repeat it, commit
                    # and compare both candidate positions with the inserted glyph.
                    repeated = compose(w, text, position, "nihao", ibus=True)
                    key(w, "space")
                    expected = original[:position] + "你好" + original[position:]
                    wait_for_edit(text, original, expected, position + 1)
                    check_inline_mark(text, position + 1, popup)
                    check_inline_mark(text, position + 1, repeated)
                    key(w, "ctrl+z")
                    wait_for_edit(text, expected, original, position)
            if ibus:
                check_ibus_burst(w, text, original)
            compose(w, text, 1, "zhong", ibus=ibus)
            focus(w, search)
            if candidate(ibus) or body(search):
                raise AssertionError("The previous composition followed focus")
            key(w, "space")
            if body(search) not in ("", " ", "　"):
                raise AssertionError(
                    "The old candidate was committed in the search field"
                )
            focus(w, text)
            activate_pinyin(w, ibus=ibus)
            compose(w, text, 1, "nihao", ibus=ibus)
            focus(other, destination)
            if candidate(ibus) or body(destination) != "Other 文档 · 中文":
                raise AssertionError("Composition followed the active window")
            activate_pinyin(other, ibus=ibus)
            popup = compose(other, destination, 2, "zhongguo", ibus=ibus)
            key(other, "space")
            wait_for_edit(destination, "Other 文档 · 中文", "Ot中国her 文档 · 中文", 3)
            if body(text) != original:
                raise AssertionError(
                    f"Unexpected Pinyin commit, first={body(text)!r}, second={body(destination)!r}"
                )
            if ibus:
                check_inline_mark(destination, 3, popup)
            attrs, start, end = Atspi.Text.get_attribute_run(destination, 2, False)
            if attrs.get("weight") != "700" or (start, end) != (0, 7):
                raise AssertionError("The committed candidate lost its formatting")
            key(other, "ctrl+z")
            wait_for_edit(destination, "Ot中国her 文档 · 中文", "Other 文档 · 中文", 2)
            print(
                f"Passed X11 Pinyin positioning, cancellation, focus, window switch, commit and undo ({locale})."
            )
        if records:
            check_table(records.resolve(), desktop, ibus=ibus)


@contextmanager
def wayland_session(path: Path) -> Iterator[tuple[str, Path, dict[str, str]]]:
    """Nest Sway inside our authenticated test display, without XWayland."""
    if (
        Path(os.environ["XDG_RUNTIME_DIR"]) != path
        or Path(os.environ["XAUTHORITY"]) != path / "Xauthority"
    ):
        raise RuntimeError("Expected a private test display")
    config = path / "sway.conf"
    config.write_text(
        "xwayland disable\noutput * mode 1280x800\nfocus_follows_mouse no\n"
        "seat seat0 fallback true\ndefault_border none\n",
        encoding="utf8",
    )
    env = dict(os.environ)
    for variable in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK", "I3SOCK"):
        env.pop(variable, None)
    env.update(
        WLR_BACKENDS="x11",
        WLR_RENDERER="pixman",
        WLR_X11_OUTPUTS="1",
        XDG_SESSION_TYPE="wayland",
        XDG_CURRENT_DESKTOP="sway",
    )
    with child("sway", "-c", str(config), env=env) as server:
        deadline = time.monotonic() + 18
        while time.monotonic() < deadline:
            if server.poll() is not None:
                raise RuntimeError("The nested Wayland compositor exited early")
            display = next((p for p in path.glob("wayland-*") if p.is_socket()), None)
            ipc = next(
                (
                    p
                    for p in path.glob(f"sway-ipc.*.{server.pid}.sock")
                    if p.is_socket()
                ),
                None,
            )
            if display and ipc:
                break
            poll()
        else:
            raise TimeoutError("Missing private Wayland sockets")
        settle()
        # Only the root window and Sway's single output are visible here.
        windows = run(
            "xdotool", "search", "--onlyvisible", "--maxdepth", "1", "--name", ".*"
        ).splitlines()
        if len(windows) != 2:
            raise RuntimeError("Expected exactly one visible nested output")
        output = windows[1]
        run("xdotool", "windowraise", output, "windowfocus", output)
        env["WAYLAND_DISPLAY"] = display.name
        for name in (
            "DISPLAY",
            "XAUTHORITY",
            "XMODIFIERS",
            "GTK_IM_MODULE",
            "QT_IM_MODULE",
            "WINIT_UNIX_BACKEND",
        ):
            env.pop(name, None)
        yield output, ipc, env


def wait_for_surface(ipc: Path, app: subprocess.Popen[bytes]) -> tuple[int, int]:
    """Require a mapped, focused surface before sending the first click."""
    deadline = time.monotonic() + 20
    while app.poll() is None and time.monotonic() < deadline:
        tree = json.loads(run("swaymsg", "-s", str(ipc), "-r", "-t", "get_tree"))
        pending = [tree]
        while pending:
            entry = pending.pop()
            if entry.get("pid") == app.pid and entry.get("focused"):
                if entry["shell"] != "xdg_shell":
                    raise AssertionError("The app did not open a native Wayland window")
                settle()
                rect = entry["rect"]
                return rect["x"], rect["y"]
            pending.extend(entry["nodes"])
            pending.extend(entry["floating_nodes"])
        poll()
    raise TimeoutError("Missing focused Wayland surface")


def wayland_mark(window: str, trace: Path, syllables: str) -> str:
    start = trace.stat().st_size
    key(window, *syllables)
    with trace.open("rb") as events:
        events.seek(start)
        protocol = events.read().decode("utf8", "replace")
    marks = re.findall(r'zwp_text_input_v3[@#]\d+\.preedit_string\("([^"]+)"', protocol)
    if not marks or marks[-1].replace(" ", "") != syllables:
        raise AssertionError(f"Expected Wayland preedit {syllables}, got {marks}")
    return protocol


def wayland_compose(
    window: str, node: Atspi.Accessible, index: int, trace: Path, syllables: str
) -> None:
    original = body(node)
    place_caret(node, index)
    glyph = Atspi.Text.get_character_extents(node, index, Atspi.CoordType.WINDOW)
    protocol = wayland_mark(window, trace, syllables)
    rects = re.findall(
        r"zwp_text_input_v3[@#]\d+\.set_cursor_rectangle\((-?\d+), (-?\d+), (\d+), (\d+)\)",
        protocol,
    )
    if not rects:
        raise AssertionError("Missing Wayland cursor rectangle")
    if body(node) != original:
        raise AssertionError("Wayland preedit changed the committed document")
    x, y, width, height = map(int, rects[-1])
    distance = min(abs(x - glyph.x), abs(x - glyph.x - glyph.width))
    if (
        distance > 4
        or abs(y - glyph.y) > 3
        or width <= 0
        or abs(height - glyph.height) > 3
    ):
        raise AssertionError(
            f"Unexpected cursor {rects[-1]} at {index} for {glyph.x}, {glyph.y}, {glyph.width}, {glyph.height}"
        )
    print(f"Wayland cursor at {x}, {y}, {width}, {height} for character {index}")


def exercise_wayland(
    executable: Path,
    path: Path,
    desktop: Atspi.Accessible,
    records: Path | None,
    locale: str,
) -> None:
    first = path / "wayland.md"
    first.write_text("**ABC** 中文 👩‍💻 العربية", encoding="utf8")
    trace = path / "wayland-editor.log"
    with (
        wayland_session(path) as (window, ipc, env),
        child(
            "fcitx5",
            "-u",
            "classicui",
            "--disable",
            "xcb,xim,clipboard,notifications,notificationitem,kimpanel,spell",
            env=env,
        ) as engine,
    ):
        wait_for_input_method(engine)
        with (
            trace.open("wb") as messages,
            child(
                str(executable),
                "--locale",
                locale,
                str(first),
                env=dict(env, WAYLAND_DEBUG="client"),
                stderr=messages,
            ) as app,
        ):
            text, search = pinyin_fields(desktop, app, locale)
            wait_for_surface(ipc, app)
            original = body(text)
            focus(window, text)
            activate_pinyin(window)
            for offset in (1, 5, 10, 14):
                wayland_compose(window, text, offset, trace, "nihao")
                key(window, "Escape")
                if body(text) != original:
                    raise AssertionError("Escape changed the Wayland document")
            wayland_compose(window, text, 1, trace, "nihao")
            key(window, "space")
            converted = "A你好BC 中文 👩‍💻 العربية"
            wait_for_edit(text, original, converted, 2)
            attrs, start, end = Atspi.Text.get_attribute_run(text, 1, False)
            if attrs.get("weight") != "700" or (start, end) != (0, 5):
                raise AssertionError("The Wayland commit lost its style")
            key(window, "ctrl+z")
            wait_for_edit(text, converted, original, 1)
            wayland_compose(window, text, 1, trace, "zhong")
            focus(window, search)
            activate_pinyin(window)
            # No intervening Escape or Space to discard the first mark.
            key(window, *"nihao")
            key(window, "space")
            wait_for_edit(search, "", "你好")
            if body(text) != original:
                raise AssertionError(
                    f"Composition crossed Wayland fields: {body(search)!r}"
                )
            print(
                f"Passed Wayland Pinyin rectangles, cancellation, styled commit, undo and field switch ({locale})."
            )
            focus(window, text)
            activate_pinyin(window)
            wayland_compose(window, text, 1, trace, "zhong")
            with child(
                str(executable), "--locale", locale, str(first), env=env
            ) as other:
                destination, _ = pinyin_fields(desktop, other, locale)
                origin = wait_for_surface(ipc, other)
                focus(window, destination, origin)
                place_caret(destination, 2)
                activate_pinyin(window)
                key(window, *"nihao")
                key(window, "space")
                wait_for_edit(destination, original, "AB你好C 中文 👩‍💻 العربية", 3)
                if body(text) != original:
                    raise AssertionError(
                        f"Composition crossed surfaces: {body(text)!r}, {body(destination)!r}"
                    )
                print("Passed Wayland Pinyin switching between two native windows.")
        if records:
            table_trace = path / "wayland-table.log"
            with (
                table_trace.open("wb") as output,
                child(
                    str(records.resolve()),
                    "--cells",
                    env=dict(env, WAYLAND_DEBUG="client"),
                    stderr=output,
                ) as table,
            ):
                cells = read_window(desktop, table, "Network team")
                wait_for_surface(ipc, table)
                exercise_cells(window, cells, table_trace)


def check_rich_notes(
    executable: Path, desktop: Atspi.Accessible, locale: str, private_display: bool
) -> None:
    """Exercise the live table editor using only this child's AT-SPI actions."""
    if locale == "zh-CN":
        title, select_all, table, insert = "富文本便笺", "全选", "表格", "插入 2 × 2"
        cells, merge, split, undo = "单元格", "向右合并", "拆分", "撤销"
        top, middle, bottom = "顶端对齐", "垂直居中", "底端对齐"
    else:
        title, select_all, table, insert = (
            "Rich notes",
            "Select all",
            "Table",
            "Insert 2 × 2",
        )
        cells, merge, split, undo = "Cells", "Merge right", "Split", "Undo"
        top, middle, bottom = "Top", "Middle", "Bottom"
    with child(str(executable), "--locale", locale, "--rich-demo") as app:
        nodes = read_window(desktop, app, title)
        if private_display:
            # A bare Xvfb server has no window manager to activate the
            # application. Focus only the window this probe created.
            run("xdotool", "windowfocus", window_id(app, "Draft"))
            settle()
        editor = next(
            n
            for n in nodes
            if n.get_name() == title
            and n.get_state_set().contains(Atspi.StateType.EDITABLE)
        )
        original = body(editor)
        if not original:
            raise AssertionError("Rich note has no content")

        def invoke(label: str) -> None:
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                for n in read_window(desktop, app, label):
                    if n.get_name() != label:
                        continue
                    # The same button can become enabled after an edit.
                    n.clear_cache()
                    if (
                        "Action" in n.get_interfaces()
                        and n.get_state_set().contains(Atspi.StateType.ENABLED)
                        and n.do_action(0)
                    ):
                        return
                poll()
            raise AssertionError(f"Unavailable editor action {label}")

        invoke(select_all)
        invoke(table)
        for label, expected in [
            (insert, "\n" * 5),
            (insert, "\n" * 10),
            (cells, "\n" * 10),
            # Each successive action requires an updated accessible name.
            (top, "\n" * 10),
            (middle, "\n" * 10),
            (bottom, "\n" * 10),
            (undo, "\n" * 10),
            (undo, "\n" * 10),
            (undo, "\n" * 10),
            (undo, "\n" * 5),
            (merge, "\n" * 4),
            (split, "\n" * 5),
            (undo, "\n" * 4),
            (undo, "\n" * 5),
            (undo, original),
        ]:
            invoke(label)
            settle(0.2)
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                poll()
                if body(editor).replace("\u2029", "\n") == expected:
                    break
            else:
                raise AssertionError(
                    f"Unexpected document after {label} with {len(body(editor))} characters"
                )
        print(
            f"Passed {locale} AT-SPI nested tables, cell alignment, merge, split and undo."
        )


def exercise_orca(
    executable: Path, path: Path, desktop: Atspi.Accessible, locale: str
) -> None:
    from check_orca import reading

    if locale == "zh-CN":
        label, first, second = "富文本便笺", "沿着运河", "星期六清晨"
    else:
        label, first, second = (
            "Rich notes",
            "First light on the canal",
            "Follow the old tram",
        )
    with (
        reading(path) as reader,
        child(str(executable), "--locale", locale, "--rich-demo") as app,
    ):
        nodes = read_window(desktop, app, label)
        editor = next(
            n
            for n in nodes
            if n.get_name() == label
            and n.get_state_set().contains(Atspi.StateType.EDITABLE)
        )
        window = window_id(app, "Draft")
        focus(window, editor)
        reader.expect(label, "entry")
        settle(0.5)
        start = reader.size()

        def navigate(expected_line: int, shortcut: str, expected_speech: str) -> None:
            # Focus speech and input events can still be queued when a
            # software-rendered window is under load. Check both independent
            # providers before issuing the next key.
            settle(0.55)
            key(window, shortcut)
            deadline = time.monotonic() + 6
            while time.monotonic() < deadline:
                editor.clear_cache()
                offset = Atspi.Text.get_caret_offset(editor)
                if (
                    offset >= 0
                    and (expected_line != 0 or offset == 0)
                    and body(editor)[:offset].count("\n") == expected_line
                ):
                    break
                poll()
            else:
                raise AssertionError(
                    f"Orca probe did not reach line {expected_line + 1}"
                )
            reader.expect(expected_speech)

        if not Atspi.Text.set_caret_offset(editor, 0):
            raise AssertionError("Cannot prepare the Orca sample")
        settle()
        # Up and Down request the line in Orca. Ctrl+Home may announce a
        # document boundary instead, depending on verbosity and cursor state.
        navigate(1, "Down", second)
        navigate(0, "Up", first)
        settle(0.55)
        key(window, "shift+Down")
        # Orca can describe the range or read its contents before its state.
        reader.expect("selected")
        settle(0.65)
        editor.clear_cache()
        selected = Atspi.Text.get_selection(editor, 0)
        if selected is None or not Atspi.Text.get_text(
            editor, selected.start_offset, selected.end_offset
        ).startswith(first):
            raise AssertionError("Selected text does not start at the heading")
        reader.check_audio(start)
    print(
        f"Passed {locale} Orca focus, line navigation, selection and private speech synthesis."
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--locale", choices=["en-US", "zh-CN"], default="en-US")
    parser.add_argument(
        "--private-display",
        action="store_true",
        help="Start a private Xvfb desktop without requiring a Pinyin engine",
    )
    parser.add_argument(
        "--rich-notes",
        action="store_true",
        help="Check the editor toolbar and merged cells through AT-SPI",
    )
    x11 = parser.add_mutually_exclusive_group()
    x11.add_argument(
        "--ibus-pinyin",
        action="store_true",
        help="Use a private Xvfb display and IBus Intelligent Pinyin",
    )
    x11.add_argument(
        "--pinyin",
        action="store_true",
        help="Use a private Xvfb display and exercise Fcitx 5 Pinyin",
    )
    parser.add_argument(
        "--wayland-pinyin",
        action="store_true",
        help="Check native Wayland composition in a Sway compositor inside a private Xvfb display",
    )
    parser.add_argument(
        "--records",
        type=Path,
        help="Also test the inventory table from //examples/table:records",
    )
    parser.add_argument(
        "--orca",
        action="store_true",
        help="Read the rich editor with Orca using a private X display and file-only speech output",
    )
    args = parser.parse_args()
    args.private_display |= args.orca or args.wayland_pinyin
    x11_pinyin = args.pinyin or args.ibus_pinyin
    if args.records and not (x11_pinyin or args.wayland_pinyin):
        parser.error("--records requires --pinyin, --ibus-pinyin or --wayland-pinyin")
    os.environ["GSETTINGS_BACKEND"] = "memory"
    meter = "显示字符数" if args.locale == "zh-CN" else "Show character count"
    with tempfile.TemporaryDirectory(prefix="xrack-atspi-") as folder:
        path = Path(folder)
        asset = (
            Path(__file__).resolve().parents[1] / "media" / "assets" / "landscape.png"
        )
        shutil.copyfile(asset, path / "mountains.png")
        source = path / "sample.md"
        source.write_text(
            f"**06:20** *wind* 中文 👩‍💻 العربية\n\n![{ALT}](mountains.png)",
            encoding="utf-8",
        )
        with (
            pinyin_desktop(path, ibus=args.ibus_pinyin)
            if x11_pinyin or args.private_display
            else nullcontext(),
            child("dbus-daemon", "--session", "--nofork", "--print-address=1") as bus,
        ):
            enable_accessibility(bus)
            desktop = Atspi.get_desktop(0)
            with child(
                str(args.executable.resolve()), "--locale", args.locale, str(source)
            ) as app:
                nodes = read_window(desktop, app, meter)
                check_text(nodes)
                check_actions(nodes, meter)
                print(
                    f"Passed {args.locale} AT-SPI with {len(nodes)} descendants, text ranges, image and action."
                )
            if args.orca:
                exercise_orca(args.executable.resolve(), path, desktop, args.locale)
            if args.rich_notes:
                check_rich_notes(
                    args.executable.resolve(),
                    desktop,
                    args.locale,
                    args.private_display or x11_pinyin,
                )
            if x11_pinyin:
                exercise_pinyin(
                    args.executable.resolve(),
                    path,
                    desktop,
                    args.records,
                    locale=args.locale,
                    ibus=args.ibus_pinyin,
                )
            if args.wayland_pinyin:
                exercise_wayland(
                    args.executable.resolve(), path, desktop, args.records, args.locale
                )


if __name__ == "__main__":
    main()
