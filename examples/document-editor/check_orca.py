"""Capture Orca speech for the isolated Draft window on a private X display."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import time
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path


def start_command(path: Path) -> tuple[list[str], dict[str, str]]:
    """Limit speech to an isolated SSIP socket and a file-only ALSA device."""
    modules = Path(
        os.environ.get("XRACK_SPEECHD_MODULES", "/usr/lib/speech-dispatcher-modules")
    )
    settings = Path(
        os.environ.get(
            "XRACK_SPEECHD_ESPEAK", "/etc/speech-dispatcher/modules/espeak-ng.conf"
        )
    )
    if not (modules / "sd_espeak-ng").is_file():
        raise FileNotFoundError(
            "Install speech-dispatcher-espeak-ng or set XRACK_SPEECHD_MODULES"
        )
    config = path / "dispatcher"
    (config / "modules").mkdir(parents=True)
    shutil.copyfile(settings, config / "modules" / "espeak-ng.conf")
    (config / "speechd.conf").write_text(
        'LogLevel 3\nAudioOutputMethod "alsa"\nAudioALSADevice "draft"\n'
        'AddModule "espeak-ng" "sd_espeak-ng" "espeak-ng.conf"\nDefaultModule espeak-ng\n',
        encoding="ascii",
    )
    alsa = path / "asound.conf"
    alsa.write_text(
        'pcm.sink { type null }\npcm.draft { type file slave.pcm "sink" file '
        + json.dumps(str(path / "speech.raw"))
        + ' format "raw" truncate false }\npcm.!default "draft"\n',
        encoding="utf-8",
    )
    socket = path / "ssip.sock"
    env = dict(
        os.environ,
        SPEECHD_ADDRESS=f"unix_socket:{socket}",
        SPEECHD_SOCKET=str(socket),
        SPEECHD_CMD="/bin/false",
        ALSA_CONFIG_PATH=str(alsa),
        PULSE_SERVER=f"unix:{path / 'no-pulse'}",
        GSETTINGS_BACKEND="memory",
    )
    return [
        "speech-dispatcher",
        "--run-single",
        "-t",
        "0",
        "-C",
        str(config),
        "-m",
        str(modules),
        "-c",
        "unix_socket",
        "-S",
        str(socket),
        "-P",
        str(path / "speech.pid"),
        "-L",
        str(path),
    ], env


@contextmanager
def child(
    command: list[str], env: dict[str, str], output: Path
) -> Iterator[subprocess.Popen[bytes]]:
    with output.open("wb") as stream:
        process = subprocess.Popen(
            command,
            env=env,
            stdout=stream,
            stderr=subprocess.STDOUT,
            stdin=subprocess.DEVNULL,
        )
        try:
            yield process
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(8)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


def log(path: Path) -> str:
    if path.is_file():
        return path.read_text(encoding="utf-8", errors="replace")
    return ""


def running(process: subprocess.Popen[bytes], output: Path) -> None:
    if process.poll() is not None:
        raise RuntimeError(
            f"{process.args[0]} stopped with {process.returncode}. {log(output)[-1000:]}"
        )


@contextmanager
def dispatcher(path: Path) -> Iterator[dict[str, str]]:
    command, env = start_command(path)
    output = path / "speechd.log"
    with child(command, env, output) as process:
        for _ in range(120):
            running(process, output)
            if (path / "ssip.sock").is_socket():
                break
            time.sleep(0.05)
        else:
            raise TimeoutError(
                "The private speech dispatcher did not create its socket"
            )
        yield env
        running(process, output)


@contextmanager
def reading(path: Path) -> Iterator[Speech]:
    """Start Orca only under the temporary desktop created by check-linux."""
    if not os.environ.get("AT_SPI_BUS_ADDRESS") or any(
        os.environ.get(key) != str(path) for key in ("HOME", "XDG_RUNTIME_DIR")
    ):
        raise RuntimeError("Orca checks require the test's private Xvfb session")
    prefs = path / "orca-config"
    prefs.mkdir()
    debug = path / "reader.txt"
    output = path / "orca.log"
    with dispatcher(path) as env:
        # Keep role names stable while reading the actual application's locale.
        env.update(LANGUAGE="en", LC_ALL="C.UTF-8")
        with child(
            [
                "orca",
                "--user-prefs",
                str(prefs),
                "--disable",
                "braille",
                "--enable",
                "speech",
                "--debug-file",
                str(debug),
            ],
            env,
            output,
        ) as process:
            session = Speech(process, output, debug, path / "speech.raw")
            session.check_audio(0)
            session.expect("Screen reader on")
            yield session
            running(process, output)
        # Orca writes a buffered file. Verify the complete transcript only
        # after normal reader shutdown has flushed the final announcements.
        session.verify()


class Speech:
    def __init__(
        self, process: subprocess.Popen[bytes], output: Path, debug: Path, pcm: Path
    ):
        self.process = process
        self.output = output
        self.debug = debug
        self.pcm = pcm
        self.expected: list[tuple[str, ...]] = []

    def size(self) -> int:
        return self.pcm.stat().st_size if self.pcm.is_file() else 0

    def expect(self, *parts: str) -> None:
        self.expected.append(parts)

    def verify(self) -> None:
        events = [
            line.split("SPEECH OUTPUT:", 1)[1]
            for line in log(self.debug).splitlines()
            if "SPEECH OUTPUT:" in line
        ]
        remaining = iter(events)
        for parts in self.expected:
            if not any(all(token in phrase for token in parts) for phrase in remaining):
                raise AssertionError(
                    f"Missing or out-of-order Orca output for {parts}. {log(self.output)[-300:]}"
                )

    def check_audio(self, start: int) -> None:
        for _ in range(80):
            running(self.process, self.output)
            if self.size() >= start + 4096:
                with self.pcm.open("rb") as stream:
                    stream.seek(start)
                    if len(set(stream.read(1024 * 1024))) > 8:
                        return
            time.sleep(0.1)
        raise AssertionError(
            "Orca produced no new synthesized speech during navigation"
        )
