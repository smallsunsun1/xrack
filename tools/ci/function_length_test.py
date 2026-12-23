"""Regression tests for the source length check."""

from contextlib import redirect_stderr
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from function_length import Function, audit, functions


class FunctionLengthTest(unittest.TestCase):
    def test_inclusive_limit(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            path = Path("control.rs")
            for lines in (999, 1000, 1001):
                with self.subTest(lines=lines):
                    source = "// before\nfn control(\n) {\n" + "\n" * (lines - 3) + "}"
                    (root / path).write_text(source, encoding="utf-8")
                    errors = io.StringIO()
                    with (
                        patch("function_length.source_paths", return_value=[path]),
                        redirect_stderr(errors),
                    ):
                        self.assertEqual(audit(root), int(lines > 1000))
                    if lines > 1000:
                        self.assertIn(
                            "control.rs:2: control spans 1001 lines", errors.getvalue()
                        )
                    else:
                        self.assertEqual(errors.getvalue(), "")

    def test_rust_nested_and_conditional(self) -> None:
        source = b"""#[cfg(windows)]
impl Example {
    fn outer() {
        // } fn ignored() {
        let _ = r#"{"#;
        fn nested() {}
        quote! { fn generated() {} }
    }
}
"""
        self.assertEqual(
            list(functions("rust", source)),
            [Function("outer", 3, 8), Function("nested", 6, 6)],
        )

    def test_other_sources(self) -> None:
        for language, source, expected in [
            ("cpp", b"int parse() {\r\n  return 1;\r\n}", Function("parse", 1, 3)),
            ("javascript", b"const load = async () => {\n};", Function("load", 1, 2)),
            ("python", b"@hook\nasync def run():\n    pass", Function("run", 2, 3)),
        ]:
            with self.subTest(language=language):
                self.assertEqual(list(functions(language, source)), [expected])

    def test_untracked_and_deleted_files(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "new file.rs").write_bytes(b"fn new() {\n" + b"\n" * 999 + b"}")
            with patch(
                "subprocess.check_output", return_value=b"old.rs\0new file.rs\0"
            ) as git:
                self.assertEqual(audit(root), 1)
                self.assertIn("--others", git.call_args.args[0])


if __name__ == "__main__":
    unittest.main()
