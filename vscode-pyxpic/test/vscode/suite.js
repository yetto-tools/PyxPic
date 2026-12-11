"use strict";

// Se ejecuta dentro del Extension Development Host. Como estos archivos son parte de la extensión, `vscode` es el mismo
// objeto que usa ella: así se contestan sus diálogos y se lee el HTML de sus vistas.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vscode = require("vscode");

const root = process.env.PYXPIC_ROOT;
const report = (line) => fs.appendFileSync(process.env.PYXPIC_TEST_RESULTS, `${line}\n`);

const answers = { save: [], open: [], input: [], pick: [] };
const messages = { error: [], info: [], warning: [] };
const views = new Map();

function patch() {
  const { window } = vscode;
  window.showSaveDialog = async () => answers.save.shift();
  window.showOpenDialog = async () => answers.open.shift();
  window.showInputBox = async () => answers.input.shift();
  window.showQuickPick = async (items) => {
    const wanted = answers.pick.shift();
    return typeof wanted === "function" ? (await items).find(wanted) : wanted;
  };
  window.showErrorMessage = async (message) => void messages.error.push(message);
  window.showInformationMessage = async (message) => void messages.info.push(message);
  window.showWarningMessage = async (message) => void messages.warning.push(message);
  const register = window.registerWebviewViewProvider.bind(window);
  window.registerWebviewViewProvider = (id, provider, options) =>
    register(
      id,
      {
        resolveWebviewView(view, ...rest) {
          views.set(id, view);
          return provider.resolveWebviewView(view, ...rest);
        },
      },
      options,
    );
}

async function waitFor(condition, what, timeout = 20000) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    const value = condition();
    if (value) return value;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`no llegó: ${what}`);
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const folder = () => vscode.workspace.workspaceFolders[0].uri.fsPath;
const config = () => vscode.workspace.getConfiguration("pyxpic");
const setSetting = (key, value) => config().update(key, value, vscode.ConfigurationTarget.Global);
const problems = (uri) => vscode.languages.getDiagnostics(uri).filter((d) => /PyxPic/i.test(d.source || ""));
const errors = (uri) => problems(uri).filter((d) => d.severity === vscode.DiagnosticSeverity.Error);

async function open(name, text) {
  const file = path.join(folder(), name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  if (text !== undefined) fs.writeFileSync(file, text);
  const document = await vscode.workspace.openTextDocument(file);
  await vscode.window.showTextDocument(document, { preview: false });
  return document;
}

async function replace(document, text) {
  const edit = new vscode.WorkspaceEdit();
  edit.replace(document.uri, new vscode.Range(0, 0, document.lineCount, 0), text);
  assert.ok(await vscode.workspace.applyEdit(edit));
}

const pyxpicLanguage = (document) => waitFor(() => vscode.workspace.textDocuments.find((d) => d.uri.fsPath === document.uri.fsPath && d.languageId === "pyxpic"), "lenguaje pyxpic");

const BLINK = "from pyxpic.device import PIC16F887\nfrom pyxpic.periph.gpio import RB0\nfrom pyxpic.system.time import pause\n\n\ndef main() -> None:\n    RB0.output()\n    while True:\n        RB0.toggle()\n        pause(500)\n";
const BROKEN = BLINK.replace("pause(500)", "pause(no_existe)");
const BASIC = "DEVICE PIC16F628A\n\nmain:\n  HIGH B.0\n  PAUSE 500\n  LOW B.0\n  PAUSE 500\n  GOTO main\n";

const tests = [
  ["el Explorador cambia la entrada principal y compila desde las notas del proyecto", async () => {
    const manifest = await open("entrada/pyxpic.toml", '[project]\r\nmain = "main.py" # entrada\r\n[target.pico]\r\noutput = "build/pico.hex"\r\n');
    const next = await open("entrada/aplicacion.py", BLINK);
    const notes = await open("entrada/notas.md", "# Notas");
    await vscode.commands.executeCommand("pyxpic.setMain", next.uri);
    assert.match(fs.readFileSync(manifest.uri.fsPath, "utf8"), /main = "aplicacion\.py" # entrada\r\n\[target\.pico\]/);
    const result = await vscode.commands.executeCommand("pyxpic.build");
    assert.equal(await result?.done, path.join(path.dirname(notes.uri.fsPath), "build", "pico.hex"));
    assert.equal(vscode.window.activeTextEditor?.document.uri.fsPath, notes.uri.fsPath);
  }],
  ["la extensión se activa y registra sus comandos", async () => {
    const extension = vscode.extensions.getExtension("pyxpic.pyxpic-ide");
    assert.ok(extension);
    await extension.activate();
    const commands = await vscode.commands.getCommands(true);
    for (const { command } of extension.packageJSON.contributes.commands) assert.ok(commands.includes(command), command);
    // sin confianza en el espacio de trabajo no se activa
    assert.equal(extension.packageJSON.capabilities.untrustedWorkspaces.supported, false);
  }],

  ["los errores salen en Problemas, se borran al editar y desaparecen al corregir", async () => {
    let document = await open("con espacios/mi programa.py", BROKEN);
    document = await pyxpicLanguage(document);
    await vscode.commands.executeCommand("pyxpic.check");
    await waitFor(() => errors(document.uri).length, "el error en Problemas");
    assert.equal(errors(document.uri)[0].range.start.line, 9);
    await replace(document, BLINK);
    await waitFor(() => !errors(document.uri).length, "que el error viejo desaparezca al editar");
    await document.save();
    await sleep(2000);
    assert.equal(errors(document.uri).length, 0);
  }],

  ["los avisos del compilador salen como avisos", async () => {
    await open("proyecto avisos/pyxpic.toml", '[project]\nmain = "main.py"\n[target.a]\ndevice = "PIC16F887"\n');
    let document = await open("proyecto avisos/main.py", BLINK.replace("from pyxpic.device import PIC16F887\n", ""));
    document = await pyxpicLanguage(document);
    await vscode.commands.executeCommand("pyxpic.check");
    await waitFor(() => problems(document.uri).some((d) => d.severity === vscode.DiagnosticSeverity.Warning), "un aviso");
  }],

  ["un archivo cerrado pierde sus diagnósticos", async () => {
    let document = await open("cerrar.py", BROKEN);
    document = await pyxpicLanguage(document);
    await vscode.commands.executeCommand("pyxpic.check");
    await waitFor(() => errors(document.uri).length, "el error");
    // cambiar de lenguaje cierra y reabre el documento: es el evento de cierre sin esperar a que VS Code lo libere
    await vscode.languages.setTextDocumentLanguage(document, "plaintext");
    await waitFor(() => !errors(document.uri).length, "que se borren al cerrar", 5000);
    await vscode.commands.executeCommand("workbench.action.closeAllEditors");
  }],

  ["compilar guarda el archivo sin guardar y escribe .hex y .S en una ruta con espacios", async () => {
    let document = await open("compilar aquí/luz.py", BLINK);
    document = await pyxpicLanguage(document);
    await replace(document, BLINK.replace("500", "250"));
    assert.ok(document.isDirty);
    const hex = path.join(path.dirname(document.uri.fsPath), "salida.hex");
    answers.save.push(vscode.Uri.file(hex));
    await vscode.commands.executeCommand("pyxpic.build");
    await waitFor(() => fs.existsSync(hex) && fs.existsSync(hex.replace(/hex$/, "S")), "el .hex y el .S");
    assert.ok(!document.isDirty);
  }],

  ["cancelar el diálogo de guardado no compila nada", async () => {
    let document = await open("cancelar/luz.py", BLINK);
    document = await pyxpicLanguage(document);
    answers.save.push(undefined);
    await vscode.commands.executeCommand("pyxpic.build");
    await sleep(1500);
    assert.deepEqual(fs.readdirSync(path.dirname(document.uri.fsPath)), ["luz.py"]);
  }],

  ["sin la CLI se avisa y no queda nada a medias", async () => {
    let document = await open("sin cli/luz.py", BLINK);
    document = await pyxpicLanguage(document);
    const previous = config().get("executable");
    await setSetting("executable", path.join(folder(), "no-existe.exe"));
    try {
      messages.error.length = 0;
      answers.save.push(vscode.Uri.file(path.join(folder(), "sin cli", "luz.hex")));
      await vscode.commands.executeCommand("pyxpic.build");
      await waitFor(() => messages.error.length, "el mensaje de error");
      assert.match(messages.error[0], /ejecutable|no pudo/i);
      assert.ok(!fs.existsSync(path.join(folder(), "sin cli", "luz.hex")));
    } finally {
      await setSetting("executable", previous);
    }
  }],

  ["los Device Packs pueden estar en otra carpeta", async () => {
    const packs = path.join(folder(), "mis packs");
    fs.cpSync(path.join(root, "devices"), packs, { recursive: true });
    let document = await open("externo.py", BLINK);
    document = await pyxpicLanguage(document);
    const previous = config().get("devicesDir");
    await setSetting("devicesDir", packs);
    try {
      const hex = path.join(folder(), "externo.hex");
      answers.save.push(vscode.Uri.file(hex));
      await vscode.commands.executeCommand("pyxpic.build");
      await waitFor(() => fs.existsSync(hex), "el .hex con los packs externos");
    } finally {
      await setSetting("devicesDir", previous);
    }
  }],

  ["el autocompletado ofrece los registros y bits del PIC del programa", async () => {
    const source = "from pyxpic.device import PIC16F628A\nfrom pyxpic.regs import \nSTATUS.\n";
    let document = await open("registros.py", source);
    document = await pyxpicLanguage(document);
    const labels = async (line, column) => {
      const list = await vscode.commands.executeCommand("vscode.executeCompletionItemProvider", document.uri, new vscode.Position(line, column));
      return list.items.map((item) => (typeof item.label === "string" ? item.label : item.label.label));
    };
    const imported = await labels(1, "from pyxpic.regs import ".length);
    assert.ok(imported.includes("PORTB") && !imported.includes("PORTD"), imported.slice(0, 20).join());
    const bits = await labels(2, "STATUS.".length);
    assert.ok(bits.includes("read") && bits.includes("Z"), bits.slice(0, 20).join());
  }],

  ["BASIC: lenguaje, diagnósticos, compilación, pinout y recursos", async () => {
    const document = await open("basic/mal.bas", BASIC.replace("PAUSE 500\n  LOW", "PAUSE nada\n  LOW"));
    assert.equal(document.languageId, "pyxpic-basic");
    await vscode.commands.executeCommand("pyxpic.check");
    await waitFor(() => errors(document.uri).length, "el error del .bas");
    assert.match(String(errors(document.uri)[0].code), /^PY[BP]/);

    const good = await open("basic/luz.bas", BASIC);
    await vscode.commands.executeCommand("pyxpic.pinout.focus");
    const pinout = await waitFor(() => views.get("pyxpic.pinout"), "la vista Pinout");
    await waitFor(() => /Automático · PIC16F628A/.test(pinout.webview.html), "el pinout detecta el 16F628A del .bas");
    await vscode.window.showTextDocument(good);
    await vscode.commands.executeCommand("pyxpic.resources.focus");
    const resources = await waitFor(() => views.get("pyxpic.resources"), "la vista Recursos");
    await vscode.window.showTextDocument(good);
    const hex = path.join(folder(), "basic", "luz.hex");
    answers.save.push(vscode.Uri.file(hex));
    await vscode.commands.executeCommand("pyxpic.build");
    await waitFor(() => fs.existsSync(hex), "el .hex del .bas");
    await vscode.commands.executeCommand("pyxpic.refreshResources");
    await waitFor(() => /16F628A/.test(resources.webview.html) && /2[.,\s]?048/.test(resources.webview.html), "los recursos del 16F628A");
  }],

  ["asistente de proyecto: Python y BASIC, y el programa creado se abre y compila", async () => {
    const parent = path.join(folder(), "nuevos proyectos");
    fs.mkdirSync(parent, { recursive: true });
    for (const [language, main] of [["python", "main.py"], ["basic", "main.bas"]]) {
      messages.error.length = 0;
      answers.input.push(`luz_${language}`);
      answers.open.push([vscode.Uri.file(parent)]);
      answers.pick.push((i) => i.value === language, (i) => i.label === "PIC16F628A", (i) => i.value === "Internal 4MHz");
      await vscode.commands.executeCommand("pyxpic.newProject");
      const file = path.join(parent, `luz_${language}`, main);
      await waitFor(() => fs.existsSync(file) && fs.existsSync(path.join(parent, `luz_${language}`, "pyxpic.toml")), `el proyecto ${language}: ${messages.error}`);
      const document = await open(path.relative(folder(), file));
      if (language === "python") await pyxpicLanguage(document);
      else assert.equal(document.languageId, "pyxpic-basic");
      await vscode.commands.executeCommand("pyxpic.build");
      await waitFor(() => fs.existsSync(path.join(parent, `luz_${language}`, "build", `luz_${language}.hex`)), `el .hex del proyecto ${language}`);
    }
  }],

  ["Pinout vive en la barra lateral secundaria (a la derecha, junto al chat)", async () => {
    const { contributes } = vscode.extensions.getExtension("pyxpic.pyxpic-ide").packageJSON;
    assert.ok(contributes.viewsContainers.secondarySidebar.some((c) => c.id === "pyxpic-pinout"));
    assert.deepEqual(contributes.views["pyxpic-pinout"].map((v) => v.id), ["pyxpic.pinout"]);
    assert.ok(!contributes.views.pyxpic.some((v) => v.id === "pyxpic.pinout"), "ya no esta en la barra lateral izquierda");
    await vscode.commands.executeCommand("pyxpic.pinout.focus");
    await waitFor(() => views.get("pyxpic.pinout"), "la vista Pinout en la barra lateral secundaria");
  }],

  ["la terminal serial vive en el panel inferior y se abre con sus controles", async () => {
    const { contributes } = vscode.extensions.getExtension("pyxpic.pyxpic-ide").packageJSON;
    assert.ok(contributes.viewsContainers.panel.some((c) => c.id === "pyxpic-panel"), "falta el contenedor del panel");
    assert.deepEqual(contributes.views["pyxpic-panel"].map((v) => v.id), ["pyxpic.serial"]);
    assert.ok(!contributes.views.pyxpic.some((v) => v.id === "pyxpic.serial"), "ya no esta en la barra lateral");
    await vscode.commands.executeCommand("pyxpic.serial.focus");
    const serial = await waitFor(() => views.get("pyxpic.serial"), "la vista Terminal serial");
    await waitFor(() => /Baudios/.test(serial.webview.html) && /id="send-form"/.test(serial.webview.html), "los controles de la terminal serial");
    // sin adaptador no hay puertos: la lista lo dice en vez de quedar vacia
    assert.match(serial.webview.html, /<select id="port">/);
  }],

  ["asistente de proyecto: cancelar no crea nada y sin Device Packs se explica", async () => {
    const parent = path.join(folder(), "cancelados");
    fs.mkdirSync(parent, { recursive: true });
    answers.input.push("nada");
    answers.open.push([vscode.Uri.file(parent)]);
    answers.pick.push((i) => i.value === "python", undefined);
    await vscode.commands.executeCommand("pyxpic.newProject");
    assert.deepEqual(fs.readdirSync(parent), []);

    const empty = path.join(folder(), "packs vacios");
    fs.mkdirSync(empty, { recursive: true });
    const previous = config().get("devicesDir");
    await setSetting("devicesDir", empty);
    try {
      messages.error.length = 0;
      answers.input.push("nada");
      answers.open.push([vscode.Uri.file(parent)]);
      answers.pick.push((i) => i.value === "python");
      await vscode.commands.executeCommand("pyxpic.newProject");
      await waitFor(() => messages.error.length, "el aviso de que no hay Device Packs");
      assert.match(messages.error[0], /Device Pack|PIC/);
      assert.deepEqual(fs.readdirSync(parent), []);
    } finally {
      await setSetting("devicesDir", previous);
    }
  }],
];

exports.run = async function run() {
  patch();
  let failed = 0;
  for (const [name, test] of tests) {
    for (const queue of Object.values(answers)) queue.length = 0;
    try {
      await test();
      report(`ok   ${name}`);
    } catch (error) {
      failed += 1;
      report(`FALLA ${name}\n      ${String(error.stack || error).split("\n").slice(0, 4).join("\n      ")}`);
    }
  }
  report(`${tests.length - failed} de ${tests.length} pruebas dentro de VS Code ${vscode.version}`);
  if (failed) throw new Error(`${failed} pruebas fallaron`);
};
