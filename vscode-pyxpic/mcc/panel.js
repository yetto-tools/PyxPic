"use strict";

// Capa 4 del Code Configurator: el panel de VS Code. Mantiene el modelo (pyxpic.mcc.json) de la carpeta del proyecto,
// lo resuelve en cada cambio, manda la vista al webview (media/mcc.js) y escribe el código con Generate.

const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const catalog = require("./catalog");
const S = require("./state");
const { buildView } = require("./view");
const gen = require("./gen");
const calc = require("./calc");

const sha1 = (text) => crypto.createHash("sha1").update(text).digest("hex");

/** Agrega `mcc_generated_files/*.c` a `sources` de pyxpic.toml (o lo crea). Devuelve el texto nuevo o `undefined` si no cambia. */
function tomlWithSources(text, folderName, main) {
  const entry = `"${gen.c.DIR}/*.c"`;
  if (text === undefined) return `[project]\nname = "${folderName}"\nmain = "${main}"\nsources = [${entry}]\n`;
  if (text.includes(entry)) return undefined;
  const sources = /^(\s*sources\s*=\s*\[)([^\]]*)\]/m.exec(text);
  if (sources) {
    const inner = sources[2].trim();
    return text.replace(sources[0], `${sources[1]}${inner ? `${inner.replace(/,\s*$/, "")}, ` : ""}${entry}]`);
  }
  const mainLine = /^\s*main\s*=.*$/m.exec(text);
  if (mainLine) return text.replace(mainLine[0], `${mainLine[0]}\nsources = [${entry}]`);
  const project = /^\[project\]\s*$/m.exec(text);
  if (project) return text.replace(project[0], `${project[0]}\nsources = [${entry}]`);
  return `[project]\nsources = [${entry}]\n\n${text}`;
}

