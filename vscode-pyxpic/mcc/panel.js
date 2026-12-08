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
const existing = require("./existing");

const sha1 = (text) => crypto.createHash("sha1").update(text).digest("hex");

const tomlWithSources = gen.tomlWithSources;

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
    // un proyecto que ya existe: su programa principal, su lenguaje y su PIC
    const activeFile = vscode.window.activeTextEditor?.document.uri.scheme === "file" ? vscode.window.activeTextEditor.document.uri.fsPath : undefined;
    const project = existing.detectProject(folder, activeFile);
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
      const known = options.device || (project.device && devices.some((d) => d.name === project.device) ? project.device : undefined);
      entry = known ? devices.find((d) => d.name === known) : await pickDevice(project.device || suggestedDevice(folder));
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
      state = saved ? S.parse(JSON.stringify(saved), chip) : S.newState(chip, { language: options.language || project.language || "c" });
    } catch (error) {
      void vscode.window.showErrorMessage(error.message);
      return;
    }
    // la primera vez en un proyecto con código: se parte de los fusibles, el reloj y las patas que ya declara
    let imported = [];
    if (!saved && project.exists) {
      const texts = {};
      for (const rel of project.sources) {
        const file = path.join(folder, rel);
        if (fs.existsSync(file)) texts[rel] = fs.readFileSync(file, "utf8");
      }
      imported = existing.seed(chip, state, { texts, toml: project.toml, language: state.language });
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
    if (imported.length) {
      void vscode.window.showInformationMessage(`Code Configurator: se tomó de ${project.main} lo que ya declara: ${imported.slice(0, 6).join(", ")}${imported.length > 6 ? ` y ${imported.length - 6} más` : ""}. Los periféricos que tu código configura a mano no se importan (como en MCC): agrégalos en Device Resources.`);
    }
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
    const project = existing.detectProject(folder);
    const out = gen.generate(chip, state, resolved, { main: project.language === state.language ? project.main : undefined });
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
    const stale = out.dir ? Object.keys(state.generated).filter((rel) => !(rel in out.files) && rel.startsWith(`${out.dir}/`)) : [];
    for (const rel of stale) {
      fs.rmSync(path.join(folder, rel), { force: true });
      delete state.generated[rel];
    }
    // pyxpic.toml y el bloque del programa en Python/BASIC: se modifican en su lugar
    for (const [rel, patch] of Object.entries(out.patch || {})) {
      const file = path.join(folder, rel);
      const current = fs.existsSync(file) ? fs.readFileSync(file, "utf8") : undefined;
      const next = patch(current, path.basename(folder));
      if (next !== undefined && next !== current) {
        fs.writeFileSync(file, next);
        written.push(rel);
      }
    }
    // C en un proyecto que ya tenía su main: conectarlo con mcc_generated_files y quitar lo que ahora se genera
    if (state.language === "c") {
      const edits = [];
      for (const rel of existing.detectProject(folder).sources.filter((f) => /\.c$/i.test(f))) {
        const file = path.join(folder, rel);
        if (!fs.existsSync(file) || written.includes(rel)) continue;
        const before = fs.readFileSync(file, "utf8");
        let text = existing.commentDuplicates(before) ?? before;
        const changes = text !== before ? ["comentar #pragma config / _XTAL_FREQ (ahora en device_config)"] : [];
        if (rel === out.main) {
          const merged = existing.integrateC(text);
          text = merged.text;
          changes.push(...merged.changes);
        }
        if (text !== before) edits.push({ rel, file, text, changes });
      }
      if (edits.length) {
        const detail = edits.map((e) => `${e.rel}: ${e.changes.join("; ")}`).join("\n");
        const go = await vscode.window.showInformationMessage("Para usar lo generado hay que tocar tu código.", { modal: true, detail }, "Aplicar");
        if (go === "Aplicar") {
          for (const e of edits) fs.writeFileSync(e.file, e.text);
          written.push(...edits.map((e) => e.rel));
        }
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
  // asistente de proyecto tipo MPLAB X: comparte el catálogo de DFP y al terminar puede abrir el configurador
  require("./wizard").register(vscode, context, { loadCatalog, devicesDir: deps.devicesDir, openConfigurator: open });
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
