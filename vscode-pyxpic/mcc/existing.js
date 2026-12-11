"use strict";

// Code Configurator sobre un proyecto que ya existe (lógica pura, sin VS Code):
// - detectProject: el programa principal (el `main` de pyxpic.toml), su lenguaje y su PIC;
// - seed: parte de lo que el código ya declara (fusibles, reloj y patas GPIO) para no empezar de cero;
// - integrateC / commentDuplicates: conecta un main.c existente con mcc_generated_files/ (include, SYSTEM_Initialize)
//   y comenta los `#pragma config` y `_XTAL_FREQ` que ahora genera el configurador.

const fs = require("node:fs");
const path = require("node:path");
const { DIR, DRIVER_LAYOUT, LEGACY_LAYOUT, includePath } = require("./gen/c");

const LANGUAGE_OF = { ".c": "c", ".py": "python", ".bas": "basic", ".s": "asm", ".asm": "asm", ".as": "asm" };
const languageOf = (file) => LANGUAGE_OF[path.extname(file || "").toLowerCase()];

/** `16f887`, `PIC16F887` -> `PIC16F887`. */
const picName = (text) => (text ? `PIC${String(text).toUpperCase().replace(/^PIC/, "")}` : undefined);

/** El PIC que declara un fuente: `// PIC: 16F887`, `from pyxpic.device import PIC16F887`, `DEVICE PIC16F887`, `PROCESSOR 16F887`. */
function declaredDevice(text) {
  const m = /^\s*\/[/*]\s*PIC:\s*(\w+)/im.exec(text)
    || /^\s*from\s+pyxpic\.device\s+import\s+(PIC\w+)/m.exec(text)
    || /^\s*DEVICE\s+(PIC\w+|1\d\w+)/im.exec(text)
    || /^\s*PROCESSOR\s+(\w+)/im.exec(text);
  return m ? picName(m[1]) : undefined;
}

const read = (file) => {
  try {
    return fs.readFileSync(file, "utf8");
  } catch {
    return undefined;
  }
};

/** Los fuentes del proyecto según pyxpic.toml (`main` y `sources`, con `carpeta/*.c`), fuera de mcc_generated_files. */
function projectSources(folder, tomlText, main) {
  const list = main ? [main] : [];
  const sources = /^\s*sources\s*=\s*\[([^\]]*)\]/m.exec(tomlText || "")?.[1] || "";
  for (const [, entry] of sources.matchAll(/"([^"]+)"/g)) {
    if (!entry.includes("*")) list.push(entry);
    else {
      const dir = path.join(folder, path.dirname(entry));
      const suffix = entry.slice(entry.indexOf("*") + 1).toLowerCase();
      if (fs.existsSync(dir)) for (const f of fs.readdirSync(dir)) if (f.toLowerCase().endsWith(suffix)) list.push(path.join(path.dirname(entry), f).replace(/\\/g, "/"));
    }
  }
  return [...new Set(list)].filter((f) => !f.startsWith(`${LEGACY_LAYOUT.dir}/`) && !f.startsWith(`${DIR}/`));
}

/**
 * Qué proyecto es: `{ main, language, device, toml, sources }`. El `main` sale de pyxpic.toml, del archivo activo o del
 * primer main.* que haya; el PIC del fuente principal o de un perfil de pyxpic.toml.
 */
function detectProject(folder, activeFile) {
  const tomlText = read(path.join(folder, "pyxpic.toml"));
  let main = require("../projectmode").declaredMain(tomlText || "");
  if (!main && activeFile && languageOf(activeFile) && path.resolve(activeFile).toLowerCase().startsWith(path.resolve(folder).toLowerCase())) main = path.relative(folder, activeFile).replace(/\\/g, "/");
  if (!main) main = ["main.c", "main.py", "main.bas", "main.s", "main.asm"].find((f) => fs.existsSync(path.join(folder, f)));
  const mainText = main ? read(path.join(folder, main)) : undefined;
  const tomlDevice = /^\s*device\s*=\s*"([^"]+)"/m.exec(tomlText || "")?.[1];
  return {
    main,
    language: languageOf(main),
    device: (mainText && declaredDevice(mainText)) || picName(tomlDevice),
    toml: tomlText,
    sources: projectSources(folder, tomlText, main),
    exists: !!mainText,
  };
}

