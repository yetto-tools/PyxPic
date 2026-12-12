"use strict";

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFile } = require("node:child_process");

/**
 * Herramientas para arreglar un Device Pack desde la extension, sin tocar el repositorio a mano:
 * `PyxPic: Editar Device Pack` abre sus JSON y `PyxPic: Generar Device Pack desde un DFP` los crea con devices/pack_from_dfp.py.
 */

const SCRIPT = "pack_from_dfp.py";

function packDir(devicesDir, device) {
  return devicesDir && device ? path.join(devicesDir, String(device).toLowerCase()) : undefined;
}

/** Los pack que ya existen (carpetas con device.json) en `devicesDir`. */
function installed(devicesDir) {
  try {
    return fs.readdirSync(devicesDir, { withFileTypes: true }).filter((d) => d.isDirectory() && fs.existsSync(path.join(devicesDir, d.name, "device.json"))).map((d) => d.name.toUpperCase());
  } catch {
    return [];
  }
}

function runPython(args, cwd) {
  const attempt = (exe) => new Promise((resolve) => execFile(exe, args, { cwd, maxBuffer: 16 * 1024 * 1024 }, (error, stdout, stderr) => resolve({ error, stdout: String(stdout), stderr: String(stderr) })));
  return attempt("python").then((r) => (r.error && r.error.code === "ENOENT" ? attempt("py") : r));
}

/** Ejecuta `pyxpic` (el CLI genera los packs desde el .atpack: no hace falta Python). */
function runCli(executable) {
  return (args, cwd) => new Promise((resolve) => execFile(executable, args, { cwd, maxBuffer: 16 * 1024 * 1024 }, (error, stdout, stderr) => resolve({ error, stdout: String(stdout), stderr: String(stderr) })));
}

/** Carpetas donde buscar `.atpack`: el ajuste `dfpPath` y `~/.mchp_packs`. */
function dfpFolders(configured, home = os.homedir()) {
  return [configured, path.join(home, ".mchp_packs")].filter((f) => f && fs.existsSync(f) && fs.readdirSync(f).some((n) => /\.atpack$/i.test(n)));
}

/** Abre un archivo del pack para editarlo. Si el PIC no esta instalado, ofrece generarlo. */
async function editPack(vscode, devicesDir, device) {
  if (!devicesDir) {
    void vscode.window.showErrorMessage("PyxPic no conoce la carpeta de Device Packs. Usa «PyxPic: Seleccionar Device Packs».");
    return;
  }
  let name = device;
  if (!name) {
    const picked = await vscode.window.showQuickPick(installed(devicesDir), { title: "PyxPic: editar un Device Pack", placeHolder: "¿Qué PIC?" });
    if (!picked) return;
    name = picked;
  }
  const dir = packDir(devicesDir, name);
  if (!dir || !fs.existsSync(dir)) {
    const answer = await vscode.window.showWarningMessage(`${name} no tiene Device Pack.`, "Generar desde un DFP");
    if (answer) await vscode.commands.executeCommand("pyxpic.generateDevicePack", name);
    return;
  }
  const hints = {
    "oscillator.json": "Relojes: oscilador interno, cristal, modos",
    "config.json": "Fusibles (palabras de configuración)",
    "pins.json": "Pines y encapsulados",
    "registers.json": "Registros y bits",
    "memory.json": "Memoria de programa y datos",
    "peripherals.json": "Periféricos",
    "device.json": "Datos del chip (frecuencia máxima, tensión)",
  };
  const files = fs.readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
  const items = files.map((f) => ({ label: f, description: hints[f], file: path.join(dir, f) }));
  if (!files.includes("oscillator.json")) items.push({ label: "$(add) Crear oscillator.json", description: "Sin él no se ofrece el oscilador interno", create: path.join(dir, "oscillator.json") });
  const chosen = await vscode.window.showQuickPick(items, { title: `PyxPic: Device Pack de ${name}`, placeHolder: "¿Qué quieres editar? (después, vuelve a abrir «Configurar PIC…»)" });
  if (!chosen) return;
  if (chosen.create) {
    fs.writeFileSync(chosen.create, `${JSON.stringify({ schema_version: 1, internal: { fosc: "INTRCIO", reset_hz: 4000000, reset_ircf: 0, frequencies: [{ hz: 4000000, ircf: 0 }] }, modes: [], clock_output: [] }, null, 2)}\n`);
    chosen.file = chosen.create;
  }
  await vscode.window.showTextDocument(vscode.Uri.file(chosen.file));
}

