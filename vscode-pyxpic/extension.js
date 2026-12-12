"use strict";

const vscode = require("vscode");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const packs = require("./packs");
const mcc = require("./mcc/panel");
const { execFile, spawn } = require("node:child_process");
const language = require("./language");
const project = require("./project");
const modes = require("./projectmode");
const sidebar = require("./sidebar");
const mplabTree = require("./mplabtree");
const k150 = require("./k150");
const configure = require("./configure");
const asmfile = require("./asmfile");
const xc8 = require("./xc8");
const native = require("./native");
const fuses = require("./fuses");
const regs = require("./regs");
const welcome = require("./welcome");
const pinout = require("./pinout");
const resources = require("./resources");
const variables = require("./variables");
const serial = require("./serial");
const extensionVersion = require("./package.json").version;
const { registerSpelling } = require("./spelling");

const welcomeCommands = Object.freeze({
  newProject: "pyxpic.newProject",
  openFile: "pyxpic.openFile",
  openProject: "pyxpic.openProject",
  openExample: "pyxpic.examples",
  check: "pyxpic.check",
  build: "pyxpic.build",
  selectCompiler: "pyxpic.selectCompiler",
  selectDevices: "pyxpic.selectDevices",
  selectPicAs: "pyxpic.selectPicAs",
});

/** Lenguajes de programa de PyxPic: Python (`.py`, detectado como pyxpic al importar el SDK) y PyxPic BASIC (`.bas`). */
const SOURCE_LANGUAGES = ["python", "pyxpic", "pyxpic-basic"];

function activate(context) {
  // canal de salida propio (con marcas de tiempo y niveles: el selector "Log" de la vista Output); los resultados de compilar van aqui tambien
  const output = vscode.window.createOutputChannel("PyxPic", { log: true });
  output.info(`PyxPic ${extensionVersion} activa (VS Code ${vscode.version}, ${process.platform})`);
  const diagnostics = vscode.languages.createDiagnosticCollection("PyxPic");
  const checks = new Map();
  let welcomePanel;
  context.subscriptions.push(output, diagnostics);
  registerSpelling(vscode, context.extensionPath, (message) => output.appendLine(message));

  // Archivo suelto o proyecto (projectmode.js): un archivo abierto con "Abrir archivo" se trata como suelto aunque haya un pyxpic.toml cerca.
  // Con el foco en un panel (Salida al grabar, Terminal, un webview) VS Code deja `activeTextEditor` sin valor: se recuerda el último archivo
  // abierto para que el Pinout, el PIC del grabador y los comandos sigan hablando del programa que se estaba editando.
  let lastFileEditor = vscode.window.activeTextEditor;
  function activeEditor() {
    const current = vscode.window.activeTextEditor;
    if (current) return current;
    return lastFileEditor && lastFileEditor.document && !lastFileEditor.document.isClosed ? lastFileEditor : undefined;
  }
  context.subscriptions.push(vscode.window.onDidChangeActiveTextEditor((editor) => { if (editor && editor.document.uri.scheme === "file") lastFileEditor = editor; }));
  const standalone = new Set();
  const statusBar = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 100);
  statusBar.command = "pyxpic.mode";
  // botones de la barra de estado: siempre visibles, para no tener que abrir la vista de PyxPic
  const buttons = [
    ["$(check) Verificar", "pyxpic.check", "PyxPic: verificar el código (pyxpic check)"],
    ["$(tools) Compilar", "pyxpic.build", "PyxPic: compilar a HEX (pyxpic build)"],
    ["$(zap) Grabar", "pyxpic.buildAndFlash", "PyxPic: compilar y grabar en el PIC con el K150 (PicBrnCraft)"],
    ["$(plug) COM", "pyxpic.k150Port", "PyxPic: elegir el puerto COM del grabador K150 o el simulador"],
    ["$(terminal) Serial", "pyxpic.serial.focus", "PyxPic: abrir la terminal serial"],
    ["$(trash) Limpiar", "pyxpic.clean", "PyxPic: vaciar la carpeta build"],
  ].map(([text, command, tooltip], index) => {
    const item = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 99 - index);
    const key = { "pyxpic.check": "V", "pyxpic.build": "B", "pyxpic.buildAndFlash": "F", "pyxpic.k150Port": "K", "pyxpic.serial.focus": "S", "pyxpic.clean": "C" }[command];
    Object.assign(item, { text, command, tooltip: `${tooltip} · Ctrl+Alt+P ${key}` });
    return item;
  });
  context.subscriptions.push(statusBar, ...buttons);
  buttons.forEach((button) => button.show());
  // el botón COM muestra `COM (puerto/PIC)`: el puerto vigente (ajuste `k150.port` de PicBrnCraft) y el PIC del programa activo (o `k150.chip`)
  const portButton = buttons[3];
  let portToken = 0;
  let sidebarView; // la vista lateral (se registra más abajo)
  async function refreshPort() {
    const token = ++portToken;
    const k150Config = vscode.workspace.getConfiguration("k150");
    const current = await activeProgram().catch(() => undefined);
    if (token !== portToken) return;
    const port = k150Config.get("port");
    const simulate = k150Config.get("simulate");
    const chip = current?.device || k150Config.get("chip");
    // PicBrnCraft muestra su ajuste `k150.chip` en su propio botón: se mantiene igual al PIC del proyecto (ajuste del espacio de trabajo)
    const wanted = k150.chipName(current?.device);
    if (wanted && k150Config.get("chip") !== wanted && vscode.workspace.workspaceFolders?.length) {
      try {
        await k150Config.update("chip", wanted, vscode.ConfigurationTarget.Workspace);
      } catch {
        // sin permiso para escribir el ajuste: el botón de PyxPic sigue mostrando el PIC correcto
      }
    }
    portButton.text = k150.portText(port, chip, simulate);
    sidebarView?.setK150Info(k150.portLabel(port, chip, simulate));
    portButton.tooltip = `Puerto: ${simulate ? "simulador" : port || "lo detecta PicBrnCraft"} · PIC: ${k150.chipName(chip) || "sin declarar"}. PyxPic: elegir o cambiar el puerto COM del grabador K150 o el simulador · Ctrl+Alt+P K`;
  }
  void refreshPort();
  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration((event) => { if (event.affectsConfiguration("k150")) void refreshPort(); }),
    vscode.window.onDidChangeActiveTextEditor(() => void refreshPort()),
  );
  const targetKey = (projectFile) => `pyxpic.target:${projectFile}`;

  function contextFor(document) {
    const file = document.uri.fsPath;
    const projectFile = modes.findProject(file);
    return modes.resolve(file, { standalone: standalone.has(file), target: projectFile && context.workspaceState.get(targetKey(projectFile)) });
  }

  function isSource(document) {
    return document?.uri.scheme === "file" && (SOURCE_LANGUAGES.includes(document.languageId) || isXc8(document));
  }

  async function commandDocument(kind, targetDocument, quiet = false) {
    const current = targetDocument || activeEditor()?.document;
    if (kind === "check" && isSource(current)) return current;
    if (current?.uri.scheme === "file" && standalone.has(current.uri.fsPath)) return current;
    const projectFile = activeProject(current);
    if (!projectFile) return current;
    try {
      const entry = modes.entryFor(projectFile);
      if (!entry) throw new Error("elige un archivo con «Establecer archivo principal…».");
      if (current?.uri.fsPath === entry) return current;
      return await vscode.workspace.openTextDocument(vscode.Uri.file(entry));
    } catch (error) {
      if (!quiet) void vscode.window.showErrorMessage(`PyxPic: no se pudo abrir la entrada de ${projectFile}. ${error.message}`);
      return undefined;
    }
  }

  function refreshStatus() {
    const editor = activeEditor();
    const document = editor && editor.document;
    // el PIC del grabador sigue al perfil de destino también en C y ensamblador (que no tienen el indicador de proyecto)
    void refreshPort();
    if (!document || document.uri.scheme !== "file" || !SOURCE_LANGUAGES.includes(document.languageId)) {
      statusBar.hide();
      return;
    }
    const ctx = contextFor(document);
    statusBar.text = modes.statusText(ctx, ctx.projectFile && path.basename(path.dirname(ctx.projectFile)));
    statusBar.tooltip = modes.statusTooltip(ctx);
    statusBar.show();
  }
  context.subscriptions.push(vscode.window.onDidChangeActiveTextEditor(refreshStatus));
  // un pyxpic.toml que cambia (otro perfil, otro PIC, editado a mano o por «Configurar PIC…») actualiza el PIC del grabador y el pinout
  const projectWatcher = vscode.workspace.createFileSystemWatcher?.("**/pyxpic.toml");
  if (projectWatcher) {
    const onProject = () => { refreshStatus(); pinoutView?.refresh(); };
    context.subscriptions.push(projectWatcher, projectWatcher.onDidChange(onProject), projectWatcher.onDidCreate(onProject), projectWatcher.onDidDelete(onProject));
  }

  /** Un diagnóstico de la CLI como el de VS Code: el error, su causa y su solución en el mensaje, y qué analizador lo encontró en el origen. */
  function toDiagnostic(item) {
    const hasEnd = Number.isInteger(item.endLine) && (item.endLine > item.line || item.endColumn > item.column);
    const range = new vscode.Range(item.line, item.column, hasEnd ? item.endLine : item.line, hasEnd ? item.endColumn : item.column + 1);
    const severity = item.severity === "error" ? vscode.DiagnosticSeverity.Error : vscode.DiagnosticSeverity.Warning;
    const diagnostic = new vscode.Diagnostic(range, language.describeDiagnostic(item), severity);
    diagnostic.code = item.code;
    diagnostic.source = language.diagnosticSource(item);
    return diagnostic;
  }

  /** Ejecuta la CLI con `text` por la entrada estándar (el texto del editor, guardado o no); no lanza. */
  function cliInput(tools, args, cwd, text) {
    return new Promise((resolve) => {
      const child = spawn(tools.executable, args, { cwd });
      let stdout = "";
      let stderr = "";
      child.stdout.on("data", (chunk) => { stdout += chunk; });
      child.stderr.on("data", (chunk) => { stderr += chunk; });
      child.on("error", (error) => resolve({ error, stdout, stderr }));
      child.on("close", (code) => resolve({ error: code ? new Error(`salida ${code}`) : undefined, stdout, stderr }));
      child.stdin.on("error", () => {});
      child.stdin.end(text);
    });
  }

  // El análisis mientras se escribe: el analizador sintáctico y el semántico de la CLI revisan el texto del editor tras una pausa corta, sin guardar.
  const liveTimers = new Map();
  async function liveCheck(document) {
    const config = vscode.workspace.getConfiguration("pyxpic", document.uri);
    if (!config.get("liveCheck", true) || document.uri.scheme !== "file" || !["pyxpic", "pyxpic-basic"].includes(document.languageId)) return;
    const version = document.version;
    const folder = vscode.workspace.getWorkspaceFolder(document.uri);
    const cwd = folder ? folder.uri.fsPath : path.dirname(document.uri.fsPath);
    const tools = language.projectTools(document.uri.fsPath, cwd, config.get("executable", "pyxpic"), config.get("devicesDir", "").trim());
    const args = ["check", "-", "--lang", document.languageId === "pyxpic-basic" ? "bas" : "py", "--format", "json", ...(tools.devices ? ["--devices-dir", tools.devices] : [])];
    const result = await cliInput(tools, args, cwd, document.getText());
    // un resultado de una versión vieja del texto no se muestra
    if (document.isClosed || document.version !== version) return;
    const items = language.diagnosticsFromJson(result.stdout);
    if (items) diagnostics.set(document.uri, items.map(toDiagnostic));
  }
  function scheduleLive(document) {
    const key = document.uri.toString();
    clearTimeout(liveTimers.get(key));
    liveTimers.set(key, setTimeout(() => { liveTimers.delete(key); void liveCheck(document); }, 500));
  }
  context.subscriptions.push({ dispose: () => liveTimers.forEach((timer) => clearTimeout(timer)) });

  /** Ejecuta la CLI y devuelve su salida; no lanza: el código de salida distinto de 0 es parte del resultado. */
  function cli(tools, args, cwd, env) {
    return new Promise((resolve) => {
      const started = Date.now();
      output.debug(`$ ${tools.executable} ${args.join(" ")}  (en ${cwd})`);
      execFile(tools.executable, args, { cwd, maxBuffer: 4 * 1024 * 1024, ...(env ? { env: { ...process.env, ...env } } : {}) }, (error, stdout, stderr) => {
        const how = error ? (error.code === "ENOENT" ? "no se encontró la CLI" : `código ${error.code ?? error.message}`) : "ok";
        (error ? output.warn : output.debug).call(output, `${path.basename(String(tools.executable))} ${args[0] ?? ""}: ${how} (${Date.now() - started} ms)`);
        resolve({ error, stdout: String(stdout), stderr: String(stderr) });
      });
    });
  }

  function detect(document) {
    if (document.languageId === "python" && language.isPyxPic(document.getText())) {
      void vscode.languages.setTextDocumentLanguage(document, "pyxpic");
    }
  }
  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument(detect),
    vscode.workspace.onDidChangeTextDocument((event) => {
      // sin el analisis en vivo, lo que se muestra deja de corresponder al texto en cuanto cambia
      if (!vscode.workspace.getConfiguration("pyxpic", event.document.uri).get("liveCheck", true)) diagnostics.delete(event.document.uri);
      detect(event.document);
      if (event.contentChanges.length) scheduleLive(event.document);
      if (event.contentChanges.length) resourcesView.markStale(event.document.uri.toString());
    }),
    vscode.workspace.onDidCloseTextDocument((document) => { diagnostics.delete(document.uri); checks.delete(document.uri.toString()); }),
    vscode.workspace.onDidSaveTextDocument((document) => {
      if (["pyxpic", "pyxpic-basic"].includes(document.languageId) && vscode.workspace.getConfiguration("pyxpic", document.uri).get("checkOnSave", true)) void run("check", document, true);
      pinoutView.refresh();
    }),
    vscode.languages.registerHoverProvider("pyxpic", {
      provideHover(document, position) {
        const range = document.getWordRangeAtPosition(position);
        const word = range && document.getText(range);
        return word && Object.hasOwn(language.info, word) ? new vscode.Hover(language.info[word]) : undefined;
      },
    }),
    vscode.languages.registerHoverProvider("pyxpic-basic", {
      provideHover(document, position) {
        const range = document.getWordRangeAtPosition(position);
        const word = range && document.getText(range);
        const key = word && word.toLowerCase();
        if (key && Object.hasOwn(language.basicInfo, key)) return new vscode.Hover(language.basicInfo[key]);
        return word && Object.hasOwn(language.info, word.toUpperCase()) ? new vscode.Hover(language.info[word.toUpperCase()]) : undefined;
      },
    }),
    vscode.languages.registerCompletionItemProvider("pyxpic", {
      async provideCompletionItems(document, position) {
        const prefix = document.lineAt(position.line).text.slice(0, position.character);
        // registros y bits del Device Pack del PIC activo (declarado o del perfil)
        if (/regs\s+import|[A-Z]\w*\.\w*$/.test(prefix)) {
          const hardware = await currentHardware();
          const registers = hardware.devicesDir && hardware.detected ? regs.load(hardware.devicesDir, hardware.detected.name) : {};
          const names = regs.completions(prefix, registers);
          if (names) {
            return names.map((name) => {
              const item = new vscode.CompletionItem(name);
              item.detail = `${hardware.detected.name} · pyxpic.regs`;
              return item;
            });
          }
        }
        return language.completions(prefix).map((name) => {
          const item = new vscode.CompletionItem(name);
          item.detail = language.info[name] || "PyxPic";
          return item;
        });
      },
    }, "."),
    vscode.languages.registerCompletionItemProvider("pyxpic-basic", {
      provideCompletionItems(document, position) {
        const prefix = document.lineAt(position.line).text.slice(0, position.character);
        return language.basicCompletions(prefix).map((name) => {
          const item = new vscode.CompletionItem(name);
          item.detail = language.basicInfo[name.toLowerCase()] || language.info[name] || "PyxPic BASIC";
          return item;
        });
      },
    }, "."),
  );
  for (const document of vscode.workspace.textDocuments) detect(document);

  // Fusibles de C (`#pragma config`) y ensamblador (`CONFIG`): solo los del PIC que declara el archivo.
  const fuseDiagnostics = vscode.languages.createDiagnosticCollection("pyxpic-fuses");
  context.subscriptions.push(fuseDiagnostics);
  const fuseSelector = [{ scheme: "file", pattern: "**/*.{c,C,h,s,S,asm,ASM}" }];
  function fuseSettings(document) {
    const kind = xc8.kindOf(document.uri.fsPath);
    const device = kind && xc8Device(document);
    if (!device) return {};
    return { kind, settings: fuses.load(environment(document).tools.devices, device), device };
  }
  function refreshFuses(document) {
    if (document.uri.scheme !== "file" || !xc8.kindOf(document.uri.fsPath)) return;
    const { kind, settings } = fuseSettings(document);
    if (!kind || !settings) return fuseDiagnostics.delete(document.uri);
    fuseDiagnostics.set(document.uri, fuses.check(kind, document.getText(), settings).map((item) => {
      const diagnostic = new vscode.Diagnostic(new vscode.Range(item.line, item.column, item.line, item.column + item.length), item.message, vscode.DiagnosticSeverity.Error);
      diagnostic.source = "PyxPic fusibles";
      return diagnostic;
    }));
  }
  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument(refreshFuses),
    vscode.workspace.onDidChangeTextDocument((event) => refreshFuses(event.document)),
    vscode.workspace.onDidCloseTextDocument((document) => fuseDiagnostics.delete(document.uri)),
    vscode.languages.registerCompletionItemProvider(fuseSelector, {
      provideCompletionItems(document, position) {
        const { kind, settings, device } = fuseSettings(document);
        const found = kind && fuses.completions(kind, document.lineAt(position.line).text.slice(0, position.character), settings);
        if (!found) return undefined;
        const items = (found.names || []).map((name) => Object.assign(new vscode.CompletionItem(name, vscode.CompletionItemKind.Property), { detail: `fusible de PIC${device}` }));
        return items.concat((found.values || []).map(({ name, detail }) => Object.assign(new vscode.CompletionItem(name, vscode.CompletionItemKind.EnumMember), { detail: detail || `${found.setting} de PIC${device}` })));
      },
    }, " ", "="),
  );
  for (const document of vscode.workspace.textDocuments) refreshFuses(document);

  sidebarView = sidebar.register(vscode, context);
  mplabTree.register(vscode, context);
  async function currentHardware() {
    const document = activeEditor()?.document;
    const data = environment(document);
    const declared = document && language.declaredDevice(document.getText());
    const sourceDevice = pinout.detectedDevice(declared);
    if (sourceDevice) return { devicesDir: data.tools.devices, detected: sourceDevice };
    if (document?.uri.scheme === "file") {
      const projectContext = contextFor(document);
      if (projectContext.projectFile) {
        try {
          const report = await projectReport(projectContext.projectFile, projectContext.target);
          const projectDevice = pinout.detectedDevice(undefined, report, projectContext.target);
          if (projectDevice) return { devicesDir: data.tools.devices, detected: projectDevice };
          return { devicesDir: data.tools.devices, notice: "El proyecto no tiene un perfil de destino inequívoco." };
        } catch (error) {
          if (error instanceof Error) return { devicesDir: data.tools.devices, notice: `No se pudo leer el perfil del proyecto: ${error.message}` };
          throw error;
        }
      }
    }
    return { devicesDir: data.tools.devices };
  }
  const pinoutView = pinout.register(vscode, context, currentHardware, require("./pinout-dfp").create(vscode, context));
  // la lista de variables de un .bas (como la del IDE de PICAXE): la CLI (`pyxpic vars`) lee el texto del editor, guardado o no
  const basicDocument = () => {
    const document = activeEditor()?.document;
    return document && document.languageId === "pyxpic-basic" ? document : undefined;
  };
  const variablesView = variables.register(
    vscode,
    context,
    () => {
      const document = basicDocument();
      return document ? { file: path.basename(document.uri.fsPath || document.fileName), text: document.getText() } : undefined;
    },
    (text) => {
      const document = basicDocument();
      const config = vscode.workspace.getConfiguration("pyxpic", document?.uri);
      const folder = document && vscode.workspace.getWorkspaceFolder(document.uri);
      const cwd = folder ? folder.uri.fsPath : document ? path.dirname(document.uri.fsPath) : process.cwd();
      const tools = language.projectTools(document?.uri.fsPath || cwd, cwd, config.get("executable", "pyxpic"), config.get("devicesDir", "").trim());
      return new Promise((resolve) => {
        const child = spawn(tools.executable, ["vars", "-", "--format", "json"], { cwd });
        let stdout = "";
        let stderr = "";
        child.stdout.on("data", (chunk) => { stdout += chunk; });
        child.stderr.on("data", (chunk) => { stderr += chunk; });
        child.on("error", (error) => resolve({ error, stdout, stderr }));
        child.on("close", (code) => resolve({ error: code ? new Error(`salida ${code}`) : undefined, stdout, stderr }));
        child.stdin.on("error", () => {});
        child.stdin.end(text);
      });
    },
  );
  const showVariables = () => { void vscode.commands.executeCommand("setContext", "pyxpic.basicActive", Boolean(basicDocument())); variablesView.refresh(); };
  context.subscriptions.push(
    vscode.window.onDidChangeActiveTextEditor(showVariables),
    vscode.workspace.onDidChangeTextDocument((event) => { if (event.document === basicDocument() && event.contentChanges.length) variablesView.schedule(); }),
    vscode.commands.registerCommand("pyxpic.revealLine", async (line) => {
      const editor = activeEditor();
      if (!editor || !Number.isInteger(line)) return;
      const position = new vscode.Position(Math.max(0, line - 1), 0);
      editor.selection = new vscode.Selection(position, position);
      editor.revealRange(new vscode.Range(position, position), vscode.TextEditorRevealType.InCenter);
    }),
  );
  showVariables();
  const resourcesView = resources.register(
    vscode,
    context,
    async () => {
      const document = activeEditor()?.document;
      const hardware = await currentHardware();
      return {
        devicesDir: hardware.devicesDir,
        deviceName: hardware.detected?.name,
        fileKey: document?.uri.toString(),
        source: document?.getText() || "",
      };
    },
    // la medicion: `pyxpic memory --format json` del archivo activo, con el mismo perfil y dispositivo que `build` (la CLI es la unica fuente de los numeros)
    async () => {
      const document = activeEditor()?.document;
      if (!document || document.uri.scheme !== "file" || !SOURCE_LANGUAGES.includes(document.languageId)) return { error: new Error("sin archivo"), stdout: "", stderr: "" };
      const ctx = contextFor(document);
      const config = vscode.workspace.getConfiguration("pyxpic", document.uri);
      const folder = vscode.workspace.getWorkspaceFolder(document.uri);
      const cwd = ctx.mode === "project" ? path.dirname(ctx.projectFile) : folder ? folder.uri.fsPath : path.dirname(document.uri.fsPath);
      const tools = language.projectTools(document.uri.fsPath, folder ? folder.uri.fsPath : path.dirname(document.uri.fsPath), config.get("executable", "pyxpic"), config.get("devicesDir", "").trim());
      return cli(tools, [...modes.invocation("memory", ctx, { devices: tools.devices }), "--format", "json"], cwd);
    },
  );
  // la terminal serial: `pyxpic monitor` (la CLI abre el puerto; la extension solo lee sus eventos)
  const serialTools = () => {
    const document = activeEditor()?.document;
    const config = vscode.workspace.getConfiguration("pyxpic", document?.uri);
    const folder = document && vscode.workspace.getWorkspaceFolder(document.uri);
    const cwd = folder ? folder.uri.fsPath : document ? path.dirname(document.uri.fsPath) : process.cwd();
    return { cwd, tools: language.projectTools(document?.uri.fsPath || cwd, cwd, config.get("executable", "pyxpic"), config.get("devicesDir", "").trim()) };
  };
  serial.register(vscode, context, {
    listPorts: () => { const { cwd, tools } = serialTools(); return cli(tools, ["monitor", "--list", "--format", "json"], cwd); },
    spawn: (args) => {
      const { cwd, tools } = serialTools();
      output.info(`Terminal serial: ${tools.executable} ${args.join(" ")}`);
      return spawn(tools.executable, tools.devices && args.includes("--sim") ? [...args, "--devices-dir", tools.devices] : args, { cwd });
    },
    activeSource: () => {
      const document = activeEditor()?.document;
      return document && document.uri.scheme === "file" && SOURCE_LANGUAGES.includes(document.languageId) ? document.uri.fsPath : undefined;
    },
  });
  refreshStatus();

  // Limpiar solo borra los .hex que PyxPic dijo haber generado (el resumen de `pyxpic build`), nunca rutas adivinadas.
  const BUILT = "pyxpic.builtFiles";
  const builtFiles = () => (context.workspaceState.get(BUILT) || []).filter((file) => typeof file === "string" && file.toLowerCase().endsWith(".hex"));
  async function rememberBuilt(file) {
    const resolved = path.resolve(file);
    await context.workspaceState.update(BUILT, [...new Set([...builtFiles(), resolved])]);
  }

  // Limpiar vacía las carpetas `build` del proyecto (las de las carpetas abiertas y la del archivo activo): todo lo que contienen, no solo
  // los .hex. Solo cuenta una carpeta llamada exactamente `build` y que no sea un enlace; los .hex que PyxPic recuerda fuera de ella también se borran.
  function buildDirs() {
    const roots = (vscode.workspace.workspaceFolders || []).map((folder) => folder.uri.fsPath);
    const doc = activeEditor()?.document;
    if (doc && doc.uri.scheme === "file") roots.push(path.dirname(doc.uri.fsPath));
    const dirs = new Set();
    for (const root of roots) {
      const dir = path.join(root, "build");
      try {
        const stat = fs.lstatSync(dir);
        if (stat.isDirectory() && !stat.isSymbolicLink()) dirs.add(path.resolve(dir));
      } catch {
        // sin carpeta build
      }
    }
    return [...dirs];
  }

  async function clean() {
    const known = builtFiles();
    const dirs = buildDirs();
    const inBuild = (file) => dirs.some((dir) => path.resolve(file).toLowerCase().startsWith(dir.toLowerCase() + path.sep));
    const targets = [];
    for (const dir of dirs) for (const entry of fs.readdirSync(dir)) targets.push(path.join(dir, entry));
    for (const file of known) if (fs.existsSync(file) && !inBuild(file)) targets.push(file);
    if (targets.length === 0) {
      if (known.length) await context.workspaceState.update(BUILT, []);
      void vscode.window.showInformationMessage("PyxPic: no hay nada que limpiar en build\.");
      return;
    }
    const shown = targets.slice(0, 40).join(String.fromCharCode(10)) + (targets.length > 40 ? String.fromCharCode(10) + `… y ${targets.length - 40} más` : "");
    const choice = await vscode.window.showWarningMessage(`PyxPic: se borrará todo el contenido de build (${targets.length} elemento(s)).`, { modal: true, detail: shown }, "Limpiar");
    if (choice !== "Limpiar") return;
    const failed = [];
    for (const target of targets) {
      try {
        fs.rmSync(target, { recursive: true, force: true });
      } catch (error) {
        failed.push(`${target}: ${error.message}`);
      }
    }
    await context.workspaceState.update(BUILT, known.filter((file) => fs.existsSync(file)));
    output.clear();
    output.appendLine(`PyxPic clean: ${targets.length - failed.length} elemento(s) borrados${failed.length ? `, ${failed.length} con error` : ""}`);
    targets.filter((target) => !failed.some((line) => line.startsWith(`${target}:`))).forEach((target) => output.appendLine(`  borrado ${target}`));
    failed.forEach((line) => output.appendLine(`  no se pudo borrar ${line}`));
    void vscode.window.showInformationMessage(failed.length ? "PyxPic: no se pudieron borrar todos los elementos. Consulta la salida PyxPic." : `PyxPic: limpieza terminada (${targets.length} elemento(s)).`);
  }

  async function run(kind, targetDocument, quiet = false) {
    if (!vscode.workspace.isTrusted) {
      if (!quiet) void vscode.window.showErrorMessage("PyxPic necesita un espacio de trabajo de confianza para ejecutar el compilador.");
      return;
    }
    const document = await commandDocument(kind, targetDocument);
    if (!document) {
      if (!quiet && !activeProject()) void vscode.window.showErrorMessage("Abre un proyecto PyxPic o un archivo de código fuente.");
      return;
    }
    const ctx = contextFor(document);
    if (kind === "build" && ctx.projectFile) {
      const sources = (vscode.workspace.textDocuments || []).filter((open) => open.isDirty && (isSource(open) || /\.h$/i.test(open.uri.fsPath)) && open.uri.scheme === "file" && modes.findProject(open.uri.fsPath) === ctx.projectFile);
      for (const source of sources) if (!(await source.save())) return;
    }
    if (isXc8(document)) {
      if (kind === "build") return buildXc8(document);
      if (!quiet) void vscode.window.showInformationMessage("PyxPic: para C y ensamblador usa «Compilar»; los errores salen al compilar con XC8.");
      return;
    }
    if (!document || document.uri.scheme !== "file" || !SOURCE_LANGUAGES.includes(document.languageId)) {
      void vscode.window.showErrorMessage("Abre un programa (Python, BASIC, C o ensamblador PIC-AS) antes de continuar.");
      return;
    }
    if (document.isDirty && !(await document.save())) return;
    const file = document.uri.fsPath;
    const version = document.version;
    // un archivo suelto pregunta dónde guardar el .hex; un proyecto usa la salida de su perfil y no pregunta nada
    let saveTo;
    if (kind === "build" && ctx.mode === "file") {
      const suggested = vscode.Uri.file(path.join(path.dirname(file), `${path.parse(file).name}.hex`));
      const target = await vscode.window.showSaveDialog({ defaultUri: suggested, filters: { "Intel HEX": ["hex"] }, saveLabel: "Compilar" });
      if (!target) return;
      saveTo = target.fsPath;
    }
    const config = vscode.workspace.getConfiguration("pyxpic", document.uri);
    const folder = vscode.workspace.getWorkspaceFolder(document.uri);
    const cwd = ctx.mode === "project" ? path.dirname(ctx.projectFile) : folder ? folder.uri.fsPath : path.dirname(file);
    const tools = language.projectTools(file, folder ? folder.uri.fsPath : path.dirname(file), config.get("executable", "pyxpic"), config.get("devicesDir", "").trim());
    const fallbackMain = kind === "build" && ctx.projectFile && !modes.declaredMain(fs.readFileSync(ctx.projectFile, "utf8"));
    const args = modes.invocation(kind, ctx, { output: saveTo, devices: tools.devices, fallbackMain });
    const key = document.uri.toString();
    const request = Symbol();
    checks.set(key, request);
    output.clear();
    output.appendLine(`PyxPic ${kind}: ${file}`);
    output.appendLine(ctx.mode === "project" ? `Proyecto: ${ctx.projectFile}${ctx.target ? ` (perfil ${ctx.target})` : ""}` : "Archivo suelto");
    // al comprobar o compilar se abre y se selecciona el panel Salida (canal PyxPic) sin quitar el foco del editor
    if (!quiet) output.show(true);
    let finish;
    const finished = new Promise((resolve) => { finish = resolve; });
    execFile(tools.executable, args, { cwd, maxBuffer: 4 * 1024 * 1024 }, async (error, stdout, stderr) => {
      const built = !error && kind === "build" ? modes.outputFile(stdout) : undefined;
      const hex = built && path.resolve(cwd, built);
      if (hex) void context.workspaceState.update(hexKey(file, ctx), hex);
      if (stdout) output.append(stdout);
      if (stderr) output.append(stderr);
      if (!error) void resourcesView.measure();
      if (!quiet) output.show(true);
      if (checks.get(key) === request && document.version === version && !document.isClosed) {
        diagnostics.set(document.uri, language.diagnostics(`${stdout}\n${stderr}`, file).map(toDiagnostic));
      }
      let asm;
      if (hex) {
        asm = await asmfile.write(hex, asmfile.builtDevice(stdout), (a) => cli(tools, a, cwd), tools.devices);
        output.appendLine(asm.file ? `  Ensamblador:   ${asm.file}` : `No se generó el .S: ${asm.reason}`);
      }
      finish(hex);
      if (error) {
        output.appendLine(`\nNo se completó: ${error.message}`);
        if (!quiet) void vscode.window.showErrorMessage("PyxPic no pudo completar la operación. Consulta la salida PyxPic y la ruta del ejecutable.");
      } else if (!quiet) {
        if (built) void rememberBuilt(built);
        void vscode.window.showInformationMessage(kind === "build" ? `PyxPic: compilación terminada${hex ? `: ${hex}${asm?.file ? ` y ${path.basename(asm.file)}` : ""}` : ""}.` : "PyxPic: comprobación terminada.");
      }
    });
    // Envuelto en un objeto: quien compila para grabar espera `done`; los botones de compilar no esperan a la CLI.
    return { done: finished };
  }

  /** Un archivo local de C o ensamblador, que compilan XC8 y PIC-AS y no PyxPic. */
  function isXc8(document) {
    return Boolean(document && document.uri.scheme === "file" && !SOURCE_LANGUAGES.includes(document.languageId) && xc8.kindOf(document.uri.fsPath));
  }

  /** Los documentos que tienen errores de la ultima compilacion nativa (para limpiarlos en la siguiente). */
  const nativeDiagnosed = new Set();
  function deviceKey(file) {
    return `pyxpic.device:${file}`;
  }

  /** El PIC de un archivo: el que declara o el que se eligió antes. */
  /** El PIC de un C o ensamblador: lo que declara el archivo, si no el perfil del proyecto (pyxpic.toml), si no el que se recordó. */
  async function xc8DeviceResolved(document) {
    const file = document.uri.fsPath;
    const declared = xc8.declaredDevice(file, document.getText());
    if (declared) return declared;
    const ctx = contextFor(document);
    const report = ctx.projectFile ? await projectReport(ctx.projectFile).catch(() => undefined) : undefined;
    const target = report && report.targets.find((t) => t.name === (ctx.target || report.defaultTarget || (report.targets.length === 1 ? report.targets[0].name : undefined)));
    const profile = target && xc8.chipName(target.device);
    if (profile) {
      // lo recordado (p. ej. el 16F887 que proponía el diálogo) no debe tapar al perfil
      if (context.workspaceState.get(deviceKey(file)) !== profile) await context.workspaceState.update(deviceKey(file), profile);
      return profile;
    }
    return context.workspaceState.get(deviceKey(file));
  }
  function xc8Device(document) {
    const file = document.uri.fsPath;
    return xc8.declaredDevice(file, document.getText()) || context.workspaceState.get(deviceKey(file));
  }

  async function buildXc8(document) {
    const done = (hex) => ({ done: Promise.resolve(hex) });
    if (document.isDirty && !(await document.save())) return done();
    const file = document.uri.fsPath;
    const config = vscode.workspace.getConfiguration("pyxpic", document.uri);
    let compiler = config.get("cAsmCompiler", "pyxpic");
    const installed = compiler === "pyxpic" ? undefined : xc8.findToolchain(config.get("picAsPath", "") || undefined);
    if (compiler === "ask") {
      // sin XC8 instalado no hay nada que elegir
      if (!installed) compiler = "pyxpic";
      else {
        const choice = await vscode.window.showQuickPick([
          { label: "PyxPic", description: "compilador propio", value: "pyxpic" },
          { label: "XC8 / PIC-AS", description: "Microchip", detail: `Argumentos (pyxpic.xc8Options): ${(config.get("xc8Options", []) || []).join(" ") || "ninguno"}`, value: "xc8" },
        ], { title: `Compilar ${path.basename(file)} con…` });
        if (!choice) return done();
        compiler = choice.value;
      }
    }
    const viaXc8 = compiler === "xc8";
    const tools = viaXc8 ? installed : undefined;
    if (viaXc8 && !tools) {
      void vscode.window.showErrorMessage("PyxPic: no se encontró XC8. Instálalo desde Microchip, añade su carpeta bin al PATH o usa «Seleccionar PIC-AS».");
      return done();
    }
    let device = await xc8DeviceResolved(document);
    if (!device) {
      const answer = await vscode.window.showInputBox({
        title: `PIC de ${path.basename(file)}`,
        prompt: "El archivo no lo declara (en C puedes escribir // PIC: 16F887)",
        value: "16F887",
        validateInput: (value) => (xc8.chipName(value) ? undefined : "Escribe el nombre del PIC, por ejemplo 16F887"),
      });
      device = xc8.chipName(answer);
      if (!device) return done();
      await context.workspaceState.update(deviceKey(file), device);
    }
    let dfp;
    if (viaXc8) {
      try {
        dfp = await xc8.resolveDfp(device, config.get("dfpPath", "") || undefined, path.join(context.globalStorageUri.fsPath, "dfp"));
      } catch (error) {
        void vscode.window.showErrorMessage(`PyxPic: ${error.message}`);
        return done();
      }
    }
    if (viaXc8 && !dfp) {
      const family = xc8.dfpFamily(device);
      void vscode.window.showErrorMessage(
        `PyxPic: no hay un Device Family Pack de Microchip para el PIC${device}. Descarga ${family} (.atpack) y déjalo en ${path.join(os.homedir(), ".mchp_packs")}, o indica pyxpic.dfpPath.`,
        "Descargar DFP",
      ).then((choice) => { if (choice) void vscode.commands.executeCommand("pyxpic.downloadDfp"); });
      return done();
    }
    output.clear();
    output.appendLine(`${viaXc8 ? "XC8" : "PyxPic"} build: ${file} (PIC${device})`);
    output.show(true);
    let result;
    let nativeEnv;
    if (viaXc8) {
      result = await xc8.build({ file, text: document.getText(), device, tools, dfp, extra: config.get("xc8Options", []) || [] });
      diagnostics.set(document.uri, xc8.diagnostics(result.output, file).map((item) => toDiagnostic({ ...item, code: "XC8" })));
    } else {
      // El compilador propio de PyxPic: sin XC8, PIC-AS ni MPLAB X.
      nativeEnv = environment(document);
      const devicesArgs = nativeEnv.tools.devices ? ["--devices-dir", nativeEnv.tools.devices] : [];
      result = await native.build({ file, text: document.getText(), device, extra: [...devicesArgs, ...(config.get("nativeOptions", []) || [])] }, (args, cwd) => cli(nativeEnv.tools, args, cwd));
      result.warnings = [];
      // un proyecto de varios .c da errores en cada archivo: cada uno en su propio documento
      for (const uri of nativeDiagnosed) diagnostics.delete(uri);
      nativeDiagnosed.clear();
      diagnostics.delete(document.uri);
      for (const [other, items] of native.diagnosticsByFile(result.output, path.dirname(file))) {
        const uri = vscode.Uri.file(other);
        diagnostics.set(uri, items.map(toDiagnostic));
        nativeDiagnosed.add(uri);
      }
    }
    if (!viaXc8 && result.ok && nativeEnv) {
      const generated = await asmfile.write(result.hex, asmfile.builtDevice(result.output) || device, (args, cwd) => cli(nativeEnv.tools, args, cwd), nativeEnv.tools.devices);
      if (generated.file) result.asm = generated.file;
      else if (generated.reason) result.warnings.push(generated.reason);
    }
    output.append(result.output);
    if (!result.ok) {
      void vscode.window.showErrorMessage(`PyxPic: ${viaXc8 ? "XC8" : "el compilador"} no pudo compilar. Consulta Problemas y la salida PyxPic.`);
      return done();
    }
    result.warnings.forEach((warning) => output.appendLine(`Aviso: ${warning}`));
    output.appendLine(`  Archivo:       ${result.hex}`);
    if (result.asm) output.appendLine(`  Ensamblador:   ${result.asm}`);
    await rememberBuilt(result.hex);
    await context.workspaceState.update(hexKey(file, {}), result.hex);
    const message = `PyxPic: compilación terminada: ${result.hex}${result.warnings.length ? ` (${result.warnings[0]})` : ""}`;
    void (result.warnings.length ? vscode.window.showWarningMessage(message) : vscode.window.showInformationMessage(message));
    return done(result.hex);
  }

  /** El último .hex compilado de un programa se recuerda por archivo y perfil. */
  function hexKey(file, ctx) {
    return `pyxpic.hex:${ctx.target || ""}:${file}`;
  }

  /** El programa activo para el grabador: su PIC (declarado o el del perfil), su último .hex y cómo compilarlo. */
  /** El programa activo; si el usuario fijó el chip del grabador a mano, ese manda sobre el PIC del proyecto (`autoDevice`). */
  async function activeProgram() {
    const program = await activeProgramAuto();
    const override = context.workspaceState.get(k150.CHIP_OVERRIDE_KEY);
    return program && { ...program, autoDevice: program.device, device: override ? `PIC${override}` : program.device };
  }
  async function activeProgramAuto() {
    const document = await commandDocument("build", undefined, true);
    if (isXc8(document)) {
      const device = await xc8DeviceResolved(document);
      return {
        uri: document.uri,
        device,
        hex: context.workspaceState.get(hexKey(document.uri.fsPath, {})),
        build: async () => (await run("build", document))?.done,
      };
    }
    if (!document || document.uri.scheme !== "file" || !SOURCE_LANGUAGES.includes(document.languageId)) return undefined;
    const ctx = contextFor(document);
    let device = language.declaredDevice(document.getText());
    if (ctx.mode === "project") {
      // En un proyecto manda el perfil de destino, que es con lo que se compila.
      const report = await projectReport(ctx.projectFile).catch(() => undefined); // si falla, la compilación dirá por qué
      const target = report && report.targets.find((t) => t.name === (ctx.target || report.defaultTarget || report.targets[0]?.name));
      device = target ? target.device : undefined;
    }
    return {
      uri: document.uri,
      device,
      hex: context.workspaceState.get(hexKey(document.uri.fsPath, ctx)),
      build: async () => (await run("build", document))?.done,
    };
  }
  k150.register(vscode, context, { program: activeProgram, onPort: refreshPort });
  packs.register(vscode, context, {
    devicesDir: () => environment(activeEditor()?.document).tools.devices,
    configuredDfp: () => vscode.workspace.getConfiguration("pyxpic").get("dfpPath", "") || undefined,
    executable: () => environment(activeEditor()?.document).tools.executable,
  });
  // el CLI genera al vuelo el Device Pack de un PIC que no tiene carpeta en devices/ desde los .atpack de estas carpetas
  const syncDfpFolders = () => {
    const configured = vscode.workspace.getConfiguration("pyxpic").get("dfpPath", "") || undefined;
    const folders = require("./mcc/catalog").defaultFolders(configured).filter((f) => fs.existsSync(f));
    if (folders.length) process.env.PYXPIC_DFP = folders.join(path.delimiter);
    else delete process.env.PYXPIC_DFP;
  };
  syncDfpFolders();
  context.subscriptions.push(vscode.workspace.onDidChangeConfiguration((e) => { if (e.affectsConfiguration("pyxpic.dfpPath")) syncDfpFolders(); if (e.affectsConfiguration("pyxpic.dfpPath") || e.affectsConfiguration("pyxpic.dfpDisabled")) pinoutView.refresh(); }));
  // Code Configurator (tipo MCC): reloj, fusibles, patas y periféricos de forma visual; genera mcc_generated_files/
  mcc.register(vscode, context, { devicesDir: () => environment(activeEditor()?.document).tools.devices });

  async function examples() {
    const files = await vscode.workspace.findFiles("**/examples/**/*.{py,bas,s}", "**/{target,node_modules}/**", 200);
    if (!files.length) {
      void vscode.window.showInformationMessage("No se encontraron ejemplos. Abre la carpeta del repositorio PyxPic.");
      return;
    }
    const items = files.map((uri) => ({ label: vscode.workspace.asRelativePath(uri), uri }));
    const selected = await vscode.window.showQuickPick(items, { placeHolder: "Selecciona un ejemplo PyxPic" });
    if (selected) await vscode.window.showTextDocument(selected.uri);
  }

  function environment(document) {
    const uri = document && document.uri.scheme === "file" ? document.uri : undefined;
    const folder = uri && vscode.workspace.getWorkspaceFolder(uri);
    const cwd = folder ? folder.uri.fsPath : uri ? path.dirname(uri.fsPath) : vscode.workspace.workspaceFolders?.[0]?.uri.fsPath || process.cwd();
    const config = vscode.workspace.getConfiguration("pyxpic", uri);
    const tools = language.projectTools(uri?.fsPath || cwd, cwd, config.get("executable", "pyxpic"), config.get("devicesDir", "").trim());
    const exists = (value) => value && require("node:fs").existsSync(value);
    const packs = exists(tools.devices) ? require("node:fs").readdirSync(tools.devices).filter((dir) => exists(path.join(tools.devices, dir, "device.json"))) : [];
    const packsReady = packs.length > 0;
    const picAs = config.get("picAsPath", "");
    return {
      tools,
      rows: [
        { name: "Compilador PyxPic", value: tools.executable, detail: exists(tools.executable) ? "Ejecutable encontrado y listo para comprobar o compilar." : "Selecciona el ejecutable compilado o instala PyxPic en PATH.", state: exists(tools.executable) ? "Listo" : "Falta configurar", kind: exists(tools.executable) ? "ready" : "warning", action: "Elegir compilador", command: "selectCompiler" },
        { name: "Device Packs", value: tools.devices || "Búsqueda predeterminada", detail: packsReady ? `Disponibles: ${packs.map((p) => p.toUpperCase()).join(", ")}.` : "Selecciona la carpeta devices que contiene los Device Packs.", state: packsReady ? "Listo" : "Falta configurar", kind: packsReady ? "ready" : "warning", action: "Elegir carpeta", command: "selectDevices" },
        { name: "PIC-AS de XC8", value: picAs || "Sin configurar", detail: picAs ? "Se usa para compilar C y ensamblador." : "Opcional: solo para C y ensamblador. Se busca XC8 en el PATH.", state: picAs ? "Registrado" : "Opcional", kind: picAs ? "ready" : "warning", action: "Elegir PIC-AS", command: "selectPicAs" },
        { name: "Espacio de trabajo", value: vscode.workspace.isTrusted ? "Confiable" : "Modo restringido", detail: vscode.workspace.isTrusted ? "La extensión puede compilar y crear proyectos." : "Confía en la carpeta para habilitar compilación y creación de proyectos.", state: vscode.workspace.isTrusted ? "Listo" : "Requiere confianza", kind: vscode.workspace.isTrusted ? "ready" : "warning", action: "", command: "" },
      ],
      projectText: folder ? `Carpeta actual: ${folder.name}.` : "Elige una carpeta de proyecto o crea una nueva para empezar.",
      device: document ? language.declaredDevice(document.getText()) || "No se detectó un dispositivo declarado en el archivo activo." : "Abre un archivo PyxPic para detectar el dispositivo.",
    };
  }

  function renderWelcome() {
    if (!welcomePanel) return;
    const document = activeEditor() && activeEditor().document;
    const data = environment(document);
    welcomePanel.webview.html = welcome.html(welcomePanel.webview, context.extensionUri, { tools: data.rows, projectText: data.projectText, device: data.device });
  }

  /** La pantalla de arranque: una barra de carga mientras se comprueba el entorno paso a paso, y despues el panel de inicio. */
  async function loadWelcome() {
    const panel = welcomePanel;
    if (!panel) return;
    panel.webview.html = welcome.loadingHtml(panel.webview, context.extensionUri);
    const document = activeEditor() && activeEditor().document;
    const total = welcome.STEPS.length;
    const tick = async (done, label) => {
      if (welcomePanel !== panel) return false;
      await panel.webview.postMessage({ progress: (done / total) * 100, label });
      await new Promise((resolve) => setTimeout(resolve, 120));
      return welcomePanel === panel;
    };
    // cada paso hace su comprobacion de verdad (la CLI se ejecuta, los packs se leen) antes de avanzar la barra
    if (!(await tick(0, welcome.STEPS[0]))) return;
    const env = environment(document);
    const cliResult = await cli(env.tools, ["devices", "--format", "json", ...(env.tools.devices ? ["--devices-dir", env.tools.devices] : [])], env.tools.cwd || process.cwd());
    if (!(await tick(1, welcome.STEPS[1]))) return;
    require("node:fs").existsSync(env.tools.devices || "");
    if (!(await tick(2, welcome.STEPS[2]))) return;
    xc8.findToolchain(vscode.workspace.getConfiguration("pyxpic").get("picAsPath", "") || undefined);
    if (!(await tick(3, welcome.STEPS[3]))) return;
    void cliResult;
    if (!(await tick(4, "Listo"))) return;
    renderWelcome();
  }

  function openWelcome() {
    if (welcomePanel) {
      welcomePanel.reveal(vscode.ViewColumn.Active);
      renderWelcome();
      return;
    }
    welcomePanel = vscode.window.createWebviewPanel("pyxpic.welcome", "PyxPic: Inicio", vscode.ViewColumn.Active, { enableScripts: true, localResourceRoots: [vscode.Uri.joinPath(context.extensionUri, "media")] });
    welcomePanel.onDidDispose(() => { welcomePanel = undefined; }, undefined, context.subscriptions);
    void loadWelcome();
    welcomePanel.webview.onDidReceiveMessage(async (message) => {
      const command = message && message.command;
      if (command === "refresh") renderWelcome();
      else if (Object.hasOwn(welcomeCommands, command)) await vscode.commands.executeCommand(welcomeCommands[command]);
      renderWelcome();
    }, undefined, context.subscriptions);
  }

  async function newProject() {
    if (!vscode.workspace.isTrusted) {
      void vscode.window.showErrorMessage("PyxPic necesita un espacio de trabajo de confianza para crear un proyecto.");
      return;
    }
    const { tools } = toolsFor(vscode.workspace.workspaceFolders?.[0]?.uri.fsPath || process.cwd());
    // un proyecto de verdad: `pyxpic init` escribe pyxpic.toml (dispositivo, reloj y salida) y un main.py de partida valido
    const init = async (dir, name, device, clock, lang) => {
      // sin --language para Python: sirve también una CLI anterior
      const result = await cli(tools, ["init", dir, "--name", name, "--device", device, "--clock", clock, ...(lang !== "python" ? ["--language", lang] : []), ...(tools.devices ? ["--devices-dir", tools.devices] : [])], dir);
      output.clear();
      output.append(`${result.stdout}${result.stderr}`);
      if (result.error) {
        output.show(true);
        throw new Error(result.stderr.trim().split("\n")[0] || "pyxpic init fallo");
      }
    };
    let devices;
    try {
      devices = await deviceList(tools, vscode.workspace.workspaceFolders?.[0]?.uri.fsPath || process.cwd());
    } catch (error) {
      void vscode.window.showErrorMessage(`PyxPic no pudo listar los PIC disponibles: ${error.message}`);
      return;
    }
    const created = await project.create(vscode, init, devices);
    if (!created) return;
    const action = await vscode.window.showInformationMessage(`Proyecto ${project.projectName(created.root)} creado para ${created.device}.`, "Abrir proyecto");
    if (action === "Abrir proyecto") await vscode.commands.executeCommand("vscode.openFolder", created.root, true);
    else await vscode.window.showTextDocument(created.main);
  }

  /** `pyxpic devices --format json`: los PIC que el compilador conoce, con sus relojes. */
  async function deviceList(tools, cwd) {
    const result = await cli(tools, ["devices", "--format", "json", ...(tools.devices ? ["--devices-dir", tools.devices] : [])], cwd);
    try {
      return JSON.parse(result.stdout).devices;
    } catch {
      throw new Error((result.stderr || "la CLI no devolvio la lista (actualiza el compilador)").trim().split("\n")[0]);
    }
  }

  /** Asistente «Cambiar de PIC»: la CLI compila en memoria primero (--dry-run) y solo despues de confirmar escribe el programa y el perfil. */
  /** El asistente "Configurar PIC": chip, reloj y ajustes, sin editar pyxpic.toml a mano. */
  async function retarget() {
    if (!vscode.workspace.isTrusted) {
      void vscode.window.showErrorMessage("PyxPic necesita un espacio de trabajo de confianza para cambiar el proyecto.");
      return;
    }
    const document = activeEditor()?.document;
    const isSource = document && document.uri.scheme === "file" && SOURCE_LANGUAGES.includes(document.languageId);
    // un programa sin proyecto se configura creando su pyxpic.toml; nunca se cambia el proyecto de otro programa
    const ownProject = isSource ? modes.findProject(document.uri.fsPath) : undefined;
    const source = isSource && !ownProject ? document.uri.fsPath : undefined;
    const projectFile = source ? path.join(path.dirname(source), modes.PROJECT_FILE) : ownProject || activeProject();
    if (!projectFile) {
      void vscode.window.showErrorMessage("Abre el programa (Python o BASIC) o el proyecto que quieres configurar.");
      return;
    }
    const folder = path.dirname(projectFile);
    if (vscode.workspace.textDocuments.some((d) => d.isDirty && d.uri.scheme === "file" && d.uri.fsPath.startsWith(folder + path.sep))) {
      void vscode.window.showErrorMessage("Guarda los cambios del proyecto antes de configurar el PIC.");
      return;
    }
    const { tools } = toolsFor(projectFile);
    const devicesArgs = tools.devices ? ["--devices-dir", tools.devices] : [];
    let report;
    let targetName;
    let current;
    let devices;
    try {
      if (!source) {
        report = await projectReport(projectFile);
        const selected = context.workspaceState.get(targetKey(projectFile));
        current = report.targets.find((t) => t.name === selected) || report.targets.find((t) => t.name === report.defaultTarget) || report.targets[0];
        if (!current) throw new Error("el proyecto no define perfiles de destino");
        targetName = current.name;
      }
      devices = await deviceList(tools, folder);
    } catch (error) {
      void vscode.window.showErrorMessage(`PyxPic no pudo preparar la configuración: ${error.message}`);
      return;
    }
    const main = source || report.main;
    const text = main && fs.existsSync(main) ? fs.readFileSync(main, "utf8") : "";
    const declared = language.declaredDevice(text);
    const oldDevice = current?.device || declared;
    const fixedClock = configure.declaresClock(text);

    const chosen = await project.chooseTarget(vscode, devices, oldDevice, { fixedClock });
    if (!chosen) return;
    const before = current?.config || {};
    const devicesDir = tools.devices || report?.devicesDir;
    const fields = configure.readFields(devicesDir, chosen.device);
    // los ajustes que el chip nuevo no tiene se quitan del perfil
    const kept = fields ? Object.fromEntries(Object.entries(before).filter(([name]) => name === "FOSC" || fields.some((f) => f.name === name))) : before;
    let after = kept;
    if (fields) {
      const values = await configure.chooseConfig(vscode, fields, chosen.device, kept);
      if (!values) return;
      after = kept.FOSC !== undefined ? { ...values, FOSC: String(kept.FOSC) } : values;
    }
    const changes = configure.configChanges(before, after);
    const deviceChanged = !source && chosen.device !== oldDevice;
    const clockChanged = chosen.clock && !source && !(current.clock || "").startsWith(chosen.clock);
    const summary = [
      `PIC: ${oldDevice && oldDevice !== chosen.device ? `${oldDevice} → ` : ""}${chosen.device}`,
      `Reloj: ${fixedClock ? "el que declara el programa" : chosen.clock}`,
      `Ajustes: ${Object.entries(after).map(([name, value]) => `${name}=${value}`).join(", ") || "los de fábrica de PyxPic"}`,
      ...(Object.keys(before).some((name) => after[name] === undefined && kept[name] === undefined) ? [`Se quitan los ajustes que ${chosen.device} no tiene.`] : []),
      source ? `Se creará ${projectFile}` : "Se actualizan el programa y pyxpic.toml (queda una copia .bak).",
    ].join("\n");
    const answer = await vscode.window.showInformationMessage(`¿Aplicar la configuración para ${chosen.device}?`, { modal: true, detail: summary }, "Cambiar");
    if (answer !== "Cambiar") return;

    // la CLI escribe en varios pasos: si uno falla, los archivos vuelven a como estaban
    const files = snapshot(projectFile, main);
    output.clear();
    const step = async (args, env) => {
      const result = await cli(tools, args, folder, env);
      output.append(`${result.stdout}${result.stderr}`);
      if (result.error) throw new Error(result.stderr || result.error.message);
    };
    try {
      if (source) {
        fs.writeFileSync(projectFile, configure.projectText({ source, device: declared || chosen.device, clock: fixedClock ? undefined : chosen.clock, devicesDir: tools.devices }), { flag: "wx" });
        targetName = (declared || chosen.device).toLowerCase();
      }
      // `project set` no admite --devices-dir
      const set = (values) => step(["project", "set", "--project", projectFile, "--target", targetName, ...values], tools.devices && { PYXPIC_DEVICES: tools.devices });
      // antes de cambiar de chip se quitan los ajustes que sobran: el nuevo podria no tenerlos
      if (changes.unset.length) await set(changes.unset.flatMap((key) => ["--unset", key]));
      if (deviceChanged || clockChanged || (source && declared && declared !== chosen.device)) {
        await step(["project", "retarget", chosen.device, ...(chosen.clock ? ["--clock", chosen.clock] : []), "--project", projectFile, "--target", targetName, ...devicesArgs]);
        const names = (await projectReport(projectFile)).targets.map((t) => t.name);
        if (!names.includes(targetName)) targetName = chosen.device.toLowerCase();
      }
      if (changes.set.length) await set(changes.set);
      const check = (await projectReport(projectFile)).targets.find((t) => t.name === targetName);
      if (!check || !check.ok) throw new Error(check ? check.errors.join("\n") : "el perfil no quedó en el proyecto");
    } catch (error) {
      files.restore();
      output.appendLine(`\n${error.message}`);
      output.show(true);
      void vscode.window.showErrorMessage(`No se pudo configurar ${chosen.device}; no se cambió nada. Consulta la salida PyxPic.`);
      return;
    }
    if (!source && files.saved.get(projectFile)) fs.writeFileSync(`${projectFile}.bak`, files.saved.get(projectFile));
    await context.workspaceState.update(targetKey(projectFile), targetName);
    output.show(true);
    refreshStatus();
    pinoutView.refresh();
    void vscode.window.showInformationMessage(`Proyecto listo para ${chosen.device}.`);
  }

  function snapshot(projectFile, main) {
    return configure.snapshot([projectFile, ...(main ? [main] : [])]);
  }

  /** Los datos y el ejecutable para hablar con la CLI desde un archivo o desde la carpeta abierta. */
  function toolsFor(fsPath) {
    const folder = vscode.workspace.workspaceFolders && vscode.workspace.workspaceFolders[0];
    const cwd = folder ? folder.uri.fsPath : path.dirname(fsPath);
    const config = vscode.workspace.getConfiguration("pyxpic");
    return { tools: language.projectTools(fsPath, cwd, config.get("executable", "pyxpic"), config.get("devicesDir", "").trim()), cwd };
  }

  /** El proyecto del archivo activo o, si no hay, el de la carpeta abierta. */
  function activeProject(document = activeEditor()?.document) {
    if (document && document.uri.scheme === "file") {
      const ctx = contextFor(document);
      if (ctx.projectFile) return ctx.projectFile;
    }
    const projects = (vscode.workspace.workspaceFolders || []).map(({ uri }) => modes.findProject(uri.fsPath)).filter(Boolean);
    if (new Set(projects).size === 1) return projects[0];
  }

  async function setMain(uri) {
    const active = activeEditor()?.document;
    const file = uri?.scheme === "file" ? uri.fsPath : undefined;
    const projectFile = file ? modes.findProject(file) : activeProject(active);
    if (!projectFile) {
      void vscode.window.showInformationMessage("Abre el proyecto que contiene el archivo principal.");
      return;
    }
    const folder = path.dirname(projectFile);
    const selection = file || (await vscode.window.showOpenDialog({
      defaultUri: vscode.Uri.file(folder),
      filters: { "Código fuente": ["c", "py", "bas", "s", "S", "asm"] },
      openLabel: "Establecer como principal",
    }))?.[0]?.fsPath;
    if (!selection) return;
    if (!/\.(?:c|py|bas|s|asm)$/i.test(selection) || modes.findProject(selection) !== projectFile) {
      void vscode.window.showErrorMessage("Selecciona un archivo de código fuente del mismo proyecto.");
      return;
    }
    try {
      const manifest = await vscode.workspace.openTextDocument(vscode.Uri.file(projectFile));
      const relative = path.relative(folder, selection).split(path.sep).join("/");
      const current = manifest.getText();
      const next = modes.withMain(current, relative);
      if (next !== current) {
        const edit = new vscode.WorkspaceEdit();
        edit.replace(manifest.uri, new vscode.Range(manifest.positionAt(0), manifest.positionAt(current.length)), next);
        if (!(await vscode.workspace.applyEdit(edit)) || !(await manifest.save())) return;
      }
      standalone.delete(selection);
      void vscode.window.showInformationMessage(`PyxPic: entrada principal del proyecto: ${relative}`);
    } catch (error) {
      void vscode.window.showErrorMessage(`PyxPic: no se pudo cambiar la entrada principal. ${error.message}`);
    }
  }

  /** `pyxpic project check --format json`: el informe de los perfiles (sale con 1 si alguno tiene errores y aun asi imprime el JSON). */
  async function projectReport(projectFile, target) {
    const { tools } = toolsFor(projectFile);
    const args = ["project", "check", "--project", projectFile, "--format", "json"];
    if (target) args.push("--target", target);
    if (tools.devices) args.push("--devices-dir", tools.devices);
    const result = await cli(tools, args, path.dirname(projectFile));
    try {
      return modes.parseReport(result.stdout);
    } catch {
      throw new Error((result.stderr || result.stdout || "la CLI no devolvio un informe").trim());
    }
  }

  async function openFile() {
    const picked = await vscode.window.showOpenDialog({ canSelectFiles: true, canSelectFolders: false, canSelectMany: false, filters: { "Programa PyxPic (Python)": ["py"] }, openLabel: "Abrir archivo", title: "Abrir archivo PyxPic" });
    if (!picked || !picked[0]) return;
    standalone.add(picked[0].fsPath);
    await vscode.window.showTextDocument(picked[0]);
    refreshStatus();
    void vscode.window.showInformationMessage("Archivo suelto: al compilar se pregunta dónde guardar el .hex. Para usar un proyecto, elige Abrir proyecto.");
  }

  async function openProject() {
    const picked = await vscode.window.showOpenDialog({ canSelectFiles: false, canSelectFolders: true, canSelectMany: false, openLabel: "Abrir proyecto", title: "Abrir proyecto PyxPic (la carpeta que contiene pyxpic.toml)" });
    if (!picked || !picked[0]) return;
    const folder = picked[0].fsPath;
    const projectFile = path.join(folder, modes.PROJECT_FILE);
    if (!require("node:fs").existsSync(projectFile)) {
      const action = await vscode.window.showErrorMessage(`No hay ${modes.PROJECT_FILE} en ${folder}: no es un proyecto PyxPic.`, "Crear proyecto aquí");
      if (action !== "Crear proyecto aquí") return;
      const { tools } = toolsFor(folder);
      const created = await cli(tools, ["init", folder, ...(tools.devices ? ["--devices-dir", tools.devices] : [])], folder);
      output.clear();
      output.append(`${created.stdout}${created.stderr}`);
      output.show(true);
      if (created.error) {
        void vscode.window.showErrorMessage("PyxPic no pudo crear el proyecto. Consulta la salida PyxPic.");
        return;
      }
    }
    let report;
    try {
      report = await projectReport(projectFile);
    } catch (error) {
      output.clear();
      output.appendLine(error.message);
      output.show(true);
      void vscode.window.showErrorMessage(`No se pudo leer el proyecto: ${error.message.split("\n")[0]}`);
      return;
    }
    for (const file of [...standalone]) if (!path.relative(folder, file).startsWith("..")) standalone.delete(file);
    output.clear();
    output.appendLine(`Proyecto: ${projectFile}${report.name ? ` (${report.name})` : ""}`);
    for (const t of report.targets) output.appendLine(`  perfil ${t.name}: ${t.ok ? "ok" : "CON ERRORES"}${t.device ? ` · ${t.device}` : ""}${t.clock ? ` · ${t.clock}` : ""}`);
    output.show(true);
    const inside = vscode.workspace.workspaceFolders && vscode.workspace.workspaceFolders.some((f) => f.uri.fsPath === folder);
    if (inside) {
      if (report.main) await vscode.window.showTextDocument(vscode.Uri.file(report.main));
      refreshStatus();
    } else {
      await vscode.commands.executeCommand("vscode.openFolder", vscode.Uri.file(folder), false);
    }
  }

  async function selectTarget() {
    const projectFile = activeProject();
    if (!projectFile) {
      void vscode.window.showInformationMessage("No hay un proyecto PyxPic abierto: elige Abrir proyecto o Crear proyecto.");
      return;
    }
    let report;
    try {
      report = await projectReport(projectFile);
    } catch (error) {
      void vscode.window.showErrorMessage(`No se pudo leer el proyecto: ${error.message.split("\n")[0]}`);
      return;
    }
    if (!report.targets.length) {
      void vscode.window.showInformationMessage("El proyecto no define perfiles de destino. Crea uno con: pyxpic project set --target NOMBRE --create device=PIC16F887");
      return;
    }
    const picked = await vscode.window.showQuickPick(report.targets.map(modes.targetLabel), { title: "Perfil de destino", placeHolder: "Elige el dispositivo y el reloj con los que se compila" });
    if (!picked) return;
    await context.workspaceState.update(targetKey(projectFile), picked.target);
    pinoutView.refresh();
    refreshStatus();
    void vscode.window.showInformationMessage(`Perfil de destino: ${picked.target}.`);
  }

  async function projectCheck() {
    const projectFile = activeProject();
    if (!projectFile) {
      void vscode.window.showInformationMessage("No hay un proyecto PyxPic abierto: elige Abrir proyecto o Crear proyecto.");
      return;
    }
    const { tools } = toolsFor(projectFile);
    const args = ["project", "check", "--project", projectFile];
    const target = context.workspaceState.get(targetKey(projectFile));
    if (target) args.push("--target", target);
    if (tools.devices) args.push("--devices-dir", tools.devices);
    const result = await cli(tools, args, path.dirname(projectFile));
    output.clear();
    output.append(`${result.stdout}${result.stderr}`);
    output.show(true);
    void (result.error ? vscode.window.showErrorMessage("PyxPic: el proyecto tiene errores. Consulta la salida PyxPic.") : vscode.window.showInformationMessage("PyxPic: proyecto revisado, sin errores."));
  }

  async function modeMenu() {
    const editor = activeEditor();
    const document = editor && editor.document;
    const items = [];
    if (document && document.uri.scheme === "file") {
      const ctx = contextFor(document);
      if (ctx.mode === "project") {
        items.push({ label: "$(target) Cambiar perfil de destino", command: "pyxpic.selectTarget" });
        items.push({ label: "$(file-code) Tratar este archivo como archivo suelto", action: () => { standalone.add(document.uri.fsPath); refreshStatus(); } });
      } else if (modes.findProject(document.uri.fsPath)) {
        items.push({ label: "$(circuit-board) Usar el proyecto de este archivo", action: () => { standalone.delete(document.uri.fsPath); refreshStatus(); } });
      }
    }
    items.push({ label: "$(file) Abrir archivo…", command: "pyxpic.openFile" }, { label: "$(folder-opened) Abrir proyecto…", command: "pyxpic.openProject" }, { label: "$(new-file) Crear proyecto…", command: "pyxpic.newProject" });
    const picked = await vscode.window.showQuickPick(items, { placeHolder: "PyxPic: archivo suelto o proyecto" });
    if (!picked) return;
    if (picked.action) picked.action();
    else await vscode.commands.executeCommand(picked.command);
  }

  async function selectPath(key, directory, label) {
    const editor = activeEditor();
    const uri = editor && editor.document.uri.scheme === "file" ? editor.document.uri : undefined;
    const folder = uri ? vscode.workspace.getWorkspaceFolder(uri) : undefined;
    const selected = await vscode.window.showOpenDialog({
      canSelectFiles: !directory,
      canSelectFolders: directory,
      canSelectMany: false,
      openLabel: "Seleccionar",
      title: label,
    });
    if (!selected || !selected[0]) return;
    const config = vscode.workspace.getConfiguration("pyxpic", uri);
    let target = vscode.ConfigurationTarget.Global;
    let where = "global";
    if (folder) {
      // Global: vale para todos los proyectos, los futuros también. Proyecto: solo esta carpeta y gana sobre el global.
      const scope = await vscode.window.showQuickPick(
        [
          { label: "$(globe) Global (todos los proyectos)", detail: "Se guarda en tu configuración de usuario y se usa en cada proyecto que no la cambie.", target: vscode.ConfigurationTarget.Global, where: "global" },
          { label: "$(folder) Solo este proyecto", detail: `Se guarda en ${folder.name} (.vscode/settings.json) y prevalece sobre la global.`, target: vscode.ConfigurationTarget.WorkspaceFolder, where: "proyecto" },
        ],
        { placeHolder: `${label}: ¿dónde guardar la ubicación?` },
      );
      if (!scope) return;
      ({ target, where } = scope);
    }
    try {
      await config.update(key, selected[0].fsPath, target);
      const override = target === vscode.ConfigurationTarget.Global ? config.inspect?.(key)?.workspaceFolderValue : undefined;
      if (override) {
        const clear = await vscode.window.showWarningMessage(`Este proyecto tiene su propia ubicación (${override}) y prevalece sobre la global. ¿Quitarla para usar la global?`, { modal: false }, "Quitar la del proyecto");
        if (clear) await config.update(key, undefined, vscode.ConfigurationTarget.WorkspaceFolder);
      }
      if (key === "devicesDir") pinoutView.refresh();
      void vscode.window.showInformationMessage(`${label}: ${selected[0].fsPath} (${where})`);
    } catch (error) {
      void vscode.window.showErrorMessage(`No se pudo guardar ${label}: ${error instanceof Error ? error.message : String(error)}`);
    }
  }

  context.subscriptions.push(
    vscode.commands.registerCommand("pyxpic.check", () => run("check")),
    vscode.commands.registerCommand("pyxpic.build", () => run("build")),
    vscode.commands.registerCommand("pyxpic.xc8Build", () => run("build")),
    vscode.commands.registerCommand("pyxpic.clean", clean),
    vscode.commands.registerCommand("pyxpic.refreshResources", () => resourcesView.measure()),
    vscode.commands.registerCommand("pyxpic.examples", examples),
    vscode.commands.registerCommand("pyxpic.welcome", openWelcome),
    vscode.commands.registerCommand("pyxpic.showOutput", () => output.show(true)),
    vscode.commands.registerCommand("pyxpic.newProject", newProject),
    vscode.commands.registerCommand("pyxpic.retarget", retarget),
    vscode.commands.registerCommand("pyxpic.openFile", openFile),
    vscode.commands.registerCommand("pyxpic.openProject", openProject),
    vscode.commands.registerCommand("pyxpic.setMain", setMain),
    vscode.commands.registerCommand("pyxpic.selectTarget", selectTarget),
    vscode.commands.registerCommand("pyxpic.projectCheck", projectCheck),
    vscode.commands.registerCommand("pyxpic.mode", modeMenu),
    vscode.commands.registerCommand("pyxpic.selectCompiler", () => selectPath("executable", false, "Compilador PyxPic")),
    vscode.commands.registerCommand("pyxpic.selectDevices", () => selectPath("devicesDir", true, "Carpeta de Device Packs")),
    vscode.commands.registerCommand("pyxpic.downloadDfp", () => vscode.env.openExternal(vscode.Uri.parse(xc8.DFP_DOWNLOAD_URL))),
    vscode.commands.registerCommand("pyxpic.selectPicAs", () => selectPath("picAsPath", false, "PIC-AS (ruta informativa, no integrada)")),
    vscode.commands.registerCommand("pyxpic.status", () => {
      const document = activeEditor() && activeEditor().document;
      output.clear();
      output.appendLine(`PyxPic IDE ${extensionVersion} — Estado y ayuda\n`);
      if (document && document.uri.scheme === "file") {
        const data = environment(document);
        output.appendLine(`Archivo: ${document.uri.fsPath}\nModo: ${document.languageId}\nDispositivo: ${data.device}\n${data.rows.map((row) => `${row.name}: ${row.value} — ${row.state}`).join("\n")}`);
      } else output.appendLine("Abre un archivo PyxPic para ver su configuración.");
      output.appendLine("\nHerramientas: comprobar, compilar a HEX, abrir ejemplo y configurar PyxPic.\nAl guardar se comprueba el archivo. Escribe ADC. o UART. para ver métodos; coloca el cursor sobre uint16 o ADC para ver ayuda.\nPendiente: recursos de memoria, grabación y depuración.");
      output.show();
    }),
    vscode.commands.registerCommand("pyxpic.settings", () => vscode.commands.executeCommand("workbench.action.openSettings", "@ext:pyxpic.pyxpic-ide")),
  );
}

exports.activate = activate;