/** `A = B, C = D` -> [[A, B], [C, D]]. */
const pairs = (text) => [...text.matchAll(/([A-Za-z_]\w*)\s*=\s*"?([\w.]+)"?/g)].map((m) => [m[1].toUpperCase(), m[2].toUpperCase()]);

/** Hz de "8MHz", "32.768kHz", "20000000", "20000000UL", "8 * MHz". */
function hzOf(text) {
  const t = String(text).replace(/\s+/g, "").replace(/u?l+$/i, "");
  const m = /^([\d.]+)\*?(mhz|khz|hz)?$/i.exec(t);
  if (!m) return undefined;
  return Math.round(Number(m[1]) * { mhz: 1e6, khz: 1e3, hz: 1 }[(m[2] || "hz").toLowerCase()]);
}

/** La fuente FOSC que corresponde a un reloj declarado en Python/BASIC (`Crystal` 20 MHz -> HS). */
function sourceFor(chip, kind, hz, mode) {
  const sources = chip.blocks.osc.sources;
  const k = String(kind).toLowerCase();
  if (k === "internal") return sources.find((s) => s.kind === "internal" && !s.clkout) || sources.find((s) => s.kind === "internal");
  if (k === "crystal" || k === "resonator") {
    const want = mode ? String(mode).toUpperCase() : hz <= 200e3 ? "LP" : hz <= 4e6 ? "XT" : "HS";
    return sources.find((s) => s.crystal === want) || sources.find((s) => s.kind === "crystal");
  }
  if (k === "external") return sources.find((s) => s.kind === "external");
  if (k === "rc") return sources.find((s) => s.kind === "rc" && !s.clkout) || sources.find((s) => s.kind === "rc");
  return undefined;
}

/**
 * Llena el modelo con lo que el proyecto ya declara. `texts` son los fuentes `{ ruta: texto }` y `toml` el de pyxpic.toml.
 * Devuelve la lista de lo importado, para contárselo al usuario.
 */
