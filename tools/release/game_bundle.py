"""Stage a cooked native game and its optional local media into portable containers.

A release contains a complete inventory and one data file per install group.
Patches address the preceding installation by content ID. They carry only
changed blocks, even for multi-gigabyte assets. These integrity checks assume
a trusted manifest and do not replace a distribution channel's signature.
"""

import argparse
import hashlib
import json
import os
import re
import stat
import time
import unicodedata
import zlib
from collections import deque
from collections.abc import Iterator
from concurrent.futures import Future, ThreadPoolExecutor
from contextlib import ExitStack, contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any, BinaryIO

BLOCK = 1024 * 1024
MIN_BLOCK = 64 * 1024
# A cheap, deterministic boundary search. Fold each byte to a nibble so
# bytes.find can locate a four-symbol pattern in native code. The leading
# zeroes also allow anchors in structured data with zero-filled padding.
SYMBOLS = bytes((v ^ (v >> 4)) & 15 for v in range(256))
ANCHOR = bytes([0, 0, 7, 1])
MAX_INDEX = 64 * 1024 * 1024
INDEX = "release.json"
RECEIPT = ".xrack-install.json"
TOKEN = re.compile(r"[a-z0-9][a-z0-9_-]{0,63}")
SHA = re.compile("[0-9a-f]{64}")
DEVICE = re.compile(r"(?:con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])", re.IGNORECASE)
Record = dict[str, Any]


def require(condition: object, message: str) -> None:
    if not condition:
        raise ValueError(message)


def unique(pairs: list[tuple[str, Any]]) -> Record:
    result: Record = {}
    for key, value in pairs:
        require(key not in result, f"duplicate key {key}")
        result[key] = value
    return result


def encode(data: Record) -> bytes:
    value = json.dumps(
        data, ensure_ascii=False, separators=(",", ":"), sort_keys=True, allow_nan=False
    ).encode("utf8")
    require(len(value) <= MAX_INDEX, "oversized release metadata")
    return value


def load(path: Path) -> Record:
    with path.open("rb") as stream:
        data = stream.read(MAX_INDEX + 1)
    require(len(data) <= MAX_INDEX, "oversized release metadata")
    obj = json.loads(data, object_pairs_hook=unique)
    require(isinstance(obj, dict), "expected a JSON object")
    return obj


def valid_hash(value: object) -> bool:
    return isinstance(value, str) and SHA.fullmatch(value) is not None


def integer(value: object) -> bool:
    return type(value) is int and 0 <= value < 1 << 63


def token(value: object) -> bool:
    return (
        isinstance(value, str)
        and TOKEN.fullmatch(value) is not None
        and not DEVICE.fullmatch(value)
    )


def portable(path: object) -> str:
    if (
        not isinstance(path, str)
        or not path
        or path.split("/")[0].casefold() == RECEIPT
    ):
        raise ValueError(f"invalid game path {path!r}")
    for name in path.split("/"):
        require(
            name
            and not name.endswith((".", " "))
            and not DEVICE.fullmatch(name.split(".")[0].rstrip())
            and not any(c in '<>:"\\|?*' or ord(c) < 32 for c in name),
            f"non-portable game path {path!r}",
        )
    return path


def check_names(names: list[str], directories: list[str] | None = None) -> None:
    seen: dict[str, tuple[str, bool]] = {}
    dirs = directories or []
    require(
        isinstance(dirs, list)
        and all(isinstance(s, str) for s in dirs)
        and len(set(dirs)) == len(dirs),
        "invalid directory inventory",
    )
    for i, path in enumerate(names + dirs):
        parts = portable(path).split("/")
        for end in range(1, len(parts) + 1):
            prefix = "/".join(parts[:end])
            key = unicodedata.normalize("NFC", prefix).casefold()
            value = (prefix, i < len(names) and end == len(parts))
            require(
                seen.setdefault(key, value) == value,
                f"conflicting game paths at {prefix}",
            )


def plain(path: Path) -> os.stat_result:
    info = path.lstat()
    require(
        not stat.S_ISLNK(info.st_mode)
        and not getattr(info, "st_file_attributes", 0)
        & stat.FILE_ATTRIBUTE_REPARSE_POINT,
        f"linked package input {path}",
    )
    return info


def inside(root: Path, name: str, directory: bool = False) -> Path:
    path = root
    for part in portable(name).split("/"):
        path /= part
        info = plain(path)
    if directory:
        require(stat.S_ISDIR(info.st_mode), f"not a directory {name}")
    else:
        require(stat.S_ISREG(info.st_mode), f"not a regular file {name}")
    return path


def tree(root: Path, folder: Path, extensions: set[str]) -> Iterator[str]:
    for path in sorted(folder.iterdir()):
        info = plain(path)
        if stat.S_ISDIR(info.st_mode):
            yield from tree(root, path, extensions)
        elif path.suffix.casefold() in extensions:
            require(stat.S_ISREG(info.st_mode), f"not a regular file {path}")
            yield portable(path.relative_to(root).as_posix())


