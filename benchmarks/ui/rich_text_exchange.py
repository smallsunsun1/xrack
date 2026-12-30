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

    tables = []

    def visit(parent: Any, depth: int) -> None:
        for child in parent.childFrames():
            if isinstance(child, QTextTable):
                cells = []
                for row in range(child.rows()):
                    for column in range(child.columns()):
                        c = child.cellAt(row, column)
                        if c.row() == row and c.column() == column:
                            cells.append([row, column, c.rowSpan(), c.columnSpan()])
                tables.append([depth, child.rows(), child.columns(), cells])
            visit(child, depth + 1)

    visit(document.rootFrame(), 0)
    blocks = []
    links = []
    pictures = []
    formats = []
    block = document.begin()

    def color(brush: Any) -> int | None:
        return None if brush.style().name == "NoBrush" else brush.color().rgba()

    while block.isValid():
        fmt = block.blockFormat()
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
                blocks.append([fmt.headingLevel(), fmt.alignment().value & 15, marker])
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
                    ]
                )
            iterator += 1
        block = block.next()
    return {
        "tables": tables,
        "links": links,
        "pictures": pictures,
        "blocks": blocks,
        "formats": formats,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--xrack", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--check", action="store_true")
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
        compare = case["attributes"]
        differences = [
            name for name, value in compare.items() if attributes.get(name) != value
        ]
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
                "returned": returned,
                "attributes": attributes,
                "different": differences,
                "qt_self_text": own_text,
                "qt_self_different": self_differences,
            }
        )
    clipboard.clear()
    summary = {}
    for check in ("read", "same_text", "from_qt", "to_qt", "roundtrip"):
        failures = [row["id"] for row in rows if not row[check]]
        summary[check] = {"passed": len(rows) - len(failures), "failed": failures}
        print(check, len(rows) - len(failures), "/", len(rows), ", ".join(failures))
    for field in ["tables", "links", "pictures", "blocks", "formats"]:
        other = [row["id"] for row in rows if field in row["different"]]
        own = [row["id"] for row in rows if field in row["qt_self_different"]]
        print(
            f"{field}: {len(other)} differences, {len(own)} on Qt's own clipboard path"
        )
    write_json(
        folder / "comparison.json", {"qt": qVersion(), "summary": summary, "rows": rows}
    )
    if args.check and any(v["failed"] for v in summary.values()):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
