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
const headerCheck = require("./header");
const calc = require("./calc");
const existing = require("./existing");

const sha1 = (text) => crypto.createHash("sha1").update(text).digest("hex");

const tomlWithSources = gen.tomlWithSources;

function register(vscode, context, deps = {}) {
  const panels = new Map();
  let catalogPromise;
  // la caché de DFP extraídos y chips leídos (fuera de VS Code, en las pruebas, una carpeta temporal)
  const storeDir = () => context.globalStorageUri?.fsPath || path.join(require("node:os").tmpdir(), "pyxpic-mcc");

  // dónde se buscan los .atpack: pyxpic.dfpPath (un .atpack o una carpeta), ~/.mchp_packs y los packs de MPLAB X
  const packFolders = () => catalog.defaultFolders(vscode.workspace.getConfiguration("pyxpic").get("dfpPath", "") || undefined);

  // la huella de los .atpack del último catálogo: si alguien pega o borra un pack, la siguiente lectura lo nota
  let catalogSignature;
  // los packs que el usuario dejó de usar (pyxpic.dfpDisabled) no ofrecen sus PIC; el catálogo completo sigue en la caché
  const disabledPacks = () => vscode.workspace.getConfiguration("pyxpic").get("dfpDisabled", []);
  const loadCatalog = (force) => rawCatalog(force).then((result) => catalog.applyPackUse(result, disabledPacks()));
  const rawCatalog = (force) => {
    const now = catalog.packSignature(packFolders());
    if (catalogPromise && !force && now !== catalogSignature) force = true;
    if (!catalogPromise || force) {
      catalogSignature = now;
      const folders = packFolders();
      catalogPromise = vscode.window
        .withProgress({ location: vscode.ProgressLocation.Notification, title: "PyxPic: leyendo los Device Family Packs de Microchip…" }, () => catalog.catalog({ folders, store: storeDir() }))
        .then(async (result) => {
          // sin .atpack el configurador no tiene datos: se dice cómo conseguirlos en vez de un error seco
          if (!result.devices.length) {
            const error = result.packs.find((p) => p.error)?.error;
            const choice = await vscode.window.showWarningMessage(
              `PyxPic necesita los Device Family Packs de Microchip (.atpack): de ahí salen los registros, las patas, los fusibles y los periféricos de cada PIC. Se buscaron en: ${folders.join("; ")}.${error ? ` Error: ${error}` : ""}`,
              "Descargar DFP",
              "Elegir .atpack o carpeta…",
            );
            if (choice === "Descargar DFP") void vscode.commands.executeCommand("pyxpic.downloadDfp");
            else if (choice) await choosePacks();
          }
          return result;
        });
    }
    return catalogPromise;
  };

  /** Pide un .atpack o la carpeta que los tiene y lo guarda en pyxpic.dfpPath; después vuelve a leer los packs. */
  async function choosePacks() {
    const picked = await vscode.window.showOpenDialog({
      canSelectFiles: true,
      canSelectFolders: true,
      canSelectMany: false,
      filters: { "Device Family Pack de Microchip": ["atpack"] },
      openLabel: "Usar estos packs",
      title: "Un archivo .atpack, o la carpeta que los contiene (~/.mchp_packs, MPLAB X/packs)",
    });
    if (!picked?.[0]) return false;
    await vscode.workspace.getConfiguration("pyxpic").update("dfpPath", picked[0].fsPath, vscode.ConfigurationTarget.Global);
    const { devices } = await loadCatalog(true);
    void vscode.window.showInformationMessage(`PyxPic: ${devices.length} PIC disponibles con los packs de ${picked[0].fsPath}.`);
    return true;
  }

  /**
   * «Device Family Packs de Microchip…»: qué packs se usan y de dónde. Elegir un pack lo pasa de «en uso» a «sin usar» (y al
   * revés): el selector se vuelve a abrir con el cambio, y los PIC de un pack sin usar dejan de ofrecerse.
   */
  async function managePacks() {
    for (;;) {
      const { packs } = await loadCatalog();
      const all = await rawCatalog();
      const count = (pack) => all.devices.filter((d) => d.pack === pack.pack && d.version === pack.version).length;
      const row = (p, used) => ({ label: `$(${used ? "check" : "circle-large-outline"}) ${p.pack} ${p.version}`, description: p.error ? `error: ${p.error}` : `${count(p)} PIC${used ? "" : " · sin usar"}`, detail: p.file || p.dir, toggle: p });
      const inUse = packs.filter((p) => !p.disabled);
      const unused = packs.filter((p) => p.disabled);
      const items = [
        { label: `Packs en uso (${inUse.length}): elige uno para dejar de usarlo`, kind: vscode.QuickPickItemKind.Separator },
        ...inUse.map((p) => row(p, true)),
        ...(packs.length ? [] : [{ label: "$(warning) No hay ningún .atpack", detail: `Se buscó en: ${packFolders().join("; ")}` }]),
        ...(unused.length ? [{ label: `Packs sin usar (${unused.length}): elige uno para usarlo`, kind: vscode.QuickPickItemKind.Separator }, ...unused.map((p) => row(p, false))] : []),
        { label: "Acciones", kind: vscode.QuickPickItemKind.Separator },
        { label: "$(cloud-download) Descargar DFP de Microchip", detail: "packs.download.microchip.com: guarda el .atpack en ~/.mchp_packs o en la carpeta que elijas", action: "download" },
        { label: "$(folder-opened) Elegir .atpack o carpeta…", detail: `Ahora: ${vscode.workspace.getConfiguration("pyxpic").get("dfpPath", "") || "~/.mchp_packs y los packs de MPLAB X"}`, action: "choose" },
        { label: "$(refresh) Volver a leer los packs", action: "refresh" },
      ];
      const pick = await vscode.window.showQuickPick(items, { title: "PyxPic: Device Family Packs de Microchip", placeHolder: "Elige un pack para usarlo o dejar de usarlo; de los packs en uso salen los PIC, sus registros, patas, fusibles y periféricos" });
      if (pick?.toggle) {
        const name = pick.toggle.pack;
        const off = new Set(disabledPacks());
        if (!pick.toggle.disabled && inUse.length === 1) {
          void vscode.window.showWarningMessage(`PyxPic: ${name} es el único pack en uso; activa otro antes de dejarlo.`);
          continue;
        }
        if (off.has(name)) off.delete(name);
        else off.add(name);
        await vscode.workspace.getConfiguration("pyxpic").update("dfpDisabled", [...off], vscode.ConfigurationTarget.Global);
        continue;
      }
      if (pick?.action === "download") void vscode.commands.executeCommand("pyxpic.downloadDfp");
      else if (pick?.action === "choose") await choosePacks();
      else if (pick?.action === "refresh") {
        const result = await loadCatalog(true);
        void vscode.window.showInformationMessage(`PyxPic: ${result.devices.length} PIC disponibles en ${result.packs.length} pack(s).`);
      }
      return;
    }
  }

  async function pickDevice(suggested) {
    const { devices } = await loadCatalog();
    if (!devices.length) return undefined;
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
      // los de una arquitectura sin generadores (gama base, PIC16F1xxx, PIC18) se listan pero no se pueden elegir
      if (d.supported === false) items.push({ label: `$(circle-slash) ${d.name}`, description: "aún no soportado", detail: `${d.reason} · ${d.pack} ${d.version}`, unsupported: d });
      else items.push({ label: d.name, description: native ? "compila con PyxPic y XC8" : "genera código para XC8", detail: `${d.pack} ${d.version}`, entry: d, picked: d.name === suggested });
    }
    const pick = await vscode.window.showQuickPick(items, { title: "PyxPic Code Configurator: elige el PIC", placeHolder: suggested ? `Sugerido: ${suggested}` : "Escribe para filtrar (16F876A, 12F675…)", matchOnDescription: true });
    if (pick?.unsupported) {
      void vscode.window.showWarningMessage(`${pick.unsupported.name}: ${pick.unsupported.reason}. El configurador genera código para la gama media clásica (PIC10/12/16 de 14 bits).`);
      return undefined;
    }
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
    // un proyecto que ya existe abre aunque su pack esté «sin usar»; solo los PIC nuevos se eligen entre los packs en uso
    const devices = (await rawCatalog()).devices;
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
      if (entry.supported === false) {
        void vscode.window.showErrorMessage(`${saved.device}: ${entry.reason}.`);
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
      // la cabecera de XC8 de este PIC: con ella se comprueban los nombres del código generado antes de escribirlo
      chip.header = await catalog.loadHeader(entry).catch(() => undefined);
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
    state.language = S.selectLanguage(S.destinationsFor(chip, session.pyxpic), state.language);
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
    void session.panel.webview.postMessage({ type: "view", view: buildView(session.chip, session.state, resolved, session.selected, { pyxpic: session.pyxpic, folder: path.basename(session.folder), pack: session.entry }) });
  }

  function save(session) {
    clearTimeout(session.saveTimer);
    session.saveTimer = setTimeout(() => fs.writeFileSync(path.join(session.folder, S.FILE), S.serialize(session.state)), 250);
  }

  async function onMessage(session, m) {
    if (session.generating) return;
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
      case "reset": {
        if (m.scope === "all") {
          const go = await vscode.window.showWarningMessage(
            `¿Restablecer toda la configuración de ${chip.device}?`,
            { modal: true, detail: "El reloj y los fusibles vuelven a valores seguros del datasheet y se quitan las patas y los periféricos. Los archivos ya generados no se tocan hasta el próximo Generate." },
            "Restablecer todo",
          );
          if (go !== "Restablecer todo") break;
          S.resetAll(state, chip);
          session.selected = "SYSTEM";
        } else S.resetModule(state, chip, m.id);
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
        // al cambiar la fuente de reloj, la frecuencia se lleva a un valor seguro para ese modo (XT no pasa de 4 MHz...)
        if (m.target === "SYSTEM" && (m.key === "clock.source" || m.key === "clock.grade")) {
          const fixed = S.SYSTEM.fitClock(chip, state.system);
          if (fixed) void vscode.window.showInformationMessage(`Ajustado para ${state.system.clock.source}: ${fixed} (el valor seguro más cercano según el datasheet).`);
        }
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
      case "destination":
      case "language": {
        const destinations = S.destinationsFor(chip, session.pyxpic);
        const language = m.type === "destination" ? destinations.find(({ id }) => id === m.value)?.languages[0] : m.value;
        state.language = S.selectLanguage(destinations, language ?? state.language);
        save(session);
        break;
      }
      case "interruptPriority": {
        // PIC18: prioridades alta/baja (RCON.IPEN)
        if (chip.interrupts.priority) state.interruptPriority = { ...(state.interruptPriority || { low: [] }), enabled: !!m.enabled };
        save(session);
        break;
      }
      case "interruptLevel": {
        const prio = (state.interruptPriority ||= { enabled: true, low: [] });
        const low = new Set(prio.low || []);
        if (m.level === "low") low.add(m.isr);
        else low.delete(m.isr);
        prio.low = [...low];
        save(session);
        break;
      }
      case "package":
        // solo un encapsulado que este PIC tiene con datos válidos
        if (chip.packages.some((p) => p.name === m.value)) state.package = m.value;
        save(session);
        break;
      case "generate":
        session.generating = true;
        try {
          await generate(session);
        } finally {
          session.generating = false;
        }
        break;
      case "changeDevice": {
        const entry = await pickDevice(chip.device);
        if (!entry || entry.name === chip.device) break;
        const answer = await vscode.window.showWarningMessage(`Cambiar a ${entry.name} reinicia la configuración (patas y periféricos).`, { modal: true }, "Cambiar");
        if (answer !== "Cambiar") break;
        session.chip = catalog.loadChip(entry, { store: storeDir(), devicesDir: deps.devicesDir?.() });
        session.chip.header = await catalog.loadHeader(entry).catch(() => undefined);
        session.state = S.newState(session.chip, { language: state.language });
        session.selected = "SYSTEM";
        session.pyxpic = catalog.pyxpicSupports(session.chip.device, deps.devicesDir?.());
        session.state.language = S.selectLanguage(S.destinationsFor(session.chip, session.pyxpic), session.state.language);
        session.panel.title = `MCC · ${session.chip.device}`;
        save(session);
        break;
      }
      case "pin": {
        // una opción del menú de una pata del encapsulado: GPIO, canal del ADC, función de un periférico o de System
        const a = m.action || {};
        if (a.kind === "gpio") {
          const now = state.pins?.[m.pin]?.gpio;
          S.setValue(state, "PINS", `${m.pin}.gpio`, now === a.dir ? undefined : a.dir);
        } else if (a.kind === "adc") {
          const error = state.modules.ADC ? undefined : S.addModule(state, chip, "ADC");
          if (error) void vscode.window.showWarningMessage(error);
          else {
            const list = new Set((state.modules.ADC.channels || []).map(Number));
            if (list.has(a.channel)) list.delete(a.channel);
            else list.add(a.channel);
            state.modules.ADC.channels = [...list].sort((x, y) => x - y);
            session.selected = "ADC";
          }
        } else if (a.kind === "module") {
          const error = state.modules[a.id] ? undefined : S.addModule(state, chip, a.id);
          if (error) void vscode.window.showWarningMessage(error);
          else {
            for (const [key, value] of Object.entries(a.set || {})) S.setValue(state, a.id, key, value);
            session.selected = a.id;
          }
        } else if (a.kind === "system") {
          S.setValue(state, "SYSTEM", a.key, a.value);
          if (a.key === "clock.source") S.SYSTEM.fitClock(chip, state.system);
          session.selected = "SYSTEM";
        } else if (a.kind === "set") {
          // una celda analógica de la Grid View: cambia valores del módulo (canal del comparador, salida, VREF...)
          for (const [key, value] of Object.entries(a.values || {})) S.setValue(state, a.target, key, value);
          session.selected = a.target;
        } else if (a.kind === "remove") {
          S.removeModule(state, a.id);
          if (session.selected === a.id) session.selected = "SYSTEM";
          void vscode.window.showInformationMessage(`Se quitó ${a.id}: ${m.pin} queda libre.`);
        } else if (a.kind === "free") {
          // GPIO, nombre y canal del ADC se sueltan solos; un periférico que la ocupa se quita solo si se confirma
          const left = S.freePin(state, chip, m.pin, session.resolved);
          if (left.modules.length) {
            const go = await vscode.window.showWarningMessage(`${m.pin} la usa ${left.modules.join(" y ")}. ¿Quitar ${left.modules.length > 1 ? "esos módulos" : "ese módulo"} para liberarla?`, { modal: true, detail: "Se pierde su configuración; se puede volver a agregar desde Device Resources." }, "Quitar");
            if (go === "Quitar") for (const id of left.modules) S.removeModule(state, id);
          }
          if (left.system.length) void vscode.window.showInformationMessage(`${m.pin} sigue usada por el sistema (${left.system.join(", ")}): se libera desde su menú o en el System Module (fusibles y reloj).`);
        } else if (a.kind === "select") session.selected = a.id;
        save(session);
        break;
      }
      case "openUrl":
        // solo documentos de Microchip que trae el .pdsc del pack (datasheet, erratas, manuales)
        if (/^https:\/\/(ww1|www)\.microchip\.com\//.test(m.url || "")) await vscode.env.openExternal(vscode.Uri.parse(m.url));
        break;
      case "packs":
        await managePacks();
        break;
      case "openFile":
        if (m.file) await vscode.window.showTextDocument(vscode.Uri.file(path.join(session.folder, m.file)));
        break;
      default:
        return;
    }
    render(session);
  }

  async function generate(session) {
    const { chip, state } = session;
    const project = existing.detectProject(session.folder);
    const alternate = project.language && project.language !== state.language;
    const folder = alternate ? path.join(session.folder, "mcc_examples", state.language) : session.folder;
    const outputProject = alternate ? existing.detectProject(folder) : project;
    const resolved = S.resolve(chip, state);
    const errors = resolved.messages.filter((m) => m.level === "error");
    if (errors.length) {
      const go = await vscode.window.showWarningMessage(`Hay ${errors.length} error(es) en la configuración (${errors[0].text}). ¿Generar de todos modos?`, { modal: true }, "Generar");
      if (go !== "Generar") return;
    }
    const { dir: legacyDir, header: legacyHeader } = gen.c.LEGACY_LAYOUT;
    const legacy = outputProject.toml?.includes(`${legacyDir}/`) || fs.existsSync(path.join(folder, legacyDir, legacyHeader));
    const classicDrivers = fs.existsSync(path.join(folder, gen.c.DIR, "pin_manager.h"));
    const out = gen.generate(chip, state, resolved, { main: outputProject.language === state.language ? outputProject.main : undefined, legacy, classicDrivers });
    // los nombres del C generado contra la cabecera de XC8 de este PIC: un registro o un campo que el compilador no tiene
    const problems = chip.header && state.language === "c" ? headerCheck.findProblems({ ...out.files, ...out.once }, chip.header) : [];
    if (problems.length) {
      const list = problems.slice(0, 6).map((p) => `${p.file}:${p.line}  ${p.text}`).join(String.fromCharCode(10));
      const more = problems.length > 6 ? ` (y ${problems.length - 6} más)` : "";
      const go = await vscode.window.showWarningMessage(`El código generado usa nombres que ${chip.device} no tiene en su cabecera de XC8${more}: ${list}. ¿Escribirlo de todos modos?`, { modal: true }, "Escribir");
      if (go !== "Escribir") return;
    }
    state.generated ||= {};
    const tracked = (rel) => path.relative(session.folder, path.join(folder, rel)).replace(/\\/g, "/");
    const trackedDir = out.dir && tracked(out.dir);
    const written = [];
    const skipped = [];
    fs.mkdirSync(folder, { recursive: true });
    for (const [rel, text] of Object.entries(out.files)) {
      const file = path.join(folder, rel);
      const key = tracked(rel);
      if (fs.existsSync(file)) {
        const current = fs.readFileSync(file, "utf8");
        if (current === text) {
          state.generated[key] = sha1(text);
          continue;
        }
        // el usuario cambió un archivo generado: se pregunta, como el merge de MCC
        const previous = state.generated[key];
        const custom = !previous && out.dir === gen.c.DIR && !current.includes("Generado por PyxPic Code Configurator");
        if (custom || (previous && previous !== sha1(current))) {
          const warning = custom ? `${rel} ya existe en el proyecto.` : `${rel} se modificó a mano desde la última generación.`;
          const choice = await vscode.window.showWarningMessage(warning, { modal: true }, "Sobrescribir", "Ver diferencias", "Conservar el mío");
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
      state.generated[key] = sha1(text);
      written.push(rel);
    }
    for (const [rel, text] of Object.entries(out.once)) {
      const file = path.join(folder, rel);
      if (fs.existsSync(file)) continue;
      fs.writeFileSync(file, text);
      written.push(rel);
    }
    // archivos generados antes que ya no corresponden (se quitó un periférico)
    const currentFiles = new Set(Object.keys(out.files).map(tracked));
    const stale = trackedDir ? Object.keys(state.generated).filter((rel) => rel.startsWith(`${trackedDir}/`) && !currentFiles.has(rel)) : [];
    for (const rel of stale) {
      fs.rmSync(path.join(session.folder, rel), { force: true });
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
          const merged = existing.integrateC(text, out.include);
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
    const summary = `Generados ${written.length} archivo(s)${skipped.length ? `, ${skipped.length} sin tocar` : ""}${stale.length ? `, ${stale.length} borrado(s)` : ""} para ${chip.device}${alternate ? ` en ${tracked(".")}` : ""}.`;
    const action = await vscode.window.showInformationMessage(summary, `Abrir ${out.main}`);
    if (action) await vscode.window.showTextDocument(vscode.Uri.file(path.join(folder, out.main)));
  }

  context.subscriptions.push(
    vscode.commands.registerCommand("pyxpic.mcc.open", () => open()),
    vscode.commands.registerCommand("pyxpic.mcc.refreshPacks", async () => {
      await loadCatalog(true);
      void vscode.window.showInformationMessage(`PyxPic: ${(await loadCatalog()).devices.length} PIC disponibles en los DFP.`);
    }),
    vscode.commands.registerCommand("pyxpic.mcc.packs", managePacks),
    // otra carpeta o .atpack en la configuración: el catálogo se vuelve a leer la próxima vez
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("pyxpic.dfpPath")) {
        catalogPromise = undefined;
        watchPacks();
      }
    }),
    { dispose: () => watchers.forEach((w) => w.close()) },
  );

  // se vigilan las carpetas de packs: pegar o borrar un .atpack vuelve a leer el catálogo y avisa qué cambió
  const watchers = [];
  let watchTimer;
  function watchPacks() {
    watchers.splice(0).forEach((w) => w.close());
    for (const folder of packFolders()) {
      try {
        if (!fs.existsSync(folder) || !fs.statSync(folder).isDirectory()) continue;
        watchers.push(
          fs.watch(folder, { persistent: false }, (event, file) => {
            if (file && !/\.atpack$/i.test(String(file))) return;
            clearTimeout(watchTimer);
            // un .atpack grande tarda en copiarse: se espera a que la huella deje de cambiar
            watchTimer = setTimeout(async () => {
              if (!catalogPromise || catalog.packSignature(packFolders()) === catalogSignature) return;
              const before = new Set((await catalogPromise).packs.map((p) => `${p.pack} ${p.version}`));
              const after = await loadCatalog(true);
              const added = after.packs.filter((p) => !before.has(`${p.pack} ${p.version}`));
              const count = (p) => after.devices.filter((d) => d.pack === p.pack && d.version === p.version);
              const text = added.length
                ? `Se agregó ${added.map((p) => `${p.pack} ${p.version} (${count(p).length} PIC, ${count(p).filter((d) => d.supported).length} configurables)`).join(", ")}.`
                : `Cambiaron los Device Family Packs: ${after.devices.length} PIC disponibles.`;
              void vscode.window.showInformationMessage(`PyxPic: ${text}`);
            }, 1500);
          }),
        );
      } catch {
        // una carpeta que no se puede vigilar (de red, sin permisos): queda la huella al abrir el configurador
      }
    }
  }
  watchPacks();
  // asistente de proyecto tipo MPLAB X: comparte el catálogo de DFP y al terminar puede abrir el configurador
  require("./wizard").register(vscode, context, { loadCatalog, devicesDir: deps.devicesDir, openConfigurator: open, managePacks, packFolders });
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