def inventory(root: Path | dict[str, Path], recipe: Record) -> dict[str, str]:
    require(
        set(recipe) - {"directories"}
        == {"target", "build", "entry", "chunks", "required"},
        "expected target, build, entry, chunks and required",
    )
    require(
        token(recipe["target"]) and token(recipe["build"]),
        "invalid target or build label",
    )
    chunks = recipe["chunks"]
    require(isinstance(chunks, dict) and "core" in chunks, "missing core chunk")
    files: dict[str, str] = {}
    for group, inputs in chunks.items():
        require(
            token(group) and isinstance(inputs, list) and inputs,
            f"invalid chunk {group}",
        )
        for item in inputs:
            if isinstance(item, str):
                if isinstance(root, Path):
                    inside(root, item)
                else:
                    require(
                        portable(item) in root, f"missing declared game input {item}"
                    )
                selected = [item]
            else:
                require(
                    isinstance(item, dict) and set(item) == {"tree", "extensions"},
                    "expected file or a tree with explicit extensions",
                )
                suffixes = item["extensions"]
                require(
                    isinstance(suffixes, list)
                    and suffixes
                    and all(
                        isinstance(v, str) and re.fullmatch(r"\.[a-z0-9]+", v)
                        for v in suffixes
                    ),
                    "invalid tree extensions",
                )
                folder = portable(item["tree"])
                if isinstance(root, Path):
                    selected = list(
                        tree(root, inside(root, folder, True), set(suffixes))
                    )
                else:
                    selected = sorted(
                        name
                        for name in root
                        if name.startswith(folder + "/")
                        and Path(name).suffix.casefold() in suffixes
                    )
                require(selected, f"empty tree selection {item['tree']}")
            for name in selected:
                require(name not in files, f"multiple chunk owners for {name}")
                files[name] = group
    dirs = recipe.get("directories", [])
    require(isinstance(dirs, list), "expected a directory list")
    check_names(list(files), dirs)
    if isinstance(root, Path):
        for folder in dirs:
            inside(root, folder, True)
    else:
        extra = root.keys() - files.keys()
        if extra:
            raise ValueError(f"declared file has no install group: {min(extra)}")
    require(
        files.get(portable(recipe["entry"])) == "core", "game entry must be in core"
    )
    require(
        isinstance(recipe["required"], list), "expected a list of required core files"
    )
    for name in recipe["required"]:
        require(
            files.get(portable(name)) == "core",
            f"missing required core dependency {name}",
        )
    return files