function seed(chip, state, { texts, toml, language }) {
  const imported = [];
  const fields = new Map(chip.config.flatMap((w) => w.fields).map((f) => [f.name, f]));
  const setConfig = (name, value, where) => {
    const f = fields.get(name);
    const v = f?.values.find((x) => x.name === value);
    if (!f || !v) return;
    if (name === chip.blocks.osc.field?.name) {
      if (state.system.clock.source !== value) imported.push(`FOSC = ${value} (${where})`);
      state.system.clock.source = value;
    } else if (state.system.config[name] !== value) {
      state.system.config[name] = value;
      imported.push(`${name} = ${value} (${where})`);
    }
  };
  // fusibles del perfil de pyxpic.toml y de los fuentes (lo del fuente manda)
  for (const [, table] of String(toml || "").matchAll(/^\s*config\s*=\s*\{([^}]*)\}/gm)) for (const [n, v] of pairs(table)) setConfig(n, v, "pyxpic.toml");
  for (const [file, text] of Object.entries(texts)) {
    for (const [, list] of text.matchAll(/^\s*#\s*pragma\s+config\s+(.+?)\s*(?:\/\/.*)?$/gim)) for (const [n, v] of pairs(list)) setConfig(n, v, file);
    for (const [, list] of text.matchAll(/^\s*CONFIG\s+(.+?)\s*(?:;.*)?$/gim)) for (const [n, v] of pairs(list)) setConfig(n, v, file);
  }
  // reloj
  const main = Object.values(texts)[0] || "";
  let hz;
  let kind;
  let mode;
  const xtal = /^\s*#\s*define\s+_XTAL_FREQ\s+\(?\s*([\w.]+)\s*\)?/m.exec(Object.values(texts).join("\n"));
  if (xtal) hz = hzOf(xtal[1]);
  if (language === "python") {
    kind = /^\s*CLOCK\s*:\s*(\w+)/m.exec(main)?.[1];
    hz = hzOf(/^\s*FREQUENCY\s*:\s*(.+?)\s*(#.*)?$/m.exec(main)?.[1] || "") || hz;
    mode = /^\s*OSC_MODE\s*:\s*(\w+)/m.exec(main)?.[1];
  } else if (language === "basic") {
    const m = /^\s*CLOCK\s+(\w+)(?:\s+([\d.]+\s*[KM]?HZ))?(?:\s+MODE\s+(\w+))?/im.exec(main);
    if (m) [kind, hz, mode] = [m[1], m[2] ? hzOf(m[2]) : undefined, m[3]];
  }
  const tomlClock = /^\s*clock\s*=\s*"(\w+)\s*([^"]*)"/m.exec(String(toml || ""));
  if (!kind && tomlClock) [kind, hz] = [tomlClock[1], hzOf(tomlClock[2]) || hz];
  if (kind) {
    const s = sourceFor(chip, kind, hz || 4e6, mode);
    if (s && s.value !== state.system.clock.source) {
      state.system.clock.source = s.value;
      imported.push(`reloj ${kind}${mode ? ` ${mode}` : ""} -> FOSC = ${s.value}`);
    }
    if (!hz && String(kind).toLowerCase() === "internal") hz = 4e6;
  }
  if (hz && hz !== state.system.clock.hz) {
    state.system.clock.hz = hz;
    imported.push(`frecuencia ${hz} Hz`);
  }
  // patas GPIO que el programa ya usa (Python y BASIC): así el Pin Manager las muestra ocupadas
  const portPins = new Set(chip.blocks.gpio.ports.flatMap((p) => p.pins.map((x) => x.name)));
  const dirs = new Map();
  if (language === "python") {
    for (const [, pin, how] of main.matchAll(/\b(R[A-E]\d|GP\d)\.(output|input|on|off|toggle|value|write|read)\(/g)) {
      dirs.set(pin, ["input", "value", "read"].includes(how) && dirs.get(pin) !== "out" ? "in" : "out");
    }
  } else if (language === "basic") {
    for (const [, cmd, pin] of main.matchAll(/^\s*(HIGH|LOW|TOGGLE|OUTPUT|INPUT)\s+(R[A-E]\d|[A-E]\.\d)/gim)) {
      const name = pin.includes(".") ? `R${pin[0].toUpperCase()}${pin[2]}` : pin.toUpperCase();
      dirs.set(name, cmd.toUpperCase() === "INPUT" && dirs.get(name) !== "out" ? "in" : "out");
    }
  }
  for (const [pin, dir] of dirs) {
    if (!portPins.has(pin) || state.pins[pin]?.gpio) continue;
    state.pins[pin] = { ...(state.pins[pin] || {}), gpio: dir };
    imported.push(`${pin} como ${dir === "out" ? "salida" : "entrada"}`);
  }
  return imported;
}

const MOVED = "// [PyxPic Code Configurator] ahora en device_config:";

/** Comenta `#pragma config` y `#define _XTAL_FREQ` (los genera el configurador). Devuelve el texto nuevo o `undefined`. */
function commentDuplicates(text) {
  let changed = false;
  const out = text.replace(/^([ \t]*#\s*(?:pragma\s+config\b|define\s+_XTAL_FREQ\b).*)$/gim, (line) => {
    changed = true;
    return `${MOVED} ${line.trim()}`;
  });
  return changed ? out : undefined;
}

/** Conecta el programa principal con el inicializador generado. */
function integrateC(text, include = includePath("main.c", DRIVER_LAYOUT)) {
  let out = text;
  const changes = [];
  if (![...out.matchAll(/^[ \t]*#\s*include\s*["<]([^">]+)[">]/gm)].some((m) => m[1].replace(/\\/g, "/") === include)) {
    const includes = [...out.matchAll(/^[ \t]*#\s*include\b.*$/gm)];
    const line = `#include "${include}"`;
    if (includes.length) {
      const last = includes.at(-1);
      out = `${out.slice(0, last.index + last[0].length)}\n${line}${out.slice(last.index + last[0].length)}`;
    } else out = `${line}\n${out}`;
    changes.push(line);
  }
  if (!/\bSYSTEM_Initialize\s*\(/.test(out)) {
    const m = /\b(?:void|int)\s+main\s*\([^)]*\)\s*\{[ \t]*\r?\n?/.exec(out);
    if (m) {
      out = `${out.slice(0, m.index + m[0].length)}${m[0].endsWith("\n") ? "" : "\n"}    SYSTEM_Initialize();\n${out.slice(m.index + m[0].length)}`;
      changes.push("SYSTEM_Initialize() al principio de main()");
    }
  }
  return { text: out, changes };
}

module.exports = { detectProject, declaredDevice, languageOf, seed, sourceFor, hzOf, commentDuplicates, integrateC, projectSources, MOVED };