function register(vscode, context, deps = {}) {
  const panels = new Map();
  let catalogPromise;
  // la caché de DFP extraídos y chips leídos (fuera de VS Code, en las pruebas, una carpeta temporal)
  const storeDir = () => context.globalStorageUri?.fsPath || path.join(require("node:os").tmpdir(), "pyxpic-mcc");

  const loadCatalog = (force) => {
    if (!catalogPromise || force) {
      const configured = vscode.workspace.getConfiguration("pyxpic").get("dfpPath", "") || undefined;
      const folders = catalog.defaultFolders(configured && fs.existsSync(configured) && fs.statSync(configured).isFile() ? path.dirname(configured) : configured);
      catalogPromise = vscode.window.withProgress({ location: vscode.ProgressLocation.Notification, title: "PyxPic: leyendo los Device Family Packs de Microchip…" }, () => catalog.catalog({ folders, store: storeDir() }));
    }
    return catalogPromise;
  };

  async function pickDevice(suggested) {
    const { devices, packs } = await loadCatalog();
    if (!devices.length) {
      void vscode.window.showErrorMessage(`PyxPic no encontró Device Family Packs de Microchip (*.atpack). Descárgalos en ${path.join(require("node:os").homedir(), ".mchp_packs")} o indica pyxpic.dfpPath.${packs.some((p) => p.error) ? ` Error: ${packs.find((p) => p.error).error}` : ""}`);
      return undefined;
    }
    const devicesDir = deps.devicesDir?.();
    const items = [];
    let family;
    for (const d of devices) {
      const f = catalog.family(d.name);
      if (f !== family) {
        items.push({ label: f, kind: vscode.QuickPickItemKind.Separator });
        family = f;
      }
      const native = catalog.pyxpicSupports(d.name, devicesDir);
      items.push({ label: d.name, description: native ? "compila con PyxPic y XC8" : "genera código para XC8", detail: `${d.pack} ${d.version}`, entry: d, picked: d.name === suggested });
    }
    const pick = await vscode.window.showQuickPick(items, { title: "PyxPic Code Configurator: elige el PIC", placeHolder: suggested ? `Sugerido: ${suggested}` : "Escribe para filtrar (16F876A, 12F675…)", matchOnDescription: true });
    return pick?.entry;
  }

  /** La carpeta del proyecto: la del pyxpic.toml o pyxpic.mcc.json más cercano al archivo activo, o la del área de trabajo. */
  function projectFolder() {
    const file = vscode.window.activeTextEditor?.document.uri.scheme === "file" ? vscode.window.activeTextEditor.document.uri.fsPath : undefined;
    if (file) {
      let dir = path.dirname(file);
      for (;;) {
        if (fs.existsSync(path.join(dir, S.FILE)) || fs.existsSync(path.join(dir, "pyxpic.toml"))) return dir;
        const up = path.dirname(dir);
        if (up === dir) break;
        dir = up;
      }
    }
    return vscode.workspace.workspaceFolders?.[0]?.uri.fsPath || (file && path.dirname(file));
  }

  /** El PIC que ya declara el proyecto: pyxpic.toml (device de un perfil) o `// PIC:` / `from pyxpic.device import` del archivo activo. */
  function suggestedDevice(folder) {
    const toml = path.join(folder, "pyxpic.toml");
    if (fs.existsSync(toml)) {
      const m = /^\s*device\s*=\s*"(?:PIC)?([^"]+)"/im.exec(fs.readFileSync(toml, "utf8"));
      if (m) return `PIC${m[1].toUpperCase()}`;
    }
    const text = vscode.window.activeTextEditor?.document.getText() || "";
    const m = /\/\/\s*PIC:\s*(?:PIC)?(\w+)|from\s+pyxpic\.device\s+import\s+PIC(\w+)|^\s*#?\s*PIC\s*[:=]?\s*(?:PIC)?(1\d\w+)/im.exec(text);
    const name = m && (m[1] || m[2] || m[3]);
    return name ? `PIC${name.toUpperCase()}` : undefined;
  }

  async function open(options = {}) {
    const folder = options.folder || projectFolder();
    if (!folder) {
      void vscode.window.showErrorMessage("Abre una carpeta de proyecto para usar el Code Configurator.");
      return;
    }
    if (panels.has(folder)) {
      panels.get(folder).panel.reveal();
      return;
    }
    const stateFile = path.join(folder, S.FILE);
    const { devices } = await loadCatalog();
    let entry;
    let saved;
    if (fs.existsSync(stateFile)) {
      try {
        saved = JSON.parse(fs.readFileSync(stateFile, "utf8"));
      } catch (error) {
        void vscode.window.showErrorMessage(`${S.FILE} no es JSON válido: ${error.message}`);
        return;
      }
      entry = devices.find((d) => d.name === saved.device);
      if (!entry) {
        void vscode.window.showErrorMessage(`${S.FILE} es para ${saved.device}, pero no hay un DFP de Microchip que lo traiga.`);
        return;
      }
    } else {
      entry = options.device ? devices.find((d) => d.name === options.device) : await pickDevice(suggestedDevice(folder));
      if (!entry) return;
    }
    const devicesDir = deps.devicesDir?.();
    let chip;
    try {
      chip = catalog.loadChip(entry, { store: storeDir(), devicesDir });
    } catch (error) {
      void vscode.window.showErrorMessage(`No se pudo leer ${entry.name} del DFP: ${error.message}`);
      return;
    }
    let state;
    try {
      state = saved ? S.parse(JSON.stringify(saved), chip) : S.newState(chip, { language: options.language || "c" });
    } catch (error) {
      void vscode.window.showErrorMessage(error.message);
      return;
    }
    const panel = vscode.window.createWebviewPanel("pyxpic.mcc", `MCC · ${chip.device}`, vscode.ViewColumn.Active, {
      enableScripts: true,
      retainContextWhenHidden: true,
      localResourceRoots: [vscode.Uri.joinPath(context.extensionUri, "media")],
    });
    panel.iconPath = vscode.Uri.joinPath(context.extensionUri, "media", "pyxpic.svg");
    const session = { panel, folder, chip, state, selected: "SYSTEM", entry, pyxpic: catalog.pyxpicSupports(chip.device, devicesDir) };
    panels.set(folder, session);
    panel.onDidDispose(() => panels.delete(folder));
    panel.webview.html = html(panel.webview, context.extensionUri);
    if (!saved) save(session);
    panel.webview.onDidReceiveMessage((message) => onMessage(session, message));
  }

  function render(session) {
    const resolved = S.resolve(session.chip, session.state);
    session.resolved = resolved;
    void session.panel.webview.postMessage({ type: "view", view: buildView(session.chip, session.state, resolved, session.selected, { pyxpic: session.pyxpic, folder: path.basename(session.folder) }) });
  }

  let saveTimer;
  function save(session) {
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => fs.writeFileSync(path.join(session.folder, S.FILE), S.serialize(session.state)), 250);
  }

  async function onMessage(session, m) {
    const { state, chip } = session;
    switch (m.type) {
      case "ready":
        break;
      case "select":
        session.selected = m.id;
        break;
      case "add": {
        const error = S.addModule(state, chip, m.id);
        if (error) void vscode.window.showWarningMessage(error);
        else session.selected = m.id;
        save(session);
        break;
      }
      case "remove":
        S.removeModule(state, m.id);
        if (session.selected === m.id) session.selected = "SYSTEM";
        save(session);
        break;
      case "set": {
        // "20MHz" o "32.768kHz" en un campo de frecuencia se guarda en Hz
        const value = m.valueType === "hz" && typeof m.value === "string" ? calc.parseHz(m.value) ?? m.value : m.value;
        S.setValue(state, m.target, m.key, value);
        save(session);
        break;
      }
      case "grid": {
        if (m.action.kind === "gpio") {
          const now = state.pins?.[m.pin]?.gpio;
          S.setValue(state, "PINS", `${m.pin}.gpio`, now === m.action.dir ? undefined : m.action.dir);
        } else if (m.action.kind === "adc" && state.modules.ADC) {
          const ch = chip.blocks.adc.channels.find((c) => c.pin === m.pin)?.n;
          const list = new Set((state.modules.ADC.channels || []).map(Number));
          if (list.has(ch)) list.delete(ch);
          else list.add(ch);
          state.modules.ADC.channels = [...list].sort((a, b) => a - b);
        }
        save(session);
        break;
      }
      case "language":
        state.language = m.value;
        save(session);
        break;
      case "generate":
        await generate(session);
        break;
      case "changeDevice": {
        const entry = await pickDevice(chip.device);
        if (!entry || entry.name === chip.device) break;
        const answer = await vscode.window.showWarningMessage(`Cambiar a ${entry.name} reinicia la configuración (patas y periféricos).`, { modal: true }, "Cambiar");
        if (answer !== "Cambiar") break;
        session.chip = catalog.loadChip(entry, { store: storeDir(), devicesDir: deps.devicesDir?.() });
        session.state = S.newState(session.chip, { language: state.language });
        session.selected = "SYSTEM";
        session.pyxpic = catalog.pyxpicSupports(session.chip.device, deps.devicesDir?.());
        session.panel.title = `MCC · ${session.chip.device}`;
        save(session);
        break;
      }
      case "openFile":
        if (m.file) await vscode.window.showTextDocument(vscode.Uri.file(path.join(session.folder, m.file)));
        break;
      default:
        return;
    }
    render(session);
  }

  async function generate(session) {
    const { chip, state, folder } = session;
    const resolved = S.resolve(chip, state);
    const errors = resolved.messages.filter((m) => m.level === "error");
    if (errors.length) {
      const go = await vscode.window.showWarningMessage(`Hay ${errors.length} error(es) en la configuración (${errors[0].text}). ¿Generar de todos modos?`, { modal: true }, "Generar");
      if (go !== "Generar") return;
    }
    const out = gen.generate(chip, state, resolved);
    state.generated ||= {};
    const written = [];
    const skipped = [];
    for (const [rel, text] of Object.entries(out.files)) {
      const file = path.join(folder, rel);
      if (fs.existsSync(file)) {
        const current = fs.readFileSync(file, "utf8");
        if (current === text) {
          state.generated[rel] = sha1(text);
          continue;
        }
        // el usuario cambió un archivo generado: se pregunta, como el merge de MCC
        if (state.generated[rel] && state.generated[rel] !== sha1(current)) {
          const choice = await vscode.window.showWarningMessage(`${rel} se modificó a mano desde la última generación.`, { modal: true }, "Sobrescribir", "Ver diferencias", "Conservar el mío");
          if (choice === "Ver diferencias") {
            const preview = path.join(storeDir(), "preview", rel);
            fs.mkdirSync(path.dirname(preview), { recursive: true });
            fs.writeFileSync(preview, text);
            await vscode.commands.executeCommand("vscode.diff", vscode.Uri.file(file), vscode.Uri.file(preview), `${rel}: tuyo ↔ generado`);
            skipped.push(rel);
            continue;
          }
          if (choice !== "Sobrescribir") {
            skipped.push(rel);
            continue;
          }
        }
      }
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, text);
      state.generated[rel] = sha1(text);
      written.push(rel);
    }
    for (const [rel, text] of Object.entries(out.once)) {
      const file = path.join(folder, rel);
      if (fs.existsSync(file)) continue;
      fs.writeFileSync(file, text);
      written.push(rel);
    }
    // archivos generados antes que ya no corresponden (se quitó un periférico)
    const stale = Object.keys(state.generated).filter((rel) => !(rel in out.files) && rel.startsWith(`${out.dir}/`));
    for (const rel of stale) {
      fs.rmSync(path.join(folder, rel), { force: true });
      delete state.generated[rel];
    }
    if (out.toml) {
      const tomlFile = path.join(folder, "pyxpic.toml");
      const next = tomlWithSources(fs.existsSync(tomlFile) ? fs.readFileSync(tomlFile, "utf8") : undefined, path.basename(folder), out.main);
      if (next) {
        fs.writeFileSync(tomlFile, next);
        written.push("pyxpic.toml");
      }
    }
    save(session);
    const summary = `Generados ${written.length} archivo(s)${skipped.length ? `, ${skipped.length} sin tocar` : ""}${stale.length ? `, ${stale.length} borrado(s)` : ""} para ${chip.device}.`;
    const action = await vscode.window.showInformationMessage(summary, `Abrir ${out.main}`);
    if (action) await vscode.window.showTextDocument(vscode.Uri.file(path.join(folder, out.main)));
  }

  context.subscriptions.push(
    vscode.commands.registerCommand("pyxpic.mcc.open", () => open()),
    vscode.commands.registerCommand("pyxpic.mcc.refreshPacks", async () => {
      await loadCatalog(true);
      void vscode.window.showInformationMessage(`PyxPic: ${(await catalogPromise).devices.length} PIC disponibles en los DFP.`);
    }),
  );
  return { open };
}

function html(webview, extensionUri) {
  const uri = (file) => webview.asWebviewUri(require("vscode").Uri.joinPath(extensionUri, "media", file));
  const nonce = crypto.randomBytes(16).toString("base64");
  return `<!doctype html>
<html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src ${webview.cspSource}; script-src 'nonce-${nonce}'; img-src ${webview.cspSource} data:">
<link rel="stylesheet" href="${uri("mcc.css")}"><title>PyxPic Code Configurator</title></head>
<body><div id="app" class="app"><p class="loading">Cargando el configurador…</p></div>
<script nonce="${nonce}" src="${uri("mcc.js")}"></script></body></html>`;
}

module.exports = { register, tomlWithSources };
