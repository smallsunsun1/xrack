"""Check physical source spans of first-party functions, independent of build features."""

from __future__ import annotations

import ast
from collections.abc import Iterator
from dataclasses import dataclass
from functools import cache
import os
from pathlib import Path
import subprocess
import sys

from tree_sitter import Language, Node, Parser, Query, QueryCursor
import tree_sitter_cpp
import tree_sitter_javascript
import tree_sitter_rust

MAX_LINES: int = 1_000
LANGUAGES: dict[str, str] = {
    ".rs": "rust",
    ".c": "cpp",
    ".cc": "cpp",
    ".cpp": "cpp",
    ".cxx": "cpp",
    ".h": "cpp",
    ".hpp": "cpp",
    ".hxx": "cpp",
    ".js": "javascript",
    ".mjs": "javascript",
    ".cjs": "javascript",
    ".py": "python",
}


@dataclass(frozen=True)
class Function:
    name: str
    first: int
    last: int

    @property
    def lines(self) -> int:
        return self.last - self.first + 1


@cache
def grammar(language: str) -> tuple[Parser, Query]:
    if language == "rust":
        syntax = Language(tree_sitter_rust.language())
        kinds = ["function_item"]
    elif language == "cpp":
        syntax = Language(tree_sitter_cpp.language())
        kinds = ["function_definition"]
    else:
        syntax = Language(tree_sitter_javascript.language())
        kinds = [
            "function_declaration",
            "function_expression",
            "generator_function_declaration",
            "generator_function",
            "method_definition",
            "arrow_function",
        ]
    return Parser(syntax), Query(
        syntax, "[" + " ".join(f"({kind})" for kind in kinds) + "] @fn"
    )


def function_name(node: Node) -> str:
    name = node.child_by_field_name("name")
    if name is None and (declarator := node.child_by_field_name("declarator")):
        name = declarator.child_by_field_name("declarator") or declarator
    if name is None and node.parent is not None:
        name = node.parent.child_by_field_name("name")
    return name.text.decode("utf-8", errors="replace") if name else "<anonymous>"


def functions(language: str, source: bytes) -> Iterator[Function]:
    if language == "python":
        for item in ast.walk(ast.parse(source)):
            if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef)):
                yield Function(item.name, item.lineno, item.end_lineno or item.lineno)
        return
    parser, query = grammar(language)
    tree = parser.parse(source)
    # Query the whole tree, including methods, nested functions and inactive cfg arms.
    nodes = QueryCursor(query).captures(tree.root_node).get("fn", [])
    for node in sorted(nodes, key=lambda n: n.start_byte):
        yield Function(
            function_name(node), node.start_point.row + 1, node.end_point.row + 1
        )


def source_paths(root: Path) -> Iterator[Path]:
    files = subprocess.check_output(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        cwd=root,
    )
    for filename in sorted(set(files.split(b"\0"))):
        path = Path(os.fsdecode(filename))
        if path.suffix in LANGUAGES and (root / path).is_file():
            yield path


def audit(root: Path) -> int:
    checked = 0
    failures = 0
    for path in source_paths(root):
        source = (root / path).read_bytes()
        checked += 1
        if source.count(b"\n") < MAX_LINES:
            continue
        for function in functions(LANGUAGES[path.suffix], source):
            if function.lines > MAX_LINES:
                failures += 1
                print(
                    f"{path.as_posix()}:{function.first}: {function.name} spans "
                    f"{function.lines} lines (limit {MAX_LINES}, ends at {function.last})",
                    file=sys.stderr,
                )
    if not checked:
        raise RuntimeError("No source files found in the workspace")
    print(
        f"Checked {checked} source files, {failures} functions over {MAX_LINES} lines"
    )
    return int(failures > 0)


if __name__ == "__main__":
    sys.exit(audit(Path(os.environ["BUILD_WORKSPACE_DIRECTORY"])))
