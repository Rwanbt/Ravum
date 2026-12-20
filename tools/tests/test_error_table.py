import json
import pathlib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent))

import gen_error_table  # noqa: E402


class ErrorTableTest(unittest.TestCase):
    def test_committed_table_is_up_to_date(self):
        committed = (gen_error_table.REPO / gen_error_table.TABLE_REL).read_text(encoding="utf-8")
        self.assertEqual(committed, gen_error_table.render(),
                         "skills/ravum/references/errors.md est périmé : "
                         "lancez `python tools/gen_error_table.py`")

    def test_every_curated_code_is_registered(self):
        codes = gen_error_table.registry(gen_error_table.REPO)
        fixes = json.loads((gen_error_table.REPO / gen_error_table.FIXES_REL).read_text(encoding="utf-8"))
        for entry in fixes["entries"]:
            self.assertIn(entry["code"], codes)

    def test_registry_parse_is_not_empty(self):
        codes = gen_error_table.registry(gen_error_table.REPO)
        self.assertGreater(len(codes), 100)
        self.assertIn("E-OWN-USE-AFTER-MOVE", codes)


if __name__ == "__main__":
    unittest.main()