"use strict";

// Asistente de proyecto tipo MPLAB X (panel de VS Code): nuevo proyecto, importar uno de MPLAB X o partir de un .hex.
// La lógica está en mcc/project.js; aquí solo se habla con el webview (media/wizard.js) y se escriben los archivos.

const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const catalog = require("./catalog");
const P = require("./project");
const S = require("./state");
const { deviceResources } = require("./chip");

function register(vscode, context, deps) {
  let panel;
  const storeDir = () => context.globalStorageUri?.fsPath || path.join(require("node:os").tmpdir(), "pyxpic-mcc");

  async function open() {
    if (panel) {
      panel.reveal();
      return;
    }
    let { devices, packs } = await deps.loadCatalog();
    panel = vscode.window.createWebviewPanel("pyxpic.newProject", "PyxPic: Nuevo proyecto", vscode.ViewColumn.Active, {
      enableScripts: true,
      retainContextWhenHidden: true,
      localResourceRoots: [vscode.Uri.joinPath(context.extensionUri, "media")],
    });
    panel.iconPath = vscode.Uri.joinPath(context.extensionUri, "media", "pyxpic.svg");
    panel.onDidDispose(() => (panel = undefined));
    panel.webview.html = html(panel.webview, context.extensionUri);
    const devicesDir = deps.devicesDir?.();
    const list = () => devices.map((d) => ({ name: d.name, family: catalog.family(d.name), pack: `${d.pack} ${d.version}`, pyxpic: d.arch === "mid-range" && catalog.pyxpicSupports(d.name, devicesDir), supported: d.supported !== false, reason: d.reason }));
    // de dónde salen los PIC: los .atpack encontrados y las carpetas donde se buscaron
    const packInfo = () => ({ packs: packs.map((p) => ({ name: `${p.pack} ${p.version}`, path: p.file || p.dir, error: p.error })), folders: deps.packFolders?.() || [] });
    const parent = vscode.workspace.workspaceFolders?.[0] ? path.dirname(vscode.workspace.workspaceFolders[0].uri.fsPath) : require("node:os").homedir();
    const post = (m) => panel?.webview.postMessage(m);

    panel.webview.onDidReceiveMessage(async (m) => {
      try {
        if (m.type === "ready") post({ type: "init", devices: list(), parent, languages: P.LANGUAGES, ...packInfo() });
        else if (m.type === "packs") {
          // descargar, elegir otra carpeta/.atpack o volver a leer: después se recarga la lista de PIC
          await deps.managePacks?.();
          ({ devices, packs } = await deps.loadCatalog());
          post({ type: "init", devices: list(), parent, languages: P.LANGUAGES, ...packInfo() });
        }
        else if (m.type === "device") {
          const entry = devices.find((d) => d.name === m.device);
          const chip = catalog.loadChip(entry, { store: storeDir(), devicesDir });
          post({
            type: "device",
            device: m.device,
            summary: { arch: chip.arch, memory: chip.memory, pins: chip.pins.length, package: chip.packages[0]?.name, gpio: chip.blocks.gpio.type, resources: deviceResources(chip).map((r) => r.title) },
            clocks: P.clockChoices(chip),
            destinations: S.destinationsFor(chip, catalog.pyxpicSupports(chip.device, devicesDir)),
          });
        } else if (m.type === "browse") {
          const picked = await vscode.window.showOpenDialog({ canSelectFolders: true, canSelectFiles: false, openLabel: "Elegir carpeta", defaultUri: vscode.Uri.file(m.current || parent) });
          if (picked?.[0]) post({ type: "folder", path: picked[0].fsPath });
        } else if (m.type === "browseMplab") {
          const picked = await vscode.window.showOpenDialog({ canSelectFolders: true, canSelectFiles: false, openLabel: "Importar", title: "Carpeta del proyecto MPLAB X (la que tiene nbproject)" });
          if (!picked?.[0]) return;
          const xml = path.join(picked[0].fsPath, "nbproject", "configurations.xml");
          if (!fs.existsSync(xml)) {
            post({ type: "mplab", error: `${picked[0].fsPath} no tiene nbproject/configurations.xml: no es un proyecto de MPLAB X.` });
            return;
          }
          const info = P.parseMplabX(fs.readFileSync(xml, "utf8"));
          post({ type: "mplab", folder: picked[0].fsPath, info, known: devices.some((d) => d.name === info.device) });
        } else if (m.type === "browseHex") {
          const picked = await vscode.window.showOpenDialog({ canSelectFiles: true, filters: { "Intel HEX": ["hex"] }, openLabel: "Usar este .hex" });
          if (picked?.[0]) post({ type: "hex", path: picked[0].fsPath });
        } else if (m.type === "create") {
          await create(m, devices, devicesDir);
        }
      } catch (error) {
        post({ type: "error", message: error.message });
        void vscode.window.showErrorMessage(`PyxPic: ${error.message}`);
      }
    });
  }

  /** pyxpic.toml junto al proyecto de MPLAB X (sin mover nada) y, si se sabe el compilador, su ajuste de la carpeta. */
  function writeImport(folder, info, compiler) {
    fs.writeFileSync(path.join(folder, "pyxpic.toml"), P.importToml(info, path.basename(folder)));
    if (!compiler) return;
    fs.mkdirSync(path.join(folder, ".vscode"), { recursive: true });
    const settings = path.join(folder, ".vscode", "settings.json");
    const current = fs.existsSync(settings) ? JSON.parse(fs.readFileSync(settings, "utf8") || "{}") : {};
    fs.writeFileSync(settings, `${JSON.stringify({ ...current, "pyxpic.cAsmCompiler": compiler }, null, 2)}\n`);
  }

  /** «PyxPic: Importar proyecto de MPLAB X…»: elegir la carpeta .X, ver qué se leyó y agregar pyxpic.toml en el sitio. */
  async function importMplab(uri) {
    const picked = uri?.fsPath
      ? [uri]
      : await vscode.window.showOpenDialog({ canSelectFolders: true, canSelectFiles: false, openLabel: "Importar", title: "Carpeta del proyecto MPLAB X (la que tiene nbproject)" });
    if (!picked?.[0]) return;
    const folder = picked[0].fsPath;
    const xml = path.join(folder, "nbproject", "configurations.xml");
    if (!fs.existsSync(xml)) {
      void vscode.window.showErrorMessage(`${folder} no tiene nbproject/configurations.xml: no es un proyecto de MPLAB X.`);
      return;
    }
    const info = P.parseMplabX(fs.readFileSync(xml, "utf8"));
    if (!info.device) {
      void vscode.window.showErrorMessage("No se encontró el PIC (targetDevice) en configurations.xml.");
      return;
    }
    const compiler = /xc8/i.test(info.toolchain || "") ? "xc8" : undefined;
    const summary = `${info.device} · ${info.toolchain || "compilador desconocido"}${info.toolchainVersion ? ` ${info.toolchainVersion}` : ""} · ${info.sources.length} fuente(s)`;
    const detail = info.sources.length ? info.sources.join(", ") : "Sin fuentes .c / .s: se importa solo el PIC";
    const go = await vscode.window.showQuickPick([{ label: "$(check) Importar", description: summary, detail }, { label: "$(close) Cancelar" }], { title: `Importar ${path.basename(folder)}`, placeHolder: "Se agrega pyxpic.toml en la carpeta del proyecto; no se mueve ni se borra nada." });
    if (!go || !go.label.includes("Importar")) return;
    if (fs.existsSync(path.join(folder, "pyxpic.toml"))) {
      const replace = await vscode.window.showWarningMessage(`${folder} ya tiene pyxpic.toml.`, { modal: true }, "Reemplazar");
      if (replace !== "Reemplazar") return;
    }
    writeImport(folder, info, compiler);
    const isOpen = (vscode.workspace.workspaceFolders || []).some((f) => path.resolve(f.uri.fsPath) === path.resolve(folder));
    const choice = await vscode.window.showInformationMessage(`Proyecto importado: ${summary}.`, ...(isOpen ? ["Abrir Code Configurator"] : ["Abrir carpeta"]));
    if (choice === "Abrir carpeta") await vscode.commands.executeCommand("vscode.openFolder", vscode.Uri.file(folder), true);
    else if (choice === "Abrir Code Configurator") await deps.openConfigurator({ folder });
  }

  async function create(m, devices, devicesDir) {
    let folder;
    if (m.kind === "mplab") {
      // se importa en el sitio: pyxpic.toml junto al proyecto de MPLAB X, sin mover nada
      folder = m.mplabFolder;
      const toml = path.join(folder, "pyxpic.toml");
      if (fs.existsSync(toml)) {
        const go = await vscode.window.showWarningMessage(`${folder} ya tiene pyxpic.toml.`, { modal: true }, "Reemplazar");
        if (go !== "Reemplazar") return;
      }
      writeImport(folder, m.info, m.compiler);
    } else {
      folder = path.join(m.parent, P.safeName(m.name));
      if (fs.existsSync(folder) && fs.readdirSync(folder).length) {
        void vscode.window.showErrorMessage(`La carpeta ${folder} ya existe y no está vacía.`);
        return;
      }
      let files;
      if (m.kind === "hex") {
        fs.mkdirSync(folder, { recursive: true });
        const hexName = path.basename(m.hexPath);
        fs.copyFileSync(m.hexPath, path.join(folder, hexName));
        files = P.prebuiltFiles({ name: m.name, device: m.device, hexName });
      } else {
        const entry = devices.find((d) => d.name === m.device);
        const chip = catalog.loadChip(entry, { store: storeDir(), devicesDir });
        const destinations = S.destinationsFor(chip, catalog.pyxpicSupports(chip.device, devicesDir));
        if (!destinations.some(({ id, languages }) => id === m.compiler && languages.includes(m.language))) {
          throw new Error("El lenguaje y el destino elegidos no están disponibles para este PIC.");
        }
        files = P.newProjectFiles({ chip, name: m.name, language: m.language, compiler: m.compiler, clock: m.clock });
      }
      for (const [rel, text] of Object.entries(files)) {
        fs.mkdirSync(path.dirname(path.join(folder, rel)), { recursive: true });
        fs.writeFileSync(path.join(folder, rel), text);
      }
    }
    panel?.dispose();
    const main = ["main.c", "main.py", "main.bas", "main.s"].find((f) => fs.existsSync(path.join(folder, f)));
    const actions = ["Abrir carpeta", ...(m.openConfigurator && m.kind === "new" ? ["Abrir Code Configurator"] : [])];
    const choice = await vscode.window.showInformationMessage(`Proyecto listo en ${folder}.`, ...actions);
    if (choice === "Abrir carpeta") await vscode.commands.executeCommand("vscode.openFolder", vscode.Uri.file(folder), true);
    else if (choice === "Abrir Code Configurator") {
      if (main) await vscode.window.showTextDocument(vscode.Uri.file(path.join(folder, main)));
      await deps.openConfigurator({ folder });
    } else if (main) await vscode.window.showTextDocument(vscode.Uri.file(path.join(folder, main)));
  }

  context.subscriptions.push(vscode.commands.registerCommand("pyxpic.mcc.newProject", open), vscode.commands.registerCommand("pyxpic.mcc.importMplab", importMplab));
  return { open, importMplab };
}

function html(webview, extensionUri) {
  const uri = (file) => webview.asWebviewUri(require("vscode").Uri.joinPath(extensionUri, "media", file));
  const nonce = crypto.randomBytes(16).toString("base64");
  return `<!doctype html>
<html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src ${webview.cspSource}; script-src 'nonce-${nonce}'">
<link rel="stylesheet" href="${uri("mcc.css")}"><title>PyxPic: Nuevo proyecto</title></head>
<body class="wizard-body"><div id="wizard" class="wizard"><p class="loading">Leyendo los Device Family Packs…</p></div>
<script nonce="${nonce}" src="${uri("wizard.js")}"></script></body></html>`;
}

module.exports = { register };
