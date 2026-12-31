"""Launch only the requested GUI children on a private, non-interactive Windows desktop."""

from __future__ import annotations

import ctypes as ct
import subprocess
from collections.abc import Iterator
from contextlib import contextmanager
from ctypes import wintypes as w
from pathlib import Path
from uuid import uuid4

kernel = ct.WinDLL("kernel32", use_last_error=True)
user = ct.WinDLL("user32", use_last_error=True)


class Startup(ct.Structure):
    _fields_ = [
        ("cb", w.DWORD),
        ("reserve", w.LPWSTR),
        ("desktop", w.LPWSTR),
        ("title", w.LPWSTR),
        ("dimensions", w.DWORD * 7),
        ("flags", w.DWORD),
        ("show", w.WORD),
        ("res", w.WORD),
        ("block", ct.c_void_p),
        ("streams", w.HANDLE * 3),
    ]


class Proc(ct.Structure):
    _fields_ = [
        ("process", w.HANDLE),
        ("thread", w.HANDLE),
        ("pid", w.DWORD),
        ("tid", w.DWORD),
    ]


user.CreateDesktopW.argtypes = [
    w.LPCWSTR,
    w.LPCWSTR,
    ct.c_void_p,
    w.DWORD,
    w.DWORD,
    ct.c_void_p,
]
user.CreateDesktopW.restype = w.HANDLE
user.CloseDesktop.argtypes = [w.HANDLE]
kernel.CreateProcessW.argtypes = [
    w.LPCWSTR,
    w.LPWSTR,
    ct.c_void_p,
    ct.c_void_p,
    w.BOOL,
    w.DWORD,
    ct.c_void_p,
    w.LPCWSTR,
    ct.POINTER(Startup),
    ct.POINTER(Proc),
]
kernel.CloseHandle.argtypes = [w.HANDLE]
kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
kernel.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
kernel.GetExitCodeProcess.argtypes = [w.HANDLE, ct.POINTER(w.DWORD)]


@contextmanager
def isolated_desktop() -> Iterator[str]:
    name = "xrack-test-" + uuid4().hex
    desk = user.CreateDesktopW(name, None, None, 0, 0x01EF, None)
    if not desk:
        raise ct.WinError(ct.get_last_error())
    try:
        yield name
    finally:
        user.CloseDesktop(desk)


@contextmanager
def run(exe: Path, desk: str, folder: Path, *args: str) -> Iterator[Proc]:
    exe = Path(exe).resolve(strict=True)
    si = Startup()
    si.cb = ct.sizeof(si)
    si.desktop = desk
    si.flags = 1
    proc = Proc()
    cmd = ct.create_unicode_buffer(subprocess.list2cmdline([str(exe), *args]))
    if not kernel.CreateProcessW(
        str(exe),
        cmd,
        None,
        None,
        False,
        0x08000000,
        None,
        str(folder),
        ct.byref(si),
        ct.byref(proc),
    ):
        raise ct.WinError(ct.get_last_error())
    kernel.CloseHandle(proc.thread)
    try:
        yield proc
    finally:
        if kernel.WaitForSingleObject(proc.process, 300) != 0:
            kernel.TerminateProcess(proc.process, 0)
            kernel.WaitForSingleObject(proc.process, 5000)
        kernel.CloseHandle(proc.process)


def stopped(proc: Proc) -> str | None:
    if kernel.WaitForSingleObject(proc.process, 0):
        return None
    err = w.DWORD()
    kernel.GetExitCodeProcess(proc.process, ct.byref(err))
    return str(err.value)
