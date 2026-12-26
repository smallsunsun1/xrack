"""Offline checks for mutation accounting and safe source selection."""

import tempfile
from pathlib import Path
import unittest

import game_mutations as mutations


class MutationTests(unittest.TestCase):
    def test_production_sites_are_current_and_unique(self):
        # Keep even PR runs without a nightly build sensitive to renamed sites.
        for name, case in mutations.CASES.items():
            with self.subTest(name=name):
                original = mutations.ROOT / mutations.PACKAGE / "src" / case.source
                source = original.read_text(encoding="utf-8")
                with tempfile.TemporaryDirectory() as tmp:
                    copy = Path(tmp) / original.name
                    copy.write_text(source, encoding="utf-8")
                    mutations.mutate(copy, case)
                    self.assertNotEqual(source, copy.read_text(encoding="utf-8"))
                    for bad in ("no matching statement", source + source):
                        copy.write_text(bad, encoding="utf-8")
                        with self.assertRaises(ValueError):
                            mutations.mutate(copy, case)
                        self.assertEqual(copy.read_text(encoding="utf-8"), bad)
                self.assertEqual(original.read_text(encoding="utf-8"), source)

    def test_deterministic_witness_requires_its_own_assertion(self):
        case = mutations.CASES["cast-mana"]
        name = case.witness
        failed = f"test {name} ... FAILED\nthread '{name}' panicked at gameplay.rs:2:1:\nassertion failed: balance"

        def score(log):
            return mutations.classify(3, ["FAILED"], log, {name}, case)

        self.assertEqual(score(failed), "killed")
        self.assertEqual(score(failed.replace(f"'{name}'", "'other'")), "invalid")
        self.assertEqual(
            score(failed.replace("assertion failed", "index out of bounds")), "invalid"
        )
        self.assertEqual(score(failed + f"\ntest {name} ... FAILED"), "invalid")

    def test_distinguishes_kills_survivors_and_build_errors(self):
        case = mutations.CASES["clock-boundary"]
        witnesses = {case.witness, "other"}
        good = f"test {case.witness} ... ok\ntest other ... ok\n"
        failed = (
            good.replace("... ok", "... FAILED", 1)
            + f"thread '{case.witness}' (42) panicked at time.rs:1:1:\nseed=0"
        )
        classify = lambda rc, status, text: mutations.classify(
            rc, status, text, witnesses, case
        )
        self.assertEqual(
            mutations.classify(0, ["PASSED"], good, witnesses, None), "baseline"
        )
        self.assertEqual(classify(3, ["FAILED"], failed), "killed")
        self.assertEqual(classify(0, ["PASSED"], good), "survived")
        for rc, status, text in [
            (0, ["PASSED"], "running 0 tests"),
            (1, [], "error: could not compile"),
            (3, ["TIMEOUT"], failed),
            (3, ["FAILED", "PASSED"], failed),
            (3, ["FAILED"], failed.replace("seed=", "")),
            (3, ["FAILED"], failed.replace("panicked at", "")),
            (3, ["FAILED"], failed.replace(case.witness, "different")),
        ]:
            with self.subTest(rc=rc, status=status, text=text):
                self.assertEqual(classify(rc, status, text), "invalid")
