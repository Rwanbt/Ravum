// Ravum VS Code client.
//
// The client is deliberately thin: every language feature comes from the real
// `ravum-lang lsp` process. Nothing is re-implemented here, so what this
// extension shows in VS Code is exactly what the compiler's analysis produced.
"use strict";

const vscode = require("vscode");
const { resolveServerPath } = require("./resolve");

/** @type {import("vscode-languageclient/node").LanguageClient | undefined} */
let client;

function workspaceFolderPath() {
  const folders = vscode.workspace.workspaceFolders;
  return folders && folders.length > 0 ? folders[0].uri.fsPath : undefined;
}

function serverOptions() {
  const configured = vscode.workspace.getConfiguration("ravum.server").get("path", "");
  const binary = resolveServerPath(configured);
  if (!binary) {
    return undefined;
  }
  const args = vscode.workspace.getConfiguration("ravum.server").get("args", ["lsp"]);
  return {
    command: binary,
    args,
    options: { cwd: workspaceFolderPath() },
  };
}

function clientOptions() {
  return {
    documentSelector: [{ scheme: "file", language: "ravum" }],
    synchronize: {
      // The server re-reads `ravum.toml`; no file watcher is needed for it.
      fileEvents: [],
    },
    outputChannelName: "Ravum Language Server",
    traceOutputChannelName: "Ravum LSP Trace",
  };
}

async function activate(context) {
  const { LanguageClient, TransportKind } = require("vscode-languageclient/node");
  const server = serverOptions();
  if (!server) {
    void vscode.window.showErrorMessage(
      "Ravum: serveur de langage introuvable. Installez `ravum-lang` dans le PATH ou indiquez son chemin absolu dans `ravum.server.path` (réglage utilisateur)."
    );
    return undefined;
  }
  server.options = { ...(server.options || {}) };
  void TransportKind;

  client = new LanguageClient(
    "ravum",
    "Ravum Language Server",
    server,
    clientOptions()
  );

  try {
    await client.start();
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    void vscode.window.showErrorMessage(
      `Ravum: impossible de démarrer le serveur de langage (${server.command}). ${message}`
    );
    throw error;
  }

  context.subscriptions.push({
    dispose: () => {
      void client?.stop();
    },
  });

  // A command that surfaces what the server reports, so a user (or a test) can
  // confirm the server is alive beyond a single feature.
  context.subscriptions.push(
    vscode.commands.registerCommand("ravum.restartServer", async () => {
      if (client) {
        await client.stop();
        await client.start();
      }
    })
  );

  return { serverCommand: server.command, serverArgs: server.args };
}

async function deactivate() {
  if (client) {
    await client.stop();
    client = undefined;
  }
}

module.exports = { activate, deactivate };
