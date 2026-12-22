#!/usr/bin/env python3
"""Generate checked-in scalar codecs. The wheel and SDK remain standalone."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "bindings/host/types.json"
BEGIN = "Begin generated host types from bindings/host/types.json"
END = "End generated host types"


def generated(rows: list[dict[str, Any]]) -> dict[str, str]:
    def table(target: str, symbol: str) -> str:
        items = [
            f'    "{item["name"]}": "{item[target]}",'
            for item in rows
            if item[target] is not None
        ]
        return symbol + " = {\n" + "\n".join(items) + "\n}"

    rust = "\n".join(
        f"        Type::{item['variant']} => quote!({item['rust']})," for item in rows
    )
    columns = ("name", "variant", "swift", "kotlin")
    mobile = "\n".join(
        "    (" + ", ".join(json.dumps(item[k]) for k in columns) + "),"
        for item in rows
    )
    mobile = f"const SCALARS: [(&str, &str, &str, &str); {len(rows)}] = [\n{mobile}\n];"
    mobile = subprocess.check_output(
        ["rustfmt", "--edition", "2024", "--emit", "stdout"], text=True, input=mobile
    ).rstrip()
    web = "\n".join(
        f'            "{item["name"]}" => "{item["typescript"]}",' for item in rows
    )
    cpp = table("cpp", "SCALARS")
    lists = [item["name"] for item in rows if item["model"] and item["cpp"]]
    cpp += "\nMODEL_ELEMENTS = {" + ", ".join(map(json.dumps, lists)) + "}"
    return {
        "crates/xrack-codegen/src/types.rs": rust,
        "crates/xrack-codegen/src/web/mod.rs": web,
        "crates/xrack-compiler/src/mobile_bindings.rs": mobile,
        "bindings/cpp/generate.py": cpp,
        "bindings/python/xrack/stubgen.py": table("python", "SCALARS"),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()
    rows = json.loads(SOURCE.read_text(encoding="utf-8"))
    for field in ("name", "variant"):
        if len({item[field] for item in rows}) != len(rows):
            raise ValueError(f"duplicated host {field}")
    stale = []
    for name, fragment in generated(rows).items():
        path = ROOT / name
        original = path.read_text(encoding="utf-8")
        prefix = "# " if name.endswith(".py") else "// "
        if name.endswith("types.rs"):
            prefix = "        " + prefix
        if name.endswith("web/mod.rs"):
            prefix = "            " + prefix
        start = original.index(prefix + BEGIN) + len(prefix + BEGIN)
        stop = original.index(prefix + END, start)
        updated = original[:start] + "\n" + fragment + "\n" + original[stop:]
        if original != updated:
            if args.write:
                path.write_text(updated, encoding="utf-8")
            else:
                stale.append(name)
    if stale:
        sys.exit(
            "Run python3 tools/ci/host_types.py --write to refresh " + ", ".join(stale)
        )
    print(f"Checked {len(rows)} portable scalar mappings across six host languages")
    return 0


if __name__ == "__main__":
    sys.exit(main())
