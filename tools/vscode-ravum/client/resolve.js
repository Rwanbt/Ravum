// Which language server binary to run. Pure Node, so it is testable without
// VS Code.
//
// The opened folder is untrusted: nothing is ever taken from it. A developer who
// wants a build from a checkout names it explicitly (`ravum.server.path`, a
// machine-scoped setting, or `RAVUM_LSP_BIN`).
"use strict";

const fs = require("fs");
const path = require("path");

function isFile(candidate) {
  try {
    return fs.statSync(candidate).isFile();
  } catch {
    return false;
  }
}

/** First `ravum-lang` in an absolute `PATH` entry. */
function findOnPath(env, platform) {
  const name = platform === "win32" ? "ravum-lang.exe" : "ravum-lang";
  const entries = (env.PATH || env.Path || "").split(path.delimiter);
  return entries
    .filter((entry) => path.isAbsolute(entry))
    .map((entry) => path.join(entry, name))
    .find(isFile);
}

/**
 * Resolution order: setting, env var, `PATH`. Always an absolute path or
 * `undefined`: a relative name would be searched in the opened folder.
 */
function resolveServerPath(configured, env = process.env, platform = process.platform) {
  const chosen = configured || env.RAVUM_LSP_BIN;
  if (chosen) {
    return path.isAbsolute(chosen) ? chosen : undefined;
  }
  return findOnPath(env, platform);
}

module.exports = { resolveServerPath };
