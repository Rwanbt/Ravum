#!/usr/bin/env python3
"""G6 diagnostics measurement: size and behaviour of `ravum-lang` diagnostics.

Usage: measure.py path/to/ravum-lang [--out results.json]
Deterministic: no network, no model. Token figures are bytes/4 ESTIMATES.
The corpus is copied to a temporary directory, so the repository is untouched.
"""
import json, os, pathlib, select, shutil, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent


class Lsp:
    def __init__(self, binary, root):
        self.p = subprocess.Popen([binary, "lsp"], stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, cwd=root)
        self.buf = b""
        self.send(id=1, method="initialize", params={"rootUri": root.as_uri()})
        self.recv(2.0)

    def send(self, **msg):
        body = json.dumps({"jsonrpc": "2.0", **msg}).encode()
        self.p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        self.p.stdin.flush()

    def recv(self, quiet=1.0):
        """All messages until the server has been silent for `quiet` seconds."""
        out = []
        while True:
            head, sep, rest = self.buf.partition(b"\r\n\r\n")
            if sep:
                n = int(head.split(b":")[1])
                if len(rest) >= n:
                    out.append(json.loads(rest[:n]))
                    self.buf = rest[n:]
                    continue
            if not select.select([self.p.stdout], [], [], quiet)[0]:
                return out
            chunk = os.read(self.p.stdout.fileno(), 65536)
            if not chunk:
                return out
            self.buf += chunk

    def open(self, path, text=None):
        self.send(method="textDocument/didOpen", params={"textDocument": {
            "uri": path.as_uri(), "languageId": "ravum", "version": 1,
            "text": path.read_text() if text is None else text}})
        return self.recv()

    def change(self, path, version, text):
        self.send(method="textDocument/didChange", params={
            "textDocument": {"uri": path.as_uri(), "version": version},
            "contentChanges": [{"text": text}]})
        return self.recv()

    def close(self):
        self.p.kill()
        self.p.wait()


def published(msgs):
    return [m["params"] for m in msgs if m.get("method") == "textDocument/publishDiagnostics"]


def run(binary, cwd, *args):
    r = subprocess.run([binary, *args], cwd=cwd, capture_output=True, timeout=120)
    return r.returncode, r.stdout, r.stderr


def measure_case(binary, work, name):
    path = work / name
    rc, out, err = run(binary, work, "check", name)
    jrc, jout, _ = run(binary, work, "check", name, "--json")
    _, sout, _ = run(binary, work, "check", name, "--sarif")
    doc = json.loads(jout)
    diags = doc["diagnostics"]
    stable = all(run(binary, work, "check", name, "--json")[1] == jout for _ in range(4))
    target = path / "src" / "main.rv" if path.is_dir() else path
    lsp = Lsp(binary, path if path.is_dir() else work)
    pubs = published(lsp.open(target))
    lsp.close()
    lsp_diags = [d for p in pubs for d in p["diagnostics"]]
    compact = json.dumps(diags, separators=(",", ":")).encode()
    return {
        "case": name, "exit": rc,
        "codes": [d["code"] for d in diags],
        "lsp_codes": [d["code"] for d in lsp_diags],
        "n_diags": len(diags),
        "text_bytes": len(out) + len(err),
        "json_bytes": len(jout),
        "json_diag_bytes": len(compact),
        "sarif_bytes": len(sout),
        "lsp_bytes": len(json.dumps(lsp_diags, separators=(",", ":")).encode()) if lsp_diags else 0,
        "json_tokens_est": len(jout) // 4,
        "deterministic_5_runs": stable,
        "cli_notes": sum(len(d["notes"]) for d in diags),
    }


