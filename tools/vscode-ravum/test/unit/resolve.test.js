"use strict";

const assert = require("node:assert");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const manifest = require("../../package.json");

const NAME = process.platform === "win32" ? "ravum-lang.exe" : "ravum-lang";

function binaryIn(directory) {
  fs.mkdirSync(directory, { recursive: true });
  const binary = path.join(directory, NAME);
  fs.writeFileSync(binary, "");
  return binary;
}

test("a binary inside the opened folder is never selected", () => {
  const { resolveServerPath } = require("../../client/resolve");
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "ravum-resolve-"));
  binaryIn(path.join(root, "target", "debug"));
  binaryIn(root);
  const installed = binaryIn(path.join(root, "installed"));
  const previous = process.cwd();
  process.chdir(root);
  try {
    const env = { PATH: [".", "target/debug"].join(path.delimiter) };
    assert.strictEqual(resolveServerPath("", env), undefined);
    assert.strictEqual(resolveServerPath("target/debug/" + NAME, env), undefined);
    env.PATH += path.delimiter + path.dirname(installed);
    assert.strictEqual(resolveServerPath("", env), installed);
    assert.strictEqual(resolveServerPath(installed, {}), installed);
    assert.strictEqual(resolveServerPath("", { RAVUM_LSP_BIN: installed }), installed);
  } finally {
    process.chdir(previous);
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("the server command cannot be set by a workspace", () => {
  const properties = manifest.contributes.configuration.properties;
  for (const key of ["ravum.server.path", "ravum.server.args"]) {
    assert.strictEqual(properties[key].scope, "machine", key);
  }
});