@contextmanager
def staging(destination: Path) -> Iterator[Path]:
    require(not os.path.lexists(destination), f"output already exists {destination}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix=".xrack-build-", dir=destination.parent) as tmp:
        staged = Path(tmp) / "tree"
        staged.mkdir()
        yield staged
        publish(staged, destination)


def publish(staged: Path, destination: Path) -> None:
    # Windows may briefly deny a directory rename after the last large
    # file closes. Retry only a transient Windows error. Always recheck
    # ownership of the output name before making the tree visible.
    for attempt in range(8):
        require(
            not os.path.lexists(destination),
            f"output appeared during staging {destination}",
        )
        try:
            staged.rename(destination)
            return
        except OSError as exc:
            if getattr(exc, "winerror", None) not in (5, 32, 33) or attempt == 7:
                raise
            time.sleep(0.015 * (2**attempt))


def content_id(index: Record) -> str:
    """Identify the same installed game regardless of the delivery route."""
    catalog = {k: index[k] for k in ("target", "build", "entry")}
    # Installed layout version. Changes to the transport must not split
    # players into separate update chains.
    catalog["version"] = 1
    catalog["directories"] = sorted(index.get("directories", []))
    catalog["files"] = {
        name: {k: record[k] for k in ("size", "sha256", "executable", "chunk")}
        for name, record in index["files"].items()
    }
    return hashlib.sha256(encode(catalog)).hexdigest()


def fingerprint(index: Record) -> str:
    return hashlib.sha256(
        encode({k: v for k, v in index.items() if k != "id"})
    ).hexdigest()


def pieces(source: BinaryIO, version: int) -> Iterator[bytes]:
    """Cut at the first anchor after 64 KiB, at most 1 MiB from the last cut."""
    if version == 1:
        while block := source.read(BLOCK):
            yield block
        return
    tail = b""
    while True:
        chunk = source.read(BLOCK)
        data = tail + chunk
        symbols = data.translate(SYMBOLS)
        start = 0
        while len(data) - start >= BLOCK or (not chunk and start < len(data)):
            limit = min(start + BLOCK, len(data))
            at = symbols.find(ANCHOR, start + MIN_BLOCK - len(ANCHOR), limit)
            end = at + len(ANCHOR) if at >= 0 else limit
            yield data[start:end]
            start = end
        if not chunk:
            return
        tail = data[start:]


def extents(file: Record, version: int) -> Iterator[tuple[str, int | None, int, int]]:
    """Yield digest, container offset, stored bytes or base offset, plain size."""
    blocks = file["blocks"]
    require(isinstance(blocks, list), "missing block list")
    total = 0
    for i, part in enumerate(blocks):
        require(
            isinstance(part, list) and len(part) == 2 + version and valid_hash(part[0]),
            "invalid block record",
        )
        digest, offset, size = part[:3]
        length = min(BLOCK, file["size"] - total) if version == 1 else part[3]
        require(
            integer(length)
            and 0 < length <= BLOCK
            and (length >= MIN_BLOCK or i + 1 == len(blocks)),
            "invalid block length",
        )
        total += length
        require(integer(size), "invalid stored length or base offset")
        if offset is None:
            if version == 1:
                require(size == 0, "invalid legacy patch reference")
                size = i * BLOCK
            require(integer(size + length), "invalid base range")
        else:
            require(integer(offset) and 0 < size <= length, "invalid stored block")
        yield digest, offset, size, length
    require(total == file["size"], "invalid block count or total length")


def previous_offsets(file: Record, version: int) -> dict[tuple[str, int], int]:
    # These are offsets in the assembled file. Its own transport may have
    # used a mix of compressed blocks and references to an even older build.
    offsets: dict[tuple[str, int], int] = {}
    start = 0
    for digest, _, _, length in extents(file, version):
        offsets.setdefault((digest, length), start)
        start += length
    return offsets


def validate(index: Record) -> dict[str, int]:
    require(
        isinstance(index, dict)
        and set(index) - {"directories"}
        == {"version", "target", "build", "entry", "base", "files", "id"},
        "invalid release schema",
    )
    require(
        type(index["version"]) is int
        and index["version"] in (1, 2)
        and token(index["target"])
        and token(index["build"]),
        "unsupported release",
    )
    require(index["id"] == fingerprint(index), "release ID mismatch")
    require(index["base"] is None or valid_hash(index["base"]), "invalid base release")
    files = index["files"]
    require(
        isinstance(files, dict) and portable(index["entry"]) in files,
        "missing game entry",
    )
    dirs = index.get("directories", [])
    require(isinstance(dirs, list), "expected a directory list")
    check_names(list(files), dirs)
    sizes: dict[str, int] = {}
    for name in sorted(files):
        file = files[name]
        require(
            isinstance(file, dict)
            and set(file) == {"chunk", "size", "sha256", "blocks", "executable"},
            f"invalid record for {name}",
        )
        group = file["chunk"]
        require(
            token(group)
            and integer(file["size"])
            and valid_hash(file["sha256"])
            and type(file["executable"]) is bool,
            f"invalid attributes for {name}",
        )
        end = sizes.setdefault(group, 0)
        for _, offset, stored, _ in extents(file, index["version"]):
            if offset is None:
                require(index["base"] is not None, "invalid patch reference")
            else:
                require(offset == end, f"invalid extent for {name}")
                end += stored
        sizes[group] = end
    require(files[index["entry"]]["chunk"] == "core", "missing core executable")
    return sizes


UPDATE = "update.json"


def inherited(record: Record, version: int) -> Record:
    """Point into the installed file independently of how the base shipped."""
    offset = 0
    blocks: list[list[Any]] = []
    for digest, _, _, size in extents(record, version):
        blocks.append([digest, None, offset, size])
        offset += size
    return {**record, "blocks": blocks}


def expand_update(update: Record, old: Record) -> Record:
    require(
        set(update)
        == {
            "format",
            "base",
            "target",
            "build",
            "entry",
            "directories",
            "remove",
            "changes",
            "content_id",
            "id",
        }
        and update["format"] == "xrack-update-v1"
        and update["id"] == fingerprint(update),
        "invalid compact update",
    )
    require(
        update["base"] == content_id(old) and update["target"] == old["target"],
        "wrong compact update base",
    )
    remove = update["remove"]
    changes = update["changes"]
    require(
        isinstance(remove, list) and isinstance(changes, dict), "invalid change list"
    )
    for name in remove:
        require(
            portable(name) in old["files"] and name not in changes, "invalid removal"
        )
    omitted = set(remove)
    require(len(omitted) == len(remove), "duplicate removal")
    files = {
        name: inherited(record, old["version"])
        for name, record in old["files"].items()
        if name not in omitted and name not in changes
    }
    files.update(changes)
    index = {
        key: update[key] for key in ("entry", "base", "target", "build", "directories")
    }
    index.update(version=2, files=files)
    index["id"] = fingerprint(index)
    validate(index)
    require(content_id(index) == update["content_id"], "wrong compact update result")
    return index


def update_manifest(old: Record, new: Record) -> Record:
    """Reconstruct unchanged file records from any equivalent installation."""
    require(
        new["version"] == 2 and new["base"] == content_id(old),
        "expected a matching version 2 patch",
    )
    changes: Record = {}
    for name, item in new["files"].items():
        previous = old["files"].get(name)
        if (
            previous
            and all(
                previous[key] == item[key]
                for key in ("size", "sha256", "chunk", "executable")
            )
            and all(part[1] is None for part in item["blocks"])
        ):
            continue
        changes[name] = item
    update = {
        "format": "xrack-update-v1",
        "base": new["base"],
        "target": new["target"],
        "build": new["build"],
        "entry": new["entry"],
        "directories": new.get("directories", []),
        "remove": sorted(old["files"].keys() - new["files"].keys()),
        "changes": changes,
        "content_id": content_id(new),
    }
    update["id"] = fingerprint(update)
    sizes = validate(expand_update(update, old))
    require(sizes == validate(new), "compact update lost a payload")
    return update


def compact(patch: Path, base: Path, out: Path) -> Record:
    """Produce a smaller distribution tree while keeping the publisher's full catalog."""
    old = release(base)
    new = release(patch)
    for path in (patch, base):
        require(
            not out.resolve().is_relative_to(path.resolve()),
            "keep the update outside the source releases",
        )
    update = update_manifest(old, new)
    sizes = validate(new)
    changes = update["changes"]
    metadata = encode(update)
    with staging(out) as dest:
        for group, size in sizes.items():
            relative = stored_chunk(group)
            src = inside(patch, relative)
            require(src.stat().st_size == size, f"incomplete container {group}")
            with src.open("rb") as source, (dest / relative).open("xb") as output:
                while data := source.read(BLOCK):
                    output.write(data)
                require(output.tell() == size, f"changed container {group}")
        (dest / UPDATE).write_bytes(metadata)
    return {
        "content_id": update["content_id"],
        "update_id": update["id"],
        "changed_files": len(changes),
        "removed_files": len(update["remove"]),
        "inherited_files": len(new["files"]) - len(changes),
        "original_index_bytes": inside(patch, INDEX).stat().st_size,
        "compact_index_bytes": len(metadata),
        "transfer_bytes": sum(sizes.values()) + len(metadata),
    }


def release(folder: Path, installed_base: Path | None = None) -> Record:
    if os.path.lexists(folder / UPDATE):
        require(not os.path.lexists(folder / INDEX), "ambiguous release metadata")
        if installed_base is None:
            raise ValueError(
                "compact updates require the previous installation as --base"
            )
        old, _ = receipt(installed_base)
        return expand_update(load(inside(folder, UPDATE)), old)
    index = load(inside(folder, INDEX))
    validate(index)
    return index


def stored_chunk(group: str) -> str:
    return f"{group}.xrc"


def player_receipt(sources: dict[str, Path], artifacts: dict[str, Path]) -> Record:
    """Record content identities independently of paths, mtimes and install format."""
    result: Record = {"version": 1}
    for group, paths in (("sources", sources), ("artifacts", artifacts)):
        require(paths, f"empty player {group}")
        check_names(list(paths))
        hashes: dict[str, str] = {}
        for name, source in paths.items():
            require(
                group == "sources" or "/" not in name,
                "expected player artifact basename",
            )
            file = source.resolve(strict=True)
            require(file.is_file(), f"expected a file for {name}")
            with file.open("rb") as data:
                hashes[portable(name)] = hashlib.file_digest(data, "sha256").hexdigest()
        result[group] = hashes
    return result


def check_budget(size: int, limit: int | None) -> None:
    require(
        limit is None or size <= limit,
        f"installation requires {size} bytes, exceeds the requested budget",
    )


def compress_block(data: bytes, level: int) -> bytes:
    if level == 0:
        return data
    packed = zlib.compress(data, level)
    return packed if len(packed) < len(data) else data


class BlockWriter:
    """Keep work bounded and commit offsets in deterministic input order."""

    def __init__(self, stack: ExitStack, workers: int, level: int) -> None:
        require(
            integer(workers) and 1 <= workers <= 16,
            "expected 1 to 16 compression workers",
        )
        require(integer(level) and 0 <= level <= 9, "expected compression level 0 to 9")
        self.level = level
        self.window = workers * 2
        self.pool = (
            stack.enter_context(ThreadPoolExecutor(max_workers=workers))
            if workers > 1 and level
            else None
        )
        self.pending: deque[tuple[BinaryIO, list[Any], Future[bytes]]] = deque()

    @staticmethod
    def write(sink: BinaryIO, span: list[Any], data: bytes) -> None:
        span[1] = sink.tell()
        span[2] = len(data)
        sink.write(data)

    def append(self, sink: BinaryIO, span: list[Any], data: bytes) -> None:
        if self.pool is None:
            self.write(sink, span, compress_block(data, self.level))
            return
        job = self.pool.submit(compress_block, data, self.level)
        self.pending.append((sink, span, job))
        if len(self.pending) >= self.window:
            self.flush_one()

    def flush_one(self) -> None:
        sink, span, job = self.pending.popleft()
        self.write(sink, span, job.result())

    def finish(self) -> None:
        while self.pending:
            self.flush_one()


def pack(
    root: Path,
    recipe: Record,
    out: Path,
    base: Path | None = None,
    limit: int | None = None,
    *,
    content_defined: bool = False,
    workers: int = 1,
    compression_level: int = 1,
) -> Record:
    return _pack(
        root.resolve(strict=True),
        recipe,
        out,
        release(base) if base else None,
        limit,
        content_defined,
        workers=workers,
        compression_level=compression_level,
    )


def _pack(
    root: Path | dict[str, Path],
    recipe: Record,
    out: Path,
    old: Record | None,
    limit: int | None,
    content_defined: bool,
    *,
    workers: int = 1,
    compression_level: int = 1,
) -> Record:
    # A Bazel action supplies its complete input map. Directory selectors
    # must never discover neighboring files outside the declared inputs.
    files = inventory(root, recipe)
    require(not old or old["target"] == recipe["target"], "patch target mismatch")
    version = 2 if content_defined or (old and old["version"] == 2) else 1
    records: dict[str, Record] = {}
    index: Record = {
        "version": version,
        "target": recipe["target"],
        "build": recipe["build"],
        "entry": recipe["entry"],
        "base": content_id(old) if old else None,
        "files": records,
    }
    if recipe.get("directories"):
        index["directories"] = sorted(recipe["directories"])
    total = 0
    with staging(out) as dest:
        with ExitStack() as stack:
            streams = {
                g: stack.enter_context((dest / stored_chunk(g)).open("xb"))
                for g in sorted(set(files.values()))
            }
            writer = BlockWriter(stack, workers, compression_level)
            for name, group in sorted(files.items()):
                path = inside(root, name) if isinstance(root, Path) else root[name]
                sink = streams[group]
                before = old["files"].get(name) if old else None
                prior = before["blocks"] if before and before["chunk"] == group else []
                digest = hashlib.sha256()
                spans: list[list[Any]] = []
                with path.open("rb") as source:
                    initial = os.fstat(source.fileno())
                    total += initial.st_size
                    check_budget(total, limit)
                    # A whole-file hash also checks replacements with identical
                    # size and timestamp. For unchanged v2 files it avoids a
                    # second digest per block and a fresh boundary scan.
                    same = False
                    if version == 2 and prior and initial.st_size == before["size"]:
                        digest = hashlib.file_digest(source, "sha256")
                        same = digest.hexdigest() == before["sha256"]
                        if not same or old["version"] == 1:
                            # A changed file or a v1 migration needs new cuts.
                            source.seek(0)
                            digest = hashlib.sha256()
                    if same and old["version"] == 2:
                        size = initial.st_size
                        spans = inherited(before, 2)["blocks"]
                        offsets = {}
                        blocks = iter(())
                    else:
                        size = 0
                        offsets = (
                            previous_offsets(before, old["version"])
                            if version == 2 and prior and not same
                            else {}
                        )
                        blocks = pieces(source, version)
                    for block in blocks:
                        size += len(block)
                        require(size <= initial.st_size, f"growing source {name}")
                        digest.update(block)
                        key = hashlib.sha256(block).hexdigest()
                        i = len(spans)
                        if same:
                            spans.append([key, None, size - len(block), len(block)])
                            continue
                        if (
                            version == 2
                            and (location := offsets.get((key, len(block)))) is not None
                        ):
                            spans.append([key, None, location, len(block)])
                            continue
                        if version == 1 and i < len(prior) and prior[i][0] == key:
                            spans.append([key, None, 0])
                            continue
                        span: list[Any] = [key, 0, 0]
                        if version == 2:
                            span.append(len(block))
                        spans.append(span)
                        writer.append(sink, span, block)
                    final = os.fstat(source.fileno())
                    require(
                        size == initial.st_size == final.st_size
                        and (not same or digest.hexdigest() == before["sha256"])
                        and initial.st_mtime_ns == final.st_mtime_ns
                        and os.path.samestat(final, plain(path)),
                        f"changed input {name}",
                    )
                records[name] = {
                    "chunk": group,
                    "size": size,
                    "sha256": digest.hexdigest(),
                    "blocks": spans,
                    "executable": bool(initial.st_mode & 0o111)
                    or name == recipe["entry"],
                }
            writer.finish()
        index["id"] = fingerprint(index)
        validate(index)
        (dest / INDEX).write_bytes(encode(index))
    return index


def receipt(folder: Path) -> tuple[Record, set[str]]:
    path = folder / RECEIPT
    require(stat.S_ISREG(plain(path).st_mode), "missing installation receipt")
    data = load(path)
    require(
        set(data) == {"release", "installed"} and isinstance(data["installed"], list),
        "invalid installation receipt",
    )
    index = data["release"]
    sizes = validate(index)
    require(all(token(v) for v in data["installed"]), "invalid installed group")
    groups = set(data["installed"])
    require(
        "core" in groups
        and groups <= sizes.keys()
        and len(groups) == len(data["installed"]),
        "unknown or missing installed chunk",
    )
    return index, groups


def verify(
    folder: Path, expected: Path | None = None, *, base: Path | None = None
) -> Record:
    index, groups = receipt(folder)
    if expected is not None:
        require(
            content_id(index) == content_id(release(expected, base)),
            "installation does not match expected release",
        )
    for name in index.get("directories", []):
        inside(folder, name, True)
    for name, record in index["files"].items():
        if record["chunk"] not in groups:
            continue
        path = inside(folder, name)
        require(path.stat().st_size == record["size"], f"unexpected file size {name}")
        with path.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256")
        require(
            digest.hexdigest() == record["sha256"], f"corrupt installed file {name}"
        )
        if record["executable"] and os.name != "nt":
            require(os.access(path, os.X_OK), f"lost executable mode {name}")
    return summary(index, groups)


def read_block(stream: BinaryIO, offset: int, stored: int, size: int) -> bytes:
    stream.seek(offset)
    block = stream.read(stored)
    require(len(block) == stored, "short container read")
    if stored < size:
        decoder = zlib.decompressobj()
        block = decoder.decompress(block, size + 1)
        require(
            decoder.eof and not decoder.unused_data and len(block) == size,
            "invalid compressed block",
        )
    return block


def resume_directory(out: Path) -> Path:
    # Use a fixed-length sibling to avoid adding a long suffix to the game
    # title. The plan also checks the full destination before the first write.
    path = os.path.normcase(str(out.resolve()))
    key = hashlib.sha256(os.fsencode(path)).hexdigest()[:24]
    return out.parent / (".xrack-resume-" + key)


def lock_plan(stream: BinaryIO) -> None:
    # Released by closing the file, including after an interrupted process.
    if os.name == "nt":
        import msvcrt

        msvcrt.locking(stream.fileno(), msvcrt.LK_NBLCK, 1)
    else:
        import fcntl

        fcntl.flock(stream.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)


def staged_sizes(
    root: Path, selected: dict[str, Record], directories: list[str]
) -> dict[str, int]:
    """Allow only regular, private files and directories in this installation."""
    allowed = set(directories)
    for name in [*selected, *directories]:
        allowed.update(p.as_posix() for p in Path(name).parents)
    sizes: dict[str, int] = {}
    pending = [root]
    while pending:
        for path in pending.pop().iterdir():
            name = path.relative_to(root).as_posix()
            info = plain(path)
            if stat.S_ISDIR(info.st_mode):
                require(name in allowed, f"unexpected staged directory {name}")
                pending.append(path)
                continue
            require(
                stat.S_ISREG(info.st_mode) and info.st_nlink == 1,
                f"expected a private staged file {name}",
            )
            # A crash can interrupt the final receipt write. It is always
            # rebuilt from the supplied release after all file checks pass.
            if name == RECEIPT:
                require(info.st_size <= MAX_INDEX, "oversized staged receipt")
                continue
            require(name in selected, f"unexpected staged file {name}")
            require(
                info.st_size <= selected[name]["size"], f"oversized staged file {name}"
            )
            sizes[name] = info.st_size
    return sizes


@contextmanager
def install_tree(
    out: Path,
    index: Record,
    groups: set[str],
    selected: dict[str, Record],
    resume: bool,
) -> Iterator[tuple[Path, dict[str, int]]]:
    if not resume:
        with staging(out) as dest:
            yield dest, {}
        return
    require(not os.path.lexists(out), f"output already exists {out}")
    work = resume_directory(out)
    require(work != out, "invalid resume destination")
    plan = encode(
        {
            "destination": os.path.normcase(str(out.resolve())),
            "release": index["id"],
            "groups": sorted(groups),
        }
    )
    if not os.path.lexists(work):
        with staging(work) as initial:
            (initial / "plan.json").write_bytes(plan)
            (initial / "tree").mkdir()
    require(stat.S_ISDIR(plain(work).st_mode), "expected resume directory")
    marker = work / "plan.json"
    info = plain(marker)
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, "invalid resume plan")
    with marker.open("r+b") as lock:
        lock_plan(lock)
        require(
            lock.read(len(plan) + 1) == plan,
            f"different installation pending in {work}",
        )
        dest = inside(work, "tree", True)
        require(not os.path.lexists(out), f"output already exists {out}")
        sizes = staged_sizes(dest, selected, index.get("directories", []))
        yield dest, sizes
        publish(dest, out)
    # The rename already succeeded. A locked control file must not turn a
    # verified installation into a failed one. Never remove unknown contents.
    try:
        marker.unlink()
        work.rmdir()
    except OSError:
        pass


