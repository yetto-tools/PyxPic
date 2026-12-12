"use strict";

// Vista «Proyecto MPLAB X» de la barra lateral: las carpetas lógicas de nbproject/configurations.xml (Header Files,
// Source Files, Important Files…) como las muestra MPLAB X, con las rutas reales de cada archivo. Solo aparece si la
// carpeta abierta es un proyecto de MPLAB X (tiene nbproject/configurations.xml).

const fs = require("node:fs");
const path = require("node:path");
const P = require("./mcc/project");

const XML = ["nbproject", "configurations.xml"];

/** El árbol de nodos `{ kind, label, rel?, children }` de un proyecto leído con `parseMplabX`; `exists(rel)` marca los archivos que faltan. */
function buildTree(info, name, exists = () => true, imported = true) {
  const folder = (f) => ({
    kind: "folder",
    label: f.label,
    // como en MPLAB X: subcarpetas primero y los archivos por nombre
    children: [
      ...f.folders.map(folder),
      ...f.items.map((rel) => ({ kind: "file", label: path.posix.basename(rel), rel, missing: !exists(rel) })).sort((a, b) => a.label.localeCompare(b.label, "en", { sensitivity: "base" })),
    ],
  });
  const description = [info.device, info.toolchain ? `${info.toolchain}${info.toolchainVersion ? ` ${info.toolchainVersion}` : ""}` : ""].filter(Boolean).join(" · ");
  const importAction = { kind: "action", label: "Importar a PyxPic", command: "pyxpic.mcc.importMplab", children: [] };
  return { kind: "project", label: name, description, children: [...(imported ? [] : [importAction]), ...(info.folders || []).map(folder)] };
}

/** La carpeta del espacio de trabajo que es un proyecto de MPLAB X, o undefined. */
function findProject(folders) {
  return (folders || []).map((f) => f.uri.fsPath).find((dir) => fs.existsSync(path.join(dir, ...XML)));
}

function register(vscode, context) {
  const changed = vscode.EventEmitter ? new vscode.EventEmitter() : undefined;
  let dir;
  let tree;

  const load = () => {
    dir = findProject(vscode.workspace.workspaceFolders);
    tree = undefined;
    if (dir) {
      try {
        const info = P.parseMplabX(fs.readFileSync(path.join(dir, ...XML), "utf8"));
        tree = buildTree(info, path.basename(dir), (rel) => fs.existsSync(path.join(dir, rel)), fs.existsSync(path.join(dir, "pyxpic.toml")));
      } catch {
        tree = undefined;
      }
    }
    void vscode.commands.executeCommand("setContext", "pyxpic.mplabProject", Boolean(tree));
  };
  const refresh = () => {
    load();
    changed?.fire();
  };

  const icon = (node) => {
    if (node.kind === "project") return "chip";
    if (node.kind === "action") return "cloud-download";
    if (node.kind === "folder") return "folder";
    return /^makefile$/i.test(node.label) ? "gear" : /\.(c|h|s|asm|as)$/i.test(node.label) ? "file-code" : "file";
  };
  const provider = {
    onDidChangeTreeData: changed && changed.event,
    getChildren: (node) => (node ? node.children : tree ? [tree] : []),
    getTreeItem(node) {
      const hasChildren = node.children?.length > 0;
      const state = vscode.TreeItemCollapsibleState;
      const item = new vscode.TreeItem(node.label, node.kind === "project" ? state.Expanded : hasChildren ? state.Collapsed : state.None);
      item.iconPath = new vscode.ThemeIcon(icon(node));
      if (node.description) item.description = node.description;
      if (node.kind === "action") {
        item.command = { command: node.command, title: node.label, arguments: [vscode.Uri.file(dir)] };
        item.tooltip = "Agrega pyxpic.toml a esta carpeta: compilar, verificar y grabar con PyxPic. No mueve ni borra nada.";
      }
      if (node.kind === "file") {
        const file = path.join(dir, node.rel);
        item.tooltip = node.missing ? `${node.rel} (no existe en la carpeta)` : node.rel;
        if (node.rel !== node.label) item.description = path.posix.dirname(node.rel);
        if (node.missing) item.description = "falta";
        else item.command = { command: "vscode.open", title: "Abrir", arguments: [vscode.Uri.file(file)] };
      }
      return item;
    },
  };

  context.subscriptions.push(vscode.window.registerTreeDataProvider("pyxpic.project", provider));
  if (changed) context.subscriptions.push(changed);
  context.subscriptions.push(vscode.commands.registerCommand("pyxpic.mplabProject.refresh", refresh));
  vscode.workspace.onDidChangeWorkspaceFolders?.(refresh, null, context.subscriptions);
  const watcher = vscode.workspace.createFileSystemWatcher?.("**/{nbproject/configurations.xml,pyxpic.toml}");
  if (watcher) {
    watcher.onDidChange(refresh);
    watcher.onDidCreate(refresh);
    watcher.onDidDelete(refresh);
    context.subscriptions.push(watcher);
  }
  load();
  return { refresh };
}

module.exports = { register, buildTree, findProject };
