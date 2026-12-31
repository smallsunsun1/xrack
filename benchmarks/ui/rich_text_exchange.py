"""Exchange rich text with an actual Qt Quick TextEdit using a private clipboard.

Only local, authored cases are used. An image named landscape.png is a
one-pixel test asset supplied identically to each engine. No downloads.
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import subprocess
from pathlib import Path
from typing import Any

QML = b"""import QtQuick
TextEdit {
    textFormat: TextEdit.RichText
    font.family: "Segoe UI"
    font.pixelSize: 16
    width: 800
    wrapMode: TextEdit.Wrap
    function load(md: bool, s: string) {
        text = ""
        textFormat = md ? TextEdit.MarkdownText : TextEdit.RichText
        text = s
    }
    function plain(): string { return getText(0,length) }
    function copyAll() { selectAll(); copy() }
}"""


def normalized(value: str) -> str:
    return value.translate(
        str.maketrans({c: "\n" for c in "\u2028\u2029\ufdd0\ufdd1"})
    ).replace("\u00a0", " ")


def write_json(path: Path, data: Any) -> None:
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf8")


def inspect_format(document: Any) -> dict[str, Any]:
    """Observe actual rich properties independently of the plain-text check."""
    from PySide6.QtGui import QTextTable

    def color(brush: Any) -> int | None:
        return None if brush.style().name == "NoBrush" else brush.color().rgba()

    tables = []
    borders = []
    grid_metrics = []
    flow: list[list[Any]] = []
    sides = ["top", "right", "bottom", "left"]

    def side_style(cell: Any, side: str) -> list[Any]:
        width = getattr(cell, side + "Border")()
        if not width:
            return []
        return [
            width,
            getattr(cell, side + "BorderStyle")().name,
            color(getattr(cell, side + "BorderBrush")()),
        ]

    def visit(parent: Any, depth: int) -> None:
        for child in parent.childFrames():
            frame = child.frameFormat()
            placement = frame.position().name
            breaks = frame.pageBreakPolicy().value
            if placement != "InFlow" or breaks:
                flow.append(
                    [
                        "table" if isinstance(child, QTextTable) else "image",
                        child.firstPosition(),
                        placement,
                        breaks,
                    ]
                )
            if isinstance(child, QTextTable):
                cells = []
                lines = []
                cells_geometry = []
                grid = child.format()
                for row in range(child.rows()):
                    for column in range(child.columns()):
                        c = child.cellAt(row, column)
                        if c.row() == row and c.column() == column:
                            cells.append([row, column, c.rowSpan(), c.columnSpan()])
                            fmt = c.format().toTableCellFormat()
                            lines.append([side_style(fmt, side) for side in sides])
                            cells_geometry.append(
                                [
                                    fmt.verticalAlignment().name,
                                    color(fmt.background()),
                                    [
                                        getattr(fmt, side + "Padding")()
                                        for side in sides
                                    ],
                                ]
                            )
                grid_metrics.append(
                    [
                        grid.cellPadding(),
                        0 if grid.borderCollapse() else grid.cellSpacing(),
                        [grid.width().type().name, grid.width().rawValue()],
                        [
                            [column.type().name, column.rawValue()]
                            for column in grid.columnWidthConstraints()
                        ],
                        cells_geometry,
                    ]
                )
                borders.append(
                    [
                        grid.borderCollapse(),
                        [
                            grid.border(),
                            grid.borderStyle().name,
                            color(grid.borderBrush()),
                        ]
                        if grid.border()
                        else [],
                        lines,
                    ]
                )
                tables.append([depth, child.rows(), child.columns(), cells])
            visit(child, depth + 1)

    visit(document.rootFrame(), 0)
    blocks = []
    links = []
    anchors = []
    pictures = []
    formats = []
    fonts = []
    spacing = []
    margins = []
    block = document.begin()

    while block.isValid():
        fmt = block.blockFormat()
        if fmt.nonBreakableLines() or fmt.pageBreakPolicy().value:
            flow.append(
                [
                    "block",
                    block.position(),
                    fmt.nonBreakableLines(),
                    fmt.pageBreakPolicy().value,
                ]
            )
        listing = block.textList()
        marker = None
        if listing:
            marker = [
                listing.format().style().name,
                listing.format().indent(),
                listing.itemNumber(block) + listing.format().start(),
                fmt.marker().name,
            ]
        iterator = block.begin()
        while not iterator.atEnd():
            span = iterator.fragment()
            style = span.charFormat()
            if style.isImageFormat():
                image = style.toImageFormat()
                pictures.append(
                    [image.width(), image.height(), image.verticalAlignment().name]
                )
            for char in normalized(span.text()).replace("\n", ""):
                # Compare each character independent of adjacent run splits.
                links.append(style.anchorHref())
                anchors.append(style.anchorNames())
                blocks.append([fmt.headingLevel(), fmt.alignment().value & 15, marker])
                font = style.font()
                fonts.append(
                    [
                        font.families(),
                        font.pointSizeF(),
                        font.pixelSize(),
                        font.letterSpacing(),
                        font.letterSpacingType().name,
                        font.wordSpacing(),
                    ]
                )
                spacing.append(
                    [fmt.textIndent(), fmt.lineHeight(), fmt.lineHeightType()]
                )
                margins.append(
                    [
                        fmt.topMargin(),
                        fmt.rightMargin(),
                        fmt.bottomMargin(),
                        fmt.leftMargin(),
                    ]
                )
                formats.append(
                    [
                        style.fontWeight(),
                        style.fontItalic(),
                        style.fontUnderline(),
                        style.fontStrikeOut(),
                        style.fontOverline(),
                        style.verticalAlignment().name,
                        color(style.foreground()),
                        color(style.background()),
                        style.fontCapitalization().name,
                        style.fontKerning(),
                    ]
                )
            iterator += 1
        block = block.next()
    return {
        "tables": tables,
        "borders": borders,
        "grid_metrics": grid_metrics,
        "flow": flow,
        "fonts": fonts,
        "spacing": spacing,
        "margins": margins,
        "links": links,
        "anchors": anchors,
        "pictures": pictures,
        "blocks": blocks,
        "formats": formats,
    }


def delta(expected: Any, actual: Any, path: tuple[int, ...] = ()) -> list[list[Any]]:
    """Name the exact character, cell or property, including the old and new values."""
    if expected == actual:
        return []
    if (
        isinstance(expected, list)
        and isinstance(actual, list)
        and len(expected) == len(actual)
    ):
        return [
            item
            for i, pair in enumerate(zip(expected, actual, strict=True))
            for item in delta(*pair, (*path, i))
        ]
    return [[list(path), expected, actual]]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--xrack", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument(
        "--check",
        action="store_true",
        help="Require all content and clipboard checks, including HTML and Markdown round trips.",
    )
    parser.add_argument(
        "--check-properties",
        action="store_true",
        help="Additionally reject new Qt readback differences outside the annotated values.",
    )
    args = parser.parse_args()
    binary = args.xrack.resolve(strict=True)
    folder = args.output.resolve()
    folder.mkdir(exist_ok=False, parents=True)
    os.environ["QT_QPA_PLATFORM"] = "offscreen"
    from PySide6.QtCore import QMimeData, QUrl, qVersion
    from PySide6.QtGui import QColor, QGuiApplication, QImage
    from PySide6.QtQml import QQmlComponent, QQmlEngine
    from PySide6.QtQuick import QQuickTextDocument

    app = QGuiApplication([])
    if app.platformName() != "offscreen":
        raise RuntimeError("Requires a private offscreen clipboard")
    pixel = QImage(1, 1, QImage.Format.Format_RGBA8888)
    pixel.fill(QColor(14, 119, 109))
    path = folder / "landscape.png"
    if not pixel.save(str(path)):
        raise RuntimeError("Unable to create the image fixture")
    (folder / "pixel.txt").write_bytes(base64.b64encode(path.read_bytes()))
    engine = QQmlEngine()
    component = QQmlComponent(engine)
    component.setData(QML, QUrl.fromLocalFile(str(folder / "text.qml")))
    editor = component.create()
    if editor is None:
        raise RuntimeError(component.errorString())
    handle = editor.property("textDocument")
    if not isinstance(handle, QQuickTextDocument):
        raise TypeError("Qt text document unavailable")
    clipboard = app.clipboard()
    cases = json.loads(
        Path(__file__).with_name("rich_text_cases.json").read_text(encoding="utf8")
    )
    if not cases or len({item["id"] for item in cases}) != len(cases):
        raise ValueError("Expected nonempty cases with unique identifiers")
    peer = []
    for case in cases:
        clipboard.clear()
        editor.load(case["kind"] == "md", case["markup"])
        app.processEvents()
        editor.copyAll()
        data = clipboard.mimeData()
        if not data or not data.hasHtml():
            raise RuntimeError(f"Qt supplied no HTML for {case['id']}")
        peer.append(
            {
                **case,
                "qt": editor.plain(),
                "attributes": inspect_format(handle.textDocument()),
                "plain": data.text(),
                "clipboard": data.html(),
            }
        )
    write_json(folder / "peer.json", peer)
    subprocess.run(
        [str(binary), "--exact", "rich_editor_exchange", "--nocapture"],
        check=True,
        env=dict(
            os.environ, XRACK_RICH_EXCHANGE=str(folder), RUST_MIN_STACK="33554432"
        ),
    )
    observed = json.loads((folder / "exchange.json").read_text(encoding="utf8"))
    rows = []
    for case, record in zip(peer, observed, strict=True):
        if case["id"] != record["id"]:
            raise ValueError("Case order changed")
        source = record["source"]
        pasted = record["paste"]

        def receive(text: str, html: str) -> tuple[str, dict[str, Any]]:
            editor.load(False, "")
            data = QMimeData()
            data.setText(text)
            data.setHtml(html)
            clipboard.setMimeData(data)
            editor.paste()
            app.processEvents()
            return editor.plain(), inspect_format(handle.textDocument())

        returned = None
        attributes = {}
        if source and source["html"]:
            returned, attributes = receive(source["text"], source["html"])
        own_text, own_attributes = receive(case["plain"], case["clipboard"])
        incoming_text, incoming = (
            receive(pasted["text"], pasted["html"])
            if pasted and pasted["html"]
            else (None, {})
        )
        compare = case["attributes"]
        differences = [
            name for name, value in compare.items() if attributes.get(name) != value
        ]
        changes = {
            field: delta(compare[field], attributes.get(field)) for field in differences
        }
        self_differences = [
            name for name, value in compare.items() if own_attributes.get(name) != value
        ]
        rows.append(
            {
                "id": case["id"],
                "read": source is not None,
                "same_text": source is not None
                and normalized(source["text"]) == normalized(case["qt"]),
                "from_qt": pasted is not None
                and normalized(pasted["text"]) == normalized(case["plain"]),
                "to_qt": returned is not None
                and normalized(returned) == normalized(source["text"]),
                "roundtrip": record["exact"] is True,
                "markdown_roundtrip": record["markdown_exact"] is True,
                "incoming_text": incoming_text,
                "incoming_attributes": incoming,
                "incoming_vs_source": [
                    k for k, v in compare.items() if incoming.get(k) != v
                ],
                "incoming_unmatched": [
                    k
                    for k, v in compare.items()
                    if incoming.get(k) != v and incoming.get(k) != own_attributes.get(k)
                ],
                "incoming_content": incoming_text is not None
                and normalized(incoming_text) == normalized(case["qt"]),
                "incoming_different": [
                    key
                    for key, value in own_attributes.items()
                    if incoming.get(key) != value
                ],
                "changes": changes,
                "returned": returned,
                "attributes": attributes,
                "different": differences,
                "unexpected": [
                    name
                    for name in differences
                    if name not in case.get("qt_differences", {})
                    or changes[name] != case.get("qt_changes", {}).get(name)
                ],
                "qt_self_text": own_text,
                "qt_self_attributes": own_attributes,
                "qt_self_different": self_differences,
            }
        )
    clipboard.clear()
    summary = {}
    for check in (
        "read",
        "same_text",
        "from_qt",
        "to_qt",
        "roundtrip",
        "markdown_roundtrip",
        "incoming_content",
    ):
        failures = [row["id"] for row in rows if not row[check]]
        summary[check] = {"passed": len(rows) - len(failures), "failed": failures}
        print(check, len(rows) - len(failures), "/", len(rows), ", ".join(failures))
    for field in peer[0]["attributes"]:
        other = [row["id"] for row in rows if field in row["different"]]
        own = [row["id"] for row in rows if field in row["qt_self_different"]]
        print(
            f"{field}: {len(other)} differences, {len(own)} on Qt's own clipboard path"
        )
    write_json(
        folder / "comparison.json", {"qt": qVersion(), "summary": summary, "rows": rows}
    )
    unexpected = {row["id"]: row["unexpected"] for row in rows if row["unexpected"]}
    exact = sum(not row["different"] for row in rows)
    print(f"All observed properties match in {exact} / {len(rows)} samples")
    inbound = sum(
        not row["incoming_different"] and row["incoming_text"] == row["qt_self_text"]
        for row in rows
    )
    print(
        f"Qt clipboard re-import matches Qt self-paste in {inbound} / {len(rows)} samples"
    )
    unmatched = {
        row["id"]: row["incoming_unmatched"]
        for row in rows
        if row["incoming_unmatched"]
    }
    print("Incoming properties outside both source and self-paste", unmatched)
    original = sum(not row["incoming_vs_source"] for row in rows)
    print(
        f"Qt clipboard re-import matches source properties in {original} / {len(rows)} samples"
    )
    if unexpected:
        print("New differences", json.dumps(unexpected, ensure_ascii=False))
    if (args.check or args.check_properties) and any(
        v["failed"] for v in summary.values()
    ):
        raise SystemExit(1)
    if args.check_properties and (unexpected or unmatched):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