def install(
    bundle: Path,
    out: Path,
    base: Path | None = None,
    chunks: list[str] | None = None,
    limit: int | None = None,
    target: str | None = None,
    *,
    repair_from: Path | None = None,
    resume: bool = False,
) -> Record:
    index = release(bundle, base)
    sizes = validate(index)
    require(target is None or target == index["target"], "unexpected package target")
    for original in (base, repair_from):
        if original is not None:
            require(
                not out.resolve().is_relative_to(original.resolve()),
                "keep the new installation outside the previous one",
            )
    existing: set[str] = set()
    if repair_from is not None:
        require(base is None and index["base"] is None, "repair needs a full release")
        installed_index, existing = receipt(repair_from)
        require(
            content_id(index) == content_id(installed_index),
            "repair requires the same installed build",
        )
        groups = existing.union(chunks or [])
    else:
        groups = set(sizes) if chunks is None else {"core", *chunks}
    require(groups <= sizes.keys(), "unknown installation chunk")
    selected = {name: f for name, f in index["files"].items() if f["chunk"] in groups}
    check_budget(sum(f["size"] for f in selected.values()), limit)
    needs_base = any(part[1] is None for f in selected.values() for part in f["blocks"])
    previous: Record = {}
    installed: set[str] = set()
    if needs_base:
        if base is None:
            raise ValueError("missing patch base")
        previous, installed = receipt(base)
        require(
            # Also accept the transport-specific ID recorded by older v1 patches.
            index["base"] in (content_id(previous), previous["id"])
            and previous["target"] == index["target"],
            "wrong patch base",
        )
    recovered = fetched = reused = resumed = 0
    with install_tree(out, index, groups, selected, resume) as (dest, partial):
        with ExitStack() as stack:
            for name in index.get("directories", []):
                (dest / name).mkdir(parents=True, exist_ok=True)
            sources: dict[str, BinaryIO] = {}

            def container(group: str) -> BinaryIO:
                if group in sources:
                    return sources[group]
                path = inside(bundle, stored_chunk(group))
                require(
                    path.stat().st_size == sizes[group], f"incomplete container {group}"
                )
                sources[group] = stack.enter_context(path.open("rb"))
                return sources[group]

            # During repair a healthy group needs only the trusted release
            # manifest. Its container need not be present on this machine.
            if repair_from is None and not resume:
                for group in sorted(groups):
                    container(group)
            for name, file in selected.items():
                path = dest / name
                path.parent.mkdir(parents=True, exist_ok=True)
                digest = hashlib.sha256()
                saved = partial.get(name, 0)
                with (
                    path.open("r+b" if name in partial else "xb") as output,
                    ExitStack() as opened,
                ):
                    prior = previous.get("files", {}).get(name)
                    old: BinaryIO | None = None
                    local: BinaryIO | None = None
                    if repair_from is not None and file["chunk"] in existing:
                        try:
                            local = opened.enter_context(
                                inside(repair_from, name).open("rb")
                            )
                        except FileNotFoundError:
                            pass
                    for i, (key, offset, stored, length) in enumerate(
                        extents(file, index["version"])
                    ):
                        if offset is None:
                            if (
                                base is None
                                or not prior
                                or prior["chunk"] != file["chunk"]
                                or file["chunk"] not in installed
                            ):
                                raise ValueError(f"missing installed base for {name}")
                            require(
                                stored + length <= prior["size"],
                                f"invalid base range for {name}",
                            )
                        # Incomplete, stale and torn blocks are rewritten in
                        # place. No saved cursor or digest state is trusted.
                        start = output.tell()
                        if start + length <= saved:
                            candidate = output.read(length)
                            if (
                                len(candidate) == length
                                and hashlib.sha256(candidate).hexdigest() == key
                            ):
                                digest.update(candidate)
                                resumed += length
                                continue
                            output.seek(start)
                        if offset is None:
                            if old is None:
                                if base is None:
                                    raise ValueError("missing patch base")
                                old = opened.enter_context(
                                    inside(base, name).open("rb")
                                )
                            block = read_block(old, stored, length, length)
                        else:
                            # Use the full package's boundaries even if the
                            # installed copy came from a different patch chain.
                            if local is not None:
                                local.seek(output.tell())
                                block = local.read(length)
                                if (
                                    len(block) == length
                                    and hashlib.sha256(block).hexdigest() == key
                                ):
                                    output.write(block)
                                    digest.update(block)
                                    reused += length
                                    continue
                            block = read_block(
                                container(file["chunk"]), offset, stored, length
                            )
                            recovered += length
                            fetched += stored
                        require(
                            hashlib.sha256(block).hexdigest() == key,
                            f"wrong block {i} of {name}",
                        )
                        output.write(block)
                        digest.update(block)
                    require(
                        output.tell() == file["size"]
                        and digest.hexdigest() == file["sha256"],
                        f"file verification failed for {name}",
                    )
                if file["executable"] and os.name != "nt":
                    path.chmod(0o755)
        (dest / RECEIPT).write_bytes(
            encode({"release": index, "installed": sorted(groups)})
        )
    result = summary(index, groups)
    if resume:
        result["resume"] = {
            "verified_staged_bytes": resumed,
            "written_bytes": sum(file["size"] for file in selected.values()) - resumed,
            "container_bytes_read": fetched,
        }
    if repair_from is not None:
        result["repair"] = {
            "verified_local_bytes": reused,
            "restored_bytes": recovered,
            "container_bytes_read": fetched,
        }
    return result


def summary(index: Record, groups: set[str] | None = None) -> Record:
    sizes = validate(index)
    selected = groups if groups is not None else set(sizes)
    report: Record = {}
    for group in sorted(selected):
        files = [file for file in index["files"].values() if file["chunk"] == group]
        reuse = sum(
            length
            for f in files
            for _, offset, _, length in extents(f, index["version"])
            if offset is None
        )
        report[group] = {
            "files": len(files),
            "installed_bytes": sum(f["size"] for f in files),
            "container_bytes": sizes[group],
            "reused_bytes": reuse,
        }
    return {
        "id": index["id"],
        "content_id": content_id(index),
        "target": index["target"],
        "build": index["build"],
        "entry": index["entry"],
        "base": index["base"],
        "chunks": report,
        "not_installed": sorted(set(sizes) - selected),
    }


def main() -> None:
    cli = argparse.ArgumentParser(description=__doc__)
    commands = cli.add_subparsers(dest="action", required=True)
    build = commands.add_parser(
        "pack", help="stage an explicit allowlist into a full or incremental bundle"
    )
    build.add_argument("root", type=Path)
    build.add_argument("recipe", type=Path)
    build.add_argument("out", type=Path)
    build.add_argument("--base", type=Path, help="previous release bundle")
    build.add_argument("--max-bytes", type=int)
    build.add_argument(
        "--workers", type=int, default=1, help="parallel compression workers (1-16)"
    )
    build.add_argument(
        "--compression-level",
        type=int,
        default=1,
        help="zlib level (0-9), 0 stores raw blocks",
    )
    build.add_argument(
        "--content-defined",
        action="store_true",
        help="use version 2 to reuse shifted blocks in subsequent patches",
    )
    portable_update = commands.add_parser(
        "compact", help="omit records for unchanged files from a version 2 patch"
    )
    portable_update.add_argument("patch", type=Path)
    portable_update.add_argument("out", type=Path)
    portable_update.add_argument(
        "--base", required=True, type=Path, help="publisher's previous release"
    )
    apply = commands.add_parser(
        "install", help="assemble a verified new tree without touching the live build"
    )
    apply.add_argument("bundle", type=Path)
    apply.add_argument("out", type=Path)
    apply.add_argument("--base", type=Path, help="previous installed game directory")
    apply.add_argument(
        "--chunk",
        action="append",
        help="add to core, repeat as needed. Omit to install all",
    )
    apply.add_argument("--target", help="require this target label")
    apply.add_argument("--max-bytes", type=int)
    repair = commands.add_parser(
        "repair",
        help="restore an installation into a new directory using a matching full release",
    )
    repair.add_argument("bundle", type=Path, help="matching full release")
    repair.add_argument("folder", type=Path, help="installed game with its receipt")
    repair.add_argument("out", type=Path, help="new directory for the repaired game")
    repair.add_argument(
        "--chunk", action="append", help="also install this optional group"
    )
    repair.add_argument("--target", help="require this target label")
    repair.add_argument("--max-bytes", type=int)
    for command in (apply, repair):
        command.add_argument(
            "--resume",
            action="store_true",
            help="retain interrupted work and verify staged blocks before reusing them",
        )
    check = commands.add_parser(
        "verify", help="verify installed files and optional release identity"
    )
    check.add_argument("folder", type=Path)
    check.add_argument("--release", type=Path)
    check.add_argument(
        "--base", type=Path, help="previous installation for a compact update"
    )
    inspect = commands.add_parser(
        "inspect", help="report release inventory and transfer sizes"
    )
    inspect.add_argument("bundle", type=Path)
    inspect.add_argument(
        "--base", type=Path, help="previous installation for a compact update"
    )
    args = cli.parse_args()
    try:
        if args.action == "pack":
            result = summary(
                pack(
                    args.root,
                    load(args.recipe),
                    args.out,
                    args.base,
                    args.max_bytes,
                    content_defined=args.content_defined,
                    workers=args.workers,
                    compression_level=args.compression_level,
                )
            )
        elif args.action == "compact":
            result = compact(args.patch, args.base, args.out)
        elif args.action in ("install", "repair"):
            result = install(
                args.bundle,
                args.out,
                args.base if args.action == "install" else None,
                args.chunk,
                args.max_bytes,
                args.target,
                repair_from=args.folder if args.action == "repair" else None,
                resume=args.resume,
            )
        elif args.action == "verify":
            result = verify(args.folder, args.release, base=args.base)
        else:
            result = summary(release(args.bundle, args.base))
        print(json.dumps(result, ensure_ascii=False, sort_keys=True, indent=2))
    except (ValueError, OSError, zlib.error, RecursionError) as error:
        cli.error(str(error))


if __name__ == "__main__":
    main()
