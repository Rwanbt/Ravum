"""Run from benchmarks/devloop: python3 -B -m unittest test_verified_reuse."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import shutil
import tempfile
import threading
import unittest
from unittest.mock import patch

import verified_reuse as v


OUTPUT = (b"ok", b"", b"rust", b'{"built_at_unix_ms":1}', b"bin", b"verdict")


class TestShadow(unittest.TestCase):
    def setUp(self):
        self.session = v.Shadow()
        self.session.request("k", lambda: OUTPUT)

    def test_exact_still_rebuilds(self):
        calls = []
        match, refused, *_ = self.session.request("k", lambda: calls.append(1) or OUTPUT)
        self.assertTrue(match)
        self.assertFalse(refused)
        self.assertEqual(calls, [1])

    def test_changes_refused(self):
        for i in range(len(OUTPUT)):
            with self.subTest(index=i):
                self.session.request("k", lambda: OUTPUT)
                changed = list(OUTPUT)
                changed[i] = b'{"built_at_unix_ms":2}' if i == 3 else b"different"
                _, refused, *_ = self.session.request("k", lambda: tuple(changed))
                self.assertTrue(refused)
                self.assertIsNone(self.session.entry)

    def test_tool_drift_between_requests(self):
        with patch.object(v, "tools", side_effect=["image1", "image2"]), \
                patch.object(v, "build", return_value=OUTPUT) as oracle:
            result = v.worker("hello", "shadow", Path("/unused"), v.CLOCK())
        self.assertEqual(oracle.call_count, 2)
        self.assertFalse(result["rows"][1]["match"])

    def test_corruption(self):
        key, blobs, digests = self.session.entry
        self.session.entry = key, (*blobs[:4], b"bad", blobs[5]), digests
        with self.assertRaisesRegex(ValueError, "corruption"):
            self.session.request("k", lambda: self.fail("corruption ignored"))
        self.assertIsNone(self.session.entry)

    def test_interruption(self):
        def abort():
            raise KeyboardInterrupt

        with self.assertRaises(KeyboardInterrupt):
            self.session.request("k", abort)
        self.assertIsNone(self.session.entry)
        self.assertFalse(self.session.request("k", lambda: OUTPUT)[0])

    def test_concurrent_publication(self):
        entered, release, queued = threading.Event(), threading.Event(), threading.Event()

        def slow():
            entered.set()
            self.assertTrue(release.wait(5))
            return OUTPUT

        def second():
            queued.set()
            return self.session.request("other", lambda: OUTPUT)

        with ThreadPoolExecutor(2) as pool:
            a = pool.submit(self.session.request, "other", slow)
            self.assertTrue(entered.wait(5))
            b = pool.submit(second)
            try:
                self.assertTrue(queued.wait(5))
                self.assertFalse(b.done())
            finally:
                release.set()
            self.assertFalse(a.result()[0])
            self.assertTrue(b.result()[0])

    def test_inputs(self):
        for name in v.PINS:
            source = v.ROOT / "examples" / name
            for rel in (*v.FILES, "extra", ".ravum", "link"):
                with self.subTest(name=name, rel=rel), tempfile.TemporaryDirectory() as tmp:
                    pkg = shutil.copytree(source, Path(tmp) / name)
                    v.snapshot(pkg, name)
                    if rel == "link":
                        (pkg / "ravum.lock").unlink()
                        (pkg / "ravum.lock").symlink_to(source / "ravum.lock")
                    else:
                        (pkg / rel).write_bytes(b"changed")
                    with self.assertRaises(ValueError):
                        v.snapshot(pkg, name)
