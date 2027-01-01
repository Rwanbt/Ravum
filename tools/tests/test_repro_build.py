"""Regression: the Linux measurement must describe the selected Cargo output."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


@unittest.skipUnless(sys.platform == "linux", "Linux linker contract")
class ReproBuild(unittest.TestCase):
    def test_external_target_ignores_stale_default_binary(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            scripts = root / "scripts"
            scripts.mkdir()
            script = scripts / "repro-build.sh"
            shutil.copyfile(Path(__file__).resolve().parents[2] / "scripts" / script.name, script)
            (root / "Cargo.toml").write_text(
                '[package]\nname = "ravum-lang-cli"\nversion = "0.1.0"\nedition = "2021"\n'
                '[[bin]]\nname = "ravum-lang"\npath = "main.rs"\n'
            )
            (root / "main.rs").write_text('fn main() { println!("fresh"); }\n')
            stale = root / "target/release/ravum-lang"
            stale.parent.mkdir(parents=True)
            stale.write_bytes(b"stale")
            env = dict(os.environ, CARGO_TARGET_DIR="custom output", CARGO_NET_OFFLINE="true")
            subprocess.run(["cargo", "generate-lockfile"], cwd=root, env=env, check=True)
            output = subprocess.check_output(["bash", script], cwd=root, env=env)
            report = json.loads(output)
            binary = root / "custom output/release/ravum-lang"
            self.assertEqual(Path(report["binary"]), binary)
            self.assertEqual(report["sha256"], hashlib.sha256(binary.read_bytes()).hexdigest())
            self.assertEqual(report["size_bytes"], binary.stat().st_size)
            self.assertEqual(stale.read_bytes(), b"stale")
