"use strict";

const k150 = require("./k150");

const sections = [
  {
    label: "Proyecto",
    icon: "folder",
    actions: [
    { label: "Inicio de PyxPic", command: "pyxpic.welcome", icon: "home" },
    { label: "Crear proyecto", command: "pyxpic.newProject", icon: "new-file" },
    { label: "Nuevo proyecto (asistente tipo MPLAB)…", command: "pyxpic.mcc.newProject", icon: "new-folder" },
    { label: "Importar proyecto de MPLAB X…", command: "pyxpic.mcc.importMplab", icon: "folder-library" },
    { label: "Code Configurator (tipo MCC)", command: "pyxpic.mcc.open", icon: "circuit-board" },
    { label: "Abrir proyecto…", command: "pyxpic.openProject", icon: "folder-opened" },
    { label: "Establecer archivo principal…", command: "pyxpic.setMain", icon: "file-code" },
    { label: "Abrir archivo…", command: "pyxpic.openFile", icon: "file" },
    { label: "Abrir ejemplo", command: "pyxpic.examples", icon: "book" },
    ],
  },
  {
    label: "Construir",
    icon: "tools",
    actions: [
    { label: "Verificar código", command: "pyxpic.check", icon: "check" },
    { label: "Compilar a HEX", command: "pyxpic.build", icon: "tools" },
    { label: "Compilar y grabar", command: "pyxpic.buildAndFlash", icon: "zap" },
    { label: "Limpiar compilación", command: "pyxpic.clean", icon: "trash" },
    { label: "Perfil de destino", command: "pyxpic.selectTarget", icon: "target" },
    { label: "Configurar PIC…", command: "pyxpic.retarget", icon: "arrow-swap" },
    { label: "Revisar proyecto", command: "pyxpic.projectCheck", icon: "checklist" },
    { label: "Estado y ayuda", command: "pyxpic.status", icon: "info" },
    ],
  },
  {
    label: "Grabador K150",
    icon: "circuit-board",
    actions: k150.actions,
  },
  {
    label: "Entorno",
    icon: "settings-gear",
    actions: [
    { label: "Seleccionar compilador", command: "pyxpic.selectCompiler", icon: "file-binary" },
    { label: "Seleccionar Device Packs", command: "pyxpic.selectDevices", icon: "folder-opened" },
    { label: "Generar Device Pack desde un DFP…", command: "pyxpic.generateDevicePack", icon: "add" },
    { label: "Editar Device Pack…", command: "pyxpic.editDevicePack", icon: "json" },
    { label: "Descargar DFP de Microchip", command: "pyxpic.downloadDfp", icon: "cloud-download" },
    { label: "Device Family Packs (.atpack)…", command: "pyxpic.mcc.packs", icon: "package" },
    { label: "Seleccionar PIC-AS (opcional)", command: "pyxpic.selectPicAs", icon: "file-code" },
    { label: "Configurar PyxPic", command: "pyxpic.settings", icon: "settings-gear" },
    ],
  },
];

let k150Info = "";

function item(vscode, action) {
  const isSection = Object.hasOwn(action, "actions");
  const state = isSection && action.label === "Construir" ? vscode.TreeItemCollapsibleState.Expanded : isSection ? vscode.TreeItemCollapsibleState.Collapsed : vscode.TreeItemCollapsibleState.None;
  const treeItem = new vscode.TreeItem(action.label, state);
  treeItem.iconPath = new vscode.ThemeIcon(action.icon);
  if (isSection && action.label === "Grabador K150" && k150Info) {
    treeItem.description = k150Info;
    treeItem.tooltip = `Puerto/PIC del grabador K150: ${k150Info}`;
  }
  if (!isSection) treeItem.command = { command: action.command, title: action.label };
  return treeItem;
}

function provider(vscode, changed) {
  return {
    onDidChangeTreeData: changed && changed.event,
    getTreeItem: (action) => item(vscode, action),
    getChildren: (action) => action ? action.actions : sections,
  };
}

/** Registra la vista; devuelve `setK150Info(texto)`, que escribe junto al título «Grabador K150» el puerto y el PIC (`COM8/16F887`). */
function register(vscode, context) {
  const changed = vscode.EventEmitter ? new vscode.EventEmitter() : undefined;
  context.subscriptions.push(vscode.window.registerTreeDataProvider("pyxpic.actions", provider(vscode, changed)));
  if (changed) context.subscriptions.push(changed);
  return {
    setK150Info(text) {
      if (text === k150Info) return;
      k150Info = text;
      if (changed) changed.fire();
    },
  };
}

module.exports = { register, sections };
