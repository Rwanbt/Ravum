from copy import deepcopy
from pathlib import Path
import tempfile
import unittest

from delta import compare
from measure import capture


class DeltaTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cli = Path("target/debug/ravum-lang").resolve()
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / "test/src").mkdir(parents=True)
            cls.clean, cls.one, cls.two = [
                capture(cli, folder, "test", "fn main() { " + body + " }")
                for body in ("", "missing();", "missing(); missing();")
            ]

            def check(source):
                return capture(cli, folder, "test", source)

            def conflicts(n):
                return ("fn h(a: &i32, b: &mut i32) {}\nfn main() {\n let mut x = 1;\n"
                        + " h(&x, &mut x);\n" * n + "}\n")

            cls.mixed = check("use std::io;\nfn main() { missing(); }")
            cls.capped = check(conflicts(60))
            cls.fifty = check(conflicts(50))
            cls.shifted = check("\n" + conflicts(50))
            cls.typed = check("fn main() { let x: i32 = true; }")
            cls.syntax = check("fn main() { let x: i32 = ")
            cls.lexical = check('fn main() { let x: i32 = "')

    def test_cli_limit(self):
        self.assertIn("E-OWN-LIMIT", [d["code"] for d in self.capped["diagnostics"]])
        for pair in ((self.capped, self.clean), (self.clean, self.capped)):
            with self.assertRaises(ValueError):
                compare(*pair)

    def test_shifted_note_positions(self):
        view = compare(self.fifty, self.shifted)
        ids = list(range(50))
        self.assertEqual(view["ambiguous"], [[ids, ids]])
        self.assertEqual(view["not_observed"], [])
        self.assertEqual(view["new"], [])
        items = self.shifted["diagnostics"]
        self.assertNotEqual(items[0]["notes"], self.fifty["diagnostics"][0]["notes"])
        self.assertEqual(view["details"], [[i, d["message"], d["notes"]]
                                           for i, d in enumerate(items)])

    def test_earlier_failures(self):
        for phase, after in (("lex", self.lexical), ("parse", self.syntax)):
            view = compare(self.typed, after)
            self.assertNotIn("resolved", view)
            self.assertIn("types", view["possible_masking"][phase])
            self.assertTrue(view["not_observed"])
        self.assertEqual(compare(self.typed, self.clean)["possible_masking"], {})

    def test_current_and_details(self):
        view = compare(self.clean, self.mixed)
        items = self.mixed["diagnostics"]
        self.assertEqual(len(items), 2)
        self.assertEqual(view["current"], [
            [d["code"], d["severity"], d["file"], d["line"], d["column"]] for d in items])
        self.assertEqual(view["details"], [[i, d["message"], d["notes"]]
                                           for i, d in enumerate(items)])

    def test_reject_one_inconsistency_at_a_time(self):
        for field, value in (("errors", 2), ("warnings", 1), ("files", 2)):
            bad = deepcopy(self.one)
            bad["summary"][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                compare(bad, bad)
        with self.assertRaises(ValueError):
            compare(self.one, self.one | {"status": "success"})
        for change in ([{"code": code} for code in (
                "E-LIMIT-FILES", "E-LIMIT-FILE-SIZE", "E-PARSE-DEPTH",
                "E-PARSE-TOO-LARGE", "E-TYP-DEPTH", "E-TYP-SIZE", "E-OWN-LIMIT",
                "E-MOD-PATH-ESCAPE", "E-TYP-NONEXHAUSTIVE", "E-RT-STACK")]
                + [{"labels": [{}]}, {"notes": ["3 more notes not shown"]},
                   {"message": "a... (100 more characters) ...b"},
                   {"notes": ["a... (100 more characters) ...b"]}]):
            bad = deepcopy(self.one)
            bad["diagnostics"][0].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                compare(bad, bad)

    def test_round_trip(self):
        self.assertEqual(compare(self.clean, self.one)["new"], [0])
        self.assertEqual(compare(self.one, self.clean)["not_observed"], [0])
        view = compare(self.one, self.one)
        self.assertEqual(view["persistent"], [[0, 0]])
        self.assertEqual((view["status"], len(view["current"])), ("failure", 1))

    def test_duplicates_even_with_an_exact_match(self):
        for old, new in ((self.two, self.one), (self.one, self.two), (self.two, self.two)):
            view = compare(old, new)
            self.assertEqual(view["ambiguous"], [[list(range(old["summary"]["errors"])),
                                                  list(range(new["summary"]["errors"]))]])
            self.assertEqual(len(view["details"]), new["summary"]["errors"])
            self.assertFalse(view["not_observed"] or view["persistent"])

    def test_package_paths_and_reordering(self):
        old = deepcopy(self.two)
        old["target"] = {"kind": "package", "path": "test"}
        old["lockfile_stale"] = False
        old["summary"].update(files=2, crate="bin", lockfile="current")
        for item, path in zip(old["diagnostics"], ("a/main.rv", "b/main.rv")):
            item["file"] = item["primary"]["file"] = path
        changed = deepcopy(old)
        changed["summary"]["files"] = 3
        with self.assertRaises(ValueError):
            compare(old, changed)
        undercount = deepcopy(old)
        undercount["summary"]["files"] = 1
        with self.assertRaises(ValueError):
            compare(undercount, undercount)
        new = deepcopy(old)
        new["diagnostics"].reverse()
        item = new["diagnostics"][0]
        item["line"] = item["end_line"] = 2
        item["primary"].update(start_line=2, end_line=2)
        for key in ("start_byte", "end_byte", "start_utf16", "end_utf16"):
            item["primary"][key] += 1
        view = compare(old, new)
        self.assertEqual(view["persistent"], [[0, 1]])
        self.assertEqual(view["moved"], [[1, 0]])

    def test_changed_notes_are_visible(self):
        new = deepcopy(self.one)
        new["diagnostics"][0]["notes"].append("extra")
        view = compare(self.one, new)
        self.assertEqual((view["new"], view["not_observed"]), ([0], [0]))

    def test_reject_incomplete_or_incompatible(self):
        for change in ({"schema_version": True}, {"tool_version": "other"},
                       {"target": {"kind": "file", "path": "other.rv"}},
                       {"diagnostics": []}, {"diagnostics": None}, {"success": True},
                       {"exit_code": 2}, {"lockfile_stale": True}, {"summary": {}},
                       {"profile": "other"}, {"dependencies_digest": "other"}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                compare(self.one, self.one | change)
        for change in ({"primary": {}}, {"code": "E-PARSE-TOO-LARGE"},
                       {"file": "other.rv"}, {"notes": None}):
            bad = deepcopy(self.one)
            bad["diagnostics"][0].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                compare(bad, self.one)


if __name__ == "__main__":
    unittest.main()
