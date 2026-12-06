"""Resolve notices from the Cargo package sources and bundled upstream copies."""

from collections.abc import Iterable
from pathlib import Path


def crate_notices(
    name: str,
    version: str,
    repository: str | None,
    license_expression: str | None,
    license_file: str | None,
    directory: Path,
    files: Iterable[Path],
    workspace: Path,
) -> list[Path]:
    available = set(files)
    if license_file:
        path = directory / license_file
        if path not in available:
            raise ValueError(
                f"missing declared license for {name}-{version}: {license_file}"
            )
        return sorted(
            {
                path,
                *(
                    file
                    for file in available
                    if file.parent == directory and notice_name(file.name)
                ),
            }
        )
    notices = [
        file
        for file in available
        if file.parent == directory and notice_name(file.name)
    ]
    if notices:
        return sorted(notices)

    crate = f"{name}-{version}"
    fallback_root = workspace / "tools/licenses"
    fallback = sorted((fallback_root / crate).glob("LICENSE*"))
    if fallback:
        return fallback
    if (
        crate in {"ndk-0.9.0", "ndk-sys-0.6.0+11769913"}
        and repository == "https://github.com/rust-mobile/ndk"
    ):
        return [fallback_root / "ndk/LICENSE-APACHE", fallback_root / "ndk/LICENSE-MIT"]
    if crate in {
        "accesskit-0.25.2",
        "accesskit_atspi_common-0.21.1",
        "accesskit_consumer-0.39.2",
        "accesskit_macos-0.27.2",
        "accesskit_ios-0.2.2",
        "accesskit_unix-0.24.1",
        "accesskit_windows-0.35.2",
        "accesskit_winit-0.34.2",
    }:
        return [fallback_root / "accesskit/LICENSE-APACHE"]
    if (
        crate == "gif-dispose-6.0.0"
        and license_expression == "MIT OR Apache-2.0"
        or repository
        in ("https://github.com/gfx-rs/rspirv", "https://github.com/aclysma/profiling")
        and "Apache-2.0" in (license_expression or "")
    ):
        return [directory / "Cargo.toml.orig", workspace / "LICENSE-APACHE"]
    if repository == "https://github.com/madsmtm/objc2" and "MIT" in (
        license_expression or ""
    ):
        return [directory / "Cargo.toml.orig", fallback_root / "objc2/LICENSE-MIT"]
    raise ValueError(f"no license files for {crate}")


def notice_name(name: str) -> bool:
    return name.lower().startswith(
        ("license", "licence", "copying", "notice", "unlicense")
    )