def lsp_scenarios(binary, work):
    res = {}
    # A: error in a module that is not open, fixed through an edit of the open file.
    pkg = work / "pkg_module_error"
    main = pkg / "src" / "main.rv"
    lsp = Lsp(binary, pkg)
    first = published(lsp.open(main))
    fixed = "fn main() -> () effects() {\n}\n"  # no `mod util;` any more
    second = published(lsp.change(main, 2, fixed))
    res["A_closed_file_diagnostics_cleared"] = {
        "first": [(p["uri"].split("/")[-1], len(p["diagnostics"])) for p in first],
        "after_fix": [(p["uri"].split("/")[-1], len(p["diagnostics"])) for p in second],
    }
    lsp.close()
    # A2: the module is fixed on disk (as an agent does), then the watcher notifies.
    util = pkg / "src" / "util.rv"
    broken = util.read_text()
    lsp = Lsp(binary, pkg)
    lsp.open(main)
    util.write_text("pub fn one() -> i64 effects() {\n    return 1;\n}\n")
    lsp.send(method="workspace/didChangeWatchedFiles",
             params={"changes": [{"uri": util.as_uri(), "type": 2}]})
    second = published(lsp.recv())
    rc = run(binary, pkg, "check", ".")[0]
    res["A2_fixed_on_disk"] = {
        "cli_exit_after_fix": rc,
        "publishes_after_fix": [(p["uri"].split("/")[-1], len(p["diagnostics"])) for p in second],
    }
    util.write_text(broken)
    lsp.close()
    # C: secondary locations (`first declared here`, `moved here`) in each format.
    path = work / "06_use_after_move.rv"
    cli = json.loads(run(binary, work, "check", path.name, "--json")[1])["diagnostics"][0]
    sarif = json.loads(run(binary, work, "check", path.name, "--sarif")[1])["runs"][0]["results"][0]
    lsp = Lsp(binary, work)
    ldiag = published(lsp.open(path))[0]["diagnostics"][0]
    lsp.close()
    res["C_secondary_location"] = {
        "cli_json_notes": cli["notes"], "cli_json_labels": cli["labels"],
        "lsp_message": ldiag["message"], "lsp_relatedInformation": ldiag.get("relatedInformation"),
        "sarif_keys": sorted(sarif),
    }
    # B: an edit that keeps the same diagnostics; is anything published for version 2?
    path = work / "05_type_mismatch.rv"
    lsp = Lsp(binary, work)
    first = published(lsp.open(path))
    again = published(lsp.change(path, 2, path.read_text() + "// comment\n"))
    res["B_unchanged_set_after_edit"] = {
        "publishes_v1": len(first), "publishes_v2": len(again),
        "publish_has_version_field": any("version" in p for p in first),
    }
    lsp.close()
    return res


def main():
    binary = str(pathlib.Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp).resolve() / "corpus"
        shutil.copytree(HERE, work)
        names = sorted(p.name for p in work.iterdir()
                       if p.suffix == ".rv" or (p / "ravum.toml").is_file())
        cases = [measure_case(binary, work, n) for n in names]
        scen = lsp_scenarios(binary, work)
        messages = {}
        for n in names:
            doc = json.loads(run(binary, work, "check", n, "--json")[1])
            messages[n] = ["%s %d:%d %s" % (d["code"], d["line"], d["column"], d["message"])
                           for d in doc["diagnostics"]]
        ok = {}
        for name in ("calculator", "dsp-gain-iir"):
            src = HERE.parents[2] / "examples" / name
            if src.is_dir():
                shutil.copytree(src, work / name, ignore=shutil.ignore_patterns(".ravum"))
                out = run(binary, work, "check", name, "--json")[1]
                doc = json.loads(out)
                ok[name] = {"status": doc["status"], "json_bytes": len(out),
                            "summary_bytes": len(json.dumps(doc["summary"], separators=(",", ":"))),
                            "text_bytes": sum(map(len, run(binary, work, "check", name)[1:]))}
    faults = json.loads((HERE / "faults.json").read_text())
    for c in cases:
        c["seeded_faults"] = len(faults[c["case"]])
    totals = {k: sum(c[k] for c in cases) for k in
              ("n_diags", "seeded_faults", "text_bytes", "json_bytes", "json_diag_bytes",
               "sarif_bytes", "lsp_bytes", "json_tokens_est")}
    result = {"cases": cases, "totals": totals, "lsp_scenarios": scen,
              "messages": messages, "success_checks": ok}
    text = json.dumps(result, indent=1) + "\n"
    if "--out" in sys.argv:
        pathlib.Path(sys.argv[sys.argv.index("--out") + 1]).write_text(text)
    print(text)


if __name__ == "__main__":
    main()