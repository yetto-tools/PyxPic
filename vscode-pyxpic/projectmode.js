"use strict";

// Archivo suelto o proyecto. Sin dependencia de VS Code: solo decide el modo, arma los argumentos de la CLI y lee su informe.
//
// * Archivo suelto: funciona como siempre: `pyxpic build archivo.py -o salida.hex` y al compilar se pregunta dónde guardar.
// * Proyecto: hay un `pyxpic.toml` (en la carpeta del archivo o en las de arriba). El dispositivo, el reloj y la salida salen del perfil
//   de destino: `pyxpic build --project pyxpic.toml [--target perfil]`, sin preguntar nada.

const fs = require("node:fs");
const path = require("node:path");

const PROJECT_FILE = "pyxpic.toml";
const MAIN_FILES = ["main.c", "main.py", "main.bas", "main.s", "main.S", "main.asm"];
const PROJECT_SECTION = /^[\t ]*\[project\][\t ]*(?:#[^\r\n]*)?\r?$(?:\n(?![\t ]*\[)[^\r\n]*\r?$)*/m;
const MAIN_LINE = /^([\t ]*(?:main|"main"|'main')[\t ]*=[\t ]*)("(?:\\.|[^"\\\r\n])*"|'[^'\r\n]*')([\t ]*(?:#[^\r\n]*)?)\r?$/m;

function declaredMain(text) {
  const value = MAIN_LINE.exec(PROJECT_SECTION.exec(text)?.[0] || "")?.[2];
  if (!value) return undefined;
  return value.startsWith("'") ? value.slice(1, -1) : JSON.parse(value);
}

function entryFor(projectFile, text = fs.readFileSync(projectFile, "utf8")) {
  const folder = path.dirname(projectFile);
  const main = declaredMain(text);
  return main ? path.resolve(folder, main) : MAIN_FILES.map((name) => path.join(folder, name)).find((file) => fs.existsSync(file));
}

function withMain(text, main) {
  const value = JSON.stringify(main);
  const eol = text.includes("\r\n") ? "\r\n" : "\n";
  const section = PROJECT_SECTION.exec(text);
  if (!section) return `[project]${eol}main = ${value}${eol}${eol}${text}`;
  const updated = MAIN_LINE.test(section[0])
    ? section[0].replace(MAIN_LINE, (line, prefix, old, comment) => `${prefix}${value}${comment}${line.endsWith("\r") ? "\r" : ""}`)
    : section[0].replace(/\r?\n|\r?$/, (breakAt) => `${eol}main = ${value}${breakAt}`);
  return text.slice(0, section.index) + updated + text.slice(section.index + section[0].length);
}

/** El `pyxpic.toml` más cercano subiendo desde `start` (un archivo o una carpeta); `undefined` si no hay. */
function findProject(start, exists = fs.existsSync) {
  let dir = path.resolve(start);
  try {
    if (!fs.statSync(dir).isDirectory()) dir = path.dirname(dir);
  } catch {
    dir = path.dirname(dir);
  }
  for (;;) {
    const candidate = path.join(dir, PROJECT_FILE);
    if (exists(candidate)) return candidate;
    const parent = path.dirname(dir);
    if (parent === dir) return undefined;
    dir = parent;
  }
}

/** El modo de un archivo: "project" si hay `pyxpic.toml` y no se abrió como archivo suelto; si no, "file". */
function resolve(file, { standalone = false, target, exists } = {}) {
  if (standalone) return { mode: "file", file };
  const projectFile = findProject(file, exists);
  return projectFile ? { mode: "project", file, projectFile, target } : { mode: "file", file };
}

/**
 * Los argumentos de la CLI para `check` o `build`.
 * Archivo suelto: `build` necesita la salida (`output`); Proyecto: la salida es la del perfil y no se pasa nada.
 * `devices` solo se añade si se conoce; en un proyecto, `devices_dir` del `pyxpic.toml` manda si no se pasa.
 */
function invocation(kind, ctx, { output, devices, fallbackMain } = {}) {
  const args = [kind];
  if (ctx.mode === "project") {
    if (kind === "check" || fallbackMain) args.push(ctx.file);
    args.push("--project", ctx.projectFile);
    if (ctx.target) args.push("--target", ctx.target);
  } else {
    args.push(ctx.file);
    if (kind === "build") {
      if (!output) throw new Error("un archivo suelto necesita la ruta de salida");
      args.push("-o", output);
    }
  }
  if (devices) args.push("--devices-dir", devices);
  return args;
}

/** La ruta del .hex que dice el resumen de `pyxpic build` ("  Archivo:       ruta"). */
function outputFile(stdout) {
  const match = /^\s*Archivo:\s+(.+?)\s*$/m.exec(String(stdout));
  return match ? match[1] : undefined;
}

/** El informe JSON de `pyxpic project check --format json`; lanza si no es del formato esperado. */
function parseReport(text) {
  const report = JSON.parse(text);
  if (report.version !== 1 || !Array.isArray(report.targets)) throw new Error("informe de proyecto desconocido (versión " + report.version + ")");
  return {
    ok: report.ok === true,
    name: report.name || undefined,
    main: report.main || undefined,
    defaultTarget: report.default_target || undefined,
    devicesDir: report.devices_dir || undefined,
    targets: report.targets.map((t) => ({
      name: t.name,
      ok: t.status === "ok",
      device: t.device || undefined,
      config: t.config || {},
      clock: (t.clock && (t.clock.description || t.clock.declaration)) || undefined,
      errors: t.errors || [],
      warnings: t.warnings || [],
    })),
  };
}

/** Una línea para elegir un perfil: `✓ cristal · PIC16F887 · Crystal 20 MHz (FOSC = HS)`. */
function targetLabel(t) {
  return { label: `${t.ok ? "$(check)" : "$(error)"} ${t.name}`, description: [t.device, t.clock].filter(Boolean).join(" · "), detail: t.ok ? undefined : t.errors[0], target: t.name };
}

/** El texto de la barra de estado: dice si se trabaja con un archivo suelto o con un proyecto. */
function statusText(ctx, name) {
  if (ctx.mode === "project") return `$(circuit-board) PyxPic · proyecto${name ? ` ${name}` : ""}${ctx.target ? ` · ${ctx.target}` : ""}`;
  return "$(file-code) PyxPic · archivo suelto";
}

function statusTooltip(ctx) {
  return ctx.mode === "project"
    ? `Proyecto: ${ctx.projectFile}\nCompilar usa el perfil de destino del proyecto y no pregunta dónde guardar. Clic para cambiar de perfil o tratar este archivo como suelto.`
    : "Archivo suelto: al compilar se pregunta dónde guardar el .hex. Clic para abrir un archivo o un proyecto.";
}

module.exports = { PROJECT_FILE, declaredMain, entryFor, withMain, findProject, resolve, invocation, outputFile, parseReport, targetLabel, statusText, statusTooltip };
