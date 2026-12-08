import unittest

from tools.check_p0_traceability import coverage_errors


class P0Coverage(unittest.TestCase):
    charter = '- **P0-A** Feedback\n- **P0-B** Performance\n'
    matrix = '| P0-A | REQ-A |\n| P0-B | REQ-B |\n'

    def test_complete(self):
        self.assertEqual(coverage_errors(self.charter, self.matrix), [])

    def test_omitted_requirement(self):
        self.assertEqual(coverage_errors(self.charter, '| P0-A | REQ-A |'), ['P0 absent : P0-B'])

    def test_duplicate_and_unknown(self):
        self.assertEqual(
            coverage_errors(self.charter, self.matrix + '| P0-C | x |\n| P0-A | x |'),
            ['P0 inconnu : P0-C', 'P0 dupliqué : P0-A'],
        )

    def test_empty_charter_never_succeeds(self):
        self.assertTrue(coverage_errors('', ''))