/** Elige un `.atpack`/DFP, los PIC que faltan y los genera con pack_from_dfp.py. `wanted` = un PIC concreto que se pidio. */
async function generatePacks(vscode, { devicesDir, configuredDfp, wanted, run, home, executable }) {
  // con el ejecutable de PyxPic se usa `pyxpic device from-dfp`; sin él, el script de Python junto a los packs
  const useCli = !!executable;
  const script = devicesDir && path.join(devicesDir, SCRIPT);
  run ||= useCli ? runCli(executable) : runPython;
  const base = useCli ? ["device", "from-dfp"] : [script];
  if (!useCli && (!script || !fs.existsSync(script))) {
    void vscode.window.showErrorMessage(`No se encontró ${SCRIPT} junto a los Device Packs. Abre el repositorio de PyxPic o usa «PyxPic: Seleccionar Device Packs».`);
    return;
  }
  let source;
  const folders = dfpFolders(configuredDfp, home);
  if (folders.length === 1) [source] = folders;
  else if (folders.length > 1) {
    const pick = await vscode.window.showQuickPick(folders.map((f) => ({ label: f })), { title: "PyxPic: ¿de qué carpeta de DFP?" });
    source = pick?.label;
  } else {
    const picked = await vscode.window.showOpenDialog({ canSelectFiles: true, canSelectFolders: true, filters: { "Device Family Pack": ["atpack"] }, title: "Elige un .atpack o la carpeta que los contiene" });
    source = picked?.[0]?.fsPath;
  }
  if (!source) return;
  const listed = await run([...base, source, "--list"], devicesDir);
  if (listed.error) {
    void vscode.window.showErrorMessage(`No se pudo leer el DFP (${useCli ? "¿funciona el ejecutable de PyxPic?" : "¿está instalado Python?"}): ${(listed.stderr || listed.error.message).trim().split("\n").pop()}`);
    return;
  }
  const have = new Set(installed(devicesDir));
  const available = [...new Set(listed.stdout.split(/\r?\n/).map((l) => l.trim()).filter(Boolean))].sort();
  let chips;
  if (wanted && available.includes(String(wanted).toUpperCase())) chips = [String(wanted).toUpperCase()];
  else {
    const items = available.map((n) => ({ label: n, description: have.has(n) ? "ya tiene pack (se sobrescribe)" : undefined, picked: wanted ? n === String(wanted).toUpperCase() : false }));
    const picked = await vscode.window.showQuickPick(items, { title: "PyxPic: PIC para los que generar un Device Pack", placeHolder: "Escribe para filtrar; marca uno o varios", canPickMany: true, matchOnDescription: true });
    chips = picked?.map((p) => p.label);
  }
  if (!chips?.length) return;
  // una carpeta sin device.json puede traer el pins.json del datasheet: el generador también lo pisaría
  const overwrite = chips.filter((c) => have.has(c) || fs.existsSync(path.join(packDir(devicesDir, c), "pins.json")));
  if (overwrite.length) {
    const answer = await vscode.window.showWarningMessage(`${overwrite.join(", ")} ya tiene datos en su carpeta: lo que haya cambiado a mano se sobrescribe (el pins.json de un PIC18 se conserva).`, { modal: true }, "Sobrescribir");
    if (answer !== "Sobrescribir") return;
  }
  const result = await run([...base, source, ...chips, "--out", devicesDir, ...(overwrite.length ? ["--force"] : [])], devicesDir);
  if (result.error) {
    void vscode.window.showErrorMessage(`No se pudo generar: ${(result.stderr || result.error.message).trim().split("\n").pop()}`);
    return;
  }
  void Promise.resolve(vscode.window.showInformationMessage(`Device Pack generado: ${chips.join(", ")}. Es experimental: revisa su reloj y fusibles.`, "Editar pack")).then((edit) => {
    if (edit && chips.length === 1) return vscode.commands.executeCommand("pyxpic.editDevicePack", chips[0]);
  });
}

function register(vscode, context, { devicesDir, configuredDfp, executable }) {
  context.subscriptions.push(
    vscode.commands.registerCommand("pyxpic.editDevicePack", (device) => editPack(vscode, devicesDir(), typeof device === "string" ? device : undefined)),
    vscode.commands.registerCommand("pyxpic.generateDevicePack", (wanted) => generatePacks(vscode, { devicesDir: devicesDir(), configuredDfp: configuredDfp(), wanted: typeof wanted === "string" ? wanted : undefined, executable: executable?.() })),
  );
}

module.exports = { register, editPack, generatePacks, installed, dfpFolders, packDir };
