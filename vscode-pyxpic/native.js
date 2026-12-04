"use strict";

// Compilar C y ensamblador PIC-AS con el propio compilador de PyxPic (`pyxpic build x.c`, `pyxpic asm x.s`),
// sin XC8, PIC-AS ni MPLAB X. Sin dependencia de VS Code para poder probarlo con `node --test`.

const fs = require("node:fs");
const path = require("node:path");
const xc8 = require("./xc8");

/** `c` o `asm` según la extensión; `undefined` si no es ninguno de los dos. */
const kindOf = xc8.kindOf;

/** El `pyxpic.toml` mas cercano (subiendo desde `file`) que incluye `file` como `main` o en `sources`; `undefined` si no hay o no lo incluye. */
function projectFor(file) {
  const project = projectPath(file);
  return project && project.path;
}

function projectPath(file) {
  let dir = path.dirname(file);
  for (;;) {
    const toml = path.join(dir, "pyxpic.toml");
    if (fs.existsSync(toml)) {
      let text;
      try {
        text = fs.readFileSync(toml, "utf8");
      } catch {
        return undefined;
      }
      const main = /^\s*main\s*=\s*"([^"]+)"/m.exec(text)?.[1];
      const sources = /^\s*sources\s*=\s*\[([^\]]*)\]/m.exec(text)?.[1] || "";
      const entries = [...(main ? [main] : []), ...[...sources.matchAll(/"([^"]+)"/g)].map((m) => m[1])];
      const norm = (p) => path.resolve(dir, p).toLowerCase();
      const here = norm(file);
      const listed = entries.some((e) => {
        if (!e.includes("*")) return norm(e) === here;
        const pattern = path.resolve(dir, e).toLowerCase();
        const suffix = pattern.slice(pattern.indexOf("*") + 1);
        return path.dirname(pattern) === path.dirname(here) && here.endsWith(suffix);
      });
      return listed ? { path: toml, text } : undefined;
    }
    const up = path.dirname(dir);
    if (up === dir) return undefined;
    dir = up;
  }
}

/** Fuentes del proyecto que comparten lenguaje con `file`; expande globs de una carpeta. */
function projectFiles(file) {
  const project = projectPath(file);
  if (!project) return [file];
  const dir = path.dirname(project.path);
  const main = /^\s*main\s*=\s*"([^"]+)"/m.exec(project.text)?.[1];
  const sourceText = /^\s*sources\s*=\s*\[([^\]]*)\]/m.exec(project.text)?.[1] || "";
  const entries = [...(main ? [main] : []), ...[...sourceText.matchAll(/"([^"]+)"/g)].map((m) => m[1])];
  const files = [];
  for (const entry of entries) {
    if (!entry.includes("*")) files.push(path.resolve(dir, entry));
    else {
      const base = path.dirname(entry);
      const suffix = entry.slice(entry.indexOf("*") + 1).toLowerCase();
      const folder = path.resolve(dir, base);
      if (fs.existsSync(folder)) for (const name of fs.readdirSync(folder)) if (name.toLowerCase().endsWith(suffix)) files.push(path.join(folder, name));
    }
  }
  const kind = kindOf(file);
  return [...new Set(files)].filter((f) => kindOf(f) === kind);
}

/** La CLI de PyxPic para un archivo de C o ensamblador. `cpu` es el PIC ya normalizado (`16F887`). */
function command({ file, text, device, hex, extra = [] }) {
  const project = projectPath(file);
  if (kindOf(file) === "c") {
    return { args: ["build", file, ...(project ? ["--project", project.path] : []), ...(device ? [`-mcpu=${device}`] : []), ...extra, "-o", hex] };
  }
  return { args: [project ? "build" : "asm", file, ...(device ? [`-mcpu=${device}`] : []), ...xc8.linkerOptions(text), ...extra, "-o", hex] };
}

/** `ruta:línea:columna: error[CÓDIGO]: texto` (y las líneas `causa:`/`solucion:` que lo explican) del archivo dado. */
function diagnostics(output, file) {
  const name = path.basename(file).toLowerCase();
  const items = [];
  for (const line of String(output).split(/\r?\n/)) {
    const match = /^(.+?):(\d+):(\d+): (error|warning)\[([^\]]+)\]: (.+)$/.exec(line);
    if (match) {
      if (path.basename(match[1]).toLowerCase() === name) {
        items.push({ line: Math.max(0, Number(match[2]) - 1), column: Math.max(0, Number(match[3]) - 1), severity: match[4], code: match[5], message: match[6] });
      }
      continue;
    }
    const detail = /^ {2}(causa|solucion): (.+)$/.exec(line);
    if (detail && items.length) items[items.length - 1][detail[1] === "causa" ? "cause" : "fix"] = detail[2];
  }
  return items;
}

/** Los diagnosticos de toda la salida, por archivo (un proyecto de varios .c da errores en cada uno): `Map<ruta absoluta, items>`. */
function diagnosticsByFile(output, baseDir) {
  const files = new Map();
  for (const line of String(output).split(/\r?\n/)) {
    const match = /^(.+?):(\d+):(\d+): (error|warning)\[([^\]]+)\]: (.+)$/.exec(line);
    if (match) {
      const file = path.resolve(baseDir, match[1]);
      if (!files.has(file)) files.set(file, []);
      files.get(file).push({ line: Math.max(0, Number(match[2]) - 1), column: Math.max(0, Number(match[3]) - 1), severity: match[4], code: match[5], message: match[6] });
      continue;
    }
    const detail = /^ {2}(causa|solucion): (.+)$/.exec(line);
    if (detail) {
      const last = [...files.values()].at(-1)?.at(-1);
      if (last) last[detail[1] === "causa" ? "cause" : "fix"] = detail[2];
    }
  }
  return files;
}

/**
 * Compila `file` con la CLI. `run(args, cwd)` devuelve `{ error, stdout, stderr }` y se sustituye en las pruebas.
 * Devuelve `{ ok, output, hex }` con el .hex en `build/<nombre>.hex` junto al fuente.
 */
async function build(options, run) {
  const out = xc8.layout(options.file);
  fs.mkdirSync(path.dirname(out.hex), { recursive: true });
  fs.rmSync(out.hex, { force: true });
  const { args } = command({ ...options, hex: out.hex });
  const result = await run(args, path.dirname(options.file));
  const output = `${result.stdout}${result.stderr}`;
  if (result.error || !fs.existsSync(out.hex)) return { ok: false, output: output || result.error?.message || "no se generó el .hex" };
  return { ok: true, output, hex: out.hex };
}

module.exports = { kindOf, projectFor, projectFiles, command, diagnostics, diagnosticsByFile, build };
