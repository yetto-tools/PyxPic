"use strict";

// Compilar C y ensamblador con las herramientas de Microchip (XC8 y su PIC-AS) instaladas en el equipo.
// PyxPic no las incluye. Sin dependencia de VS Code para poder probarlo con `node --test`.

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFile } = require("node:child_process");
const asmfile = require("./asmfile");
const { entryFor } = require("./projectmode");

const EXE = process.platform === "win32" ? ".exe" : "";

/** C (`.c`) o ensamblador PIC-AS (`.s`, `.S`, `.asm`). */
function kindOf(file) {
  if (/\.c$/i.test(file)) return "c";
  return /\.(s|asm)$/i.test(file) ? "asm" : undefined;
}

/** Fuentes C/ASM del pyxpic.toml que contiene el archivo activo. */
function projectFiles(file) {
  let dir = path.dirname(file);
  for (;;) {
    const toml = path.join(dir, "pyxpic.toml");
    if (fs.existsSync(toml)) {
      let text;
      let main;
      try {
        text = fs.readFileSync(toml, "utf8");
        main = entryFor(toml, text);
      } catch { return [file]; }
      const sourceText = /^\s*sources\s*=\s*\[([^\]]*)\]/m.exec(text)?.[1] || "";
      const entries = [...(main ? [main] : []), ...[...sourceText.matchAll(/"([^"]+)"/g)].map((m) => m[1])];
      const here = path.resolve(file).toLowerCase();
      const listed = entries.some((e) => !e.includes("*") ? path.resolve(dir, e).toLowerCase() === here : here.endsWith(e.slice(e.indexOf("*") + 1).toLowerCase()));
      if (!listed) return [file];
      const files = [];
      for (const entry of entries) {
        if (!entry.includes("*")) files.push(path.resolve(dir, entry));
        else {
          const folder = path.resolve(dir, path.dirname(entry));
          const suffix = entry.slice(entry.indexOf("*") + 1).toLowerCase();
          if (fs.existsSync(folder)) for (const name of fs.readdirSync(folder)) if (name.toLowerCase().endsWith(suffix)) files.push(path.join(folder, name));
        }
      }
      const kind = kindOf(file);
      return [...new Set(files)].filter((f) => kindOf(f) === kind);
    }
    const up = path.dirname(dir);
    if (up === dir) return [file];
    dir = up;
  }
}

const versions = (dir) => {
  try {
    return fs.readdirSync(dir).sort((a, b) => b.localeCompare(a, undefined, { numeric: true }));
  } catch {
    return [];
  }
};

const programFiles = () => [process.env.ProgramFiles, process.env["ProgramFiles(x86)"]].filter(Boolean);

/** `xc8-cc` y `pic-as`: la ruta configurada de pic-as, el PATH o la instalación habitual (la versión más nueva). */
function findToolchain(picAsPath, env = process.env) {
  const roots = [];
  if (picAsPath) roots.push(path.resolve(picAsPath, "../../.."));
  for (const dir of String(env.PATH || env.Path || "").split(path.delimiter)) {
    if (dir && fs.existsSync(path.join(dir, `xc8-cc${EXE}`))) roots.push(path.dirname(path.resolve(dir)));
  }
  const bases = [...programFiles().map((p) => path.join(p, "Microchip", "xc8")), "/opt/microchip/xc8", "/Applications/microchip/xc8"];
  for (const base of bases) roots.push(...versions(base).map((v) => path.join(base, v)));
  for (const root of roots) {
    const xc8cc = path.join(root, "bin", `xc8-cc${EXE}`);
    const picAs = picAsPath || path.join(root, "pic-as", "bin", `pic-as${EXE}`);
    if (fs.existsSync(xc8cc) && fs.existsSync(picAs)) return { xc8cc, picAs };
  }
  return undefined;
}

/** La carpeta `xc8` del Device Family Pack más nuevo que conoce el chip. */
function findDfp(device, configured, home = os.homedir()) {
  const header = path.join("pic", "include", "proc", `pic${device.toLowerCase()}.h`);
  const known = (dir) => fs.existsSync(path.join(dir, header));
  const inside = (base) => {
    for (const family of versions(base).filter((name) => name.endsWith("_DFP"))) {
      for (const version of versions(path.join(base, family))) {
        const dfp = path.join(base, family, version, "xc8");
        if (known(dfp)) return dfp;
      }
    }
    return undefined;
  };
  // lo configurado puede ser la carpeta `xc8`, la de la versión o una que contenga varios packs
  if (configured) return [configured, path.join(configured, "xc8")].find(known) || inside(configured) || configured;
  const packs = [path.join(home, ".mchp_packs", "Microchip")];
  for (const root of [...programFiles().map((p) => path.join(p, "Microchip", "MPLABX")), path.resolve("/Microchip/MPLABX")]) {
    packs.push(...versions(root).map((v) => path.join(root, v, "packs", "Microchip")));
  }
  for (const base of packs) {
    const dfp = inside(base);
    if (dfp) return dfp;
  }
  return undefined;
}

/**
 * Como `findDfp`, pero si lo configurado es un `.atpack` (o una carpeta que solo tiene `.atpack`) lo extrae en `store`.
 * Un `.atpack` es un ZIP; se extrae una vez y se reutiliza.
 */
async function resolveDfp(device, configured, store, run = runTool, home = os.homedir()) {
  // 1. lo que indica el ajuste (un .atpack, la carpeta xc8 o una carpeta con DFP o .atpack), si conoce el chip
  if (configured) {
    let packs = [];
    if (/\.atpack$/i.test(configured)) packs = [configured];
    else {
      const found = findDfp(device, configured);
      if (found && (found !== configured || fs.existsSync(path.join(found, "pic")))) return found;
      packs = versions(configured).filter((name) => /\.atpack$/i.test(name)).map((name) => path.join(configured, name));
    }
    const dfp = await extractFrom(packs, device, store, run);
    if (dfp) return dfp;
  }
  // 2. si el ajuste no conoce el chip (o no hay ajuste): los DFP instalados y los `.atpack` sueltos de ~/.mchp_packs, los de la familia del chip primero
  //    (los duplicados «nombre (1).atpack» se saltan)
  const found = findDfp(device, undefined, home);
  if (found) return found;
  const folder = path.join(home, ".mchp_packs");
  const family = dfpFamily(device);
  const all = versions(folder).filter((name) => /\.atpack$/i.test(name) && !/ \(\d+\)\.atpack$/i.test(name));
  const ordered = [...all.filter((name) => name.includes(`${family}.`)), ...all.filter((name) => !name.includes(`${family}.`))];
  return extractFrom(ordered.map((name) => path.join(folder, name)), device, store, run);
}

/** Extrae (una vez) cada `.atpack` y devuelve la carpeta `xc8` del primero que conoce el chip. */
async function extractFrom(packs, device, store, run) {
  for (const pack of packs) {
    const target = path.join(store, path.parse(pack).name);
    // una carpeta vacía (extracción interrumpida o limpiada) no se reutiliza
    if (!fs.existsSync(target) || !fs.readdirSync(target).length) {
      fs.rmSync(target, { recursive: true, force: true });
      // se extrae aparte y se renombra al final: una extracción a medias no se reutiliza
      const partial = `${target}.partial`;
      fs.rmSync(partial, { recursive: true, force: true });
      fs.mkdirSync(partial, { recursive: true });
      // en Windows, el tar del sistema (bsdtar) lee ZIP; el de Git, que puede estar antes en el PATH, no
      const [tool, args] = process.platform === "win32" ? [path.join(process.env.SystemRoot || "C:/Windows", "System32", "tar.exe"), ["-xf", pack, "-C", partial]]
        : process.platform === "darwin" ? ["tar", ["-xf", pack, "-C", partial]] : ["unzip", ["-q", pack, "-d", partial]];
      const result = await run(tool, args, partial);
      if (result.error) throw new Error(`no se pudo extraer ${pack}: ${result.stderr || result.error.message}`);
      fs.renameSync(partial, target);
    }
    const dfp = findDfp(device, target);
    if (dfp !== target) return dfp;
  }
  return undefined;
}

/** Dónde bajar los Device Family Packs (`.atpack`) de Microchip. */
const DFP_DOWNLOAD_URL = "https://packs.download.microchip.com/";

/** La familia de DFP de un chip, como figura en el nombre del `.atpack`: `12F675` -> `PIC10-12Fxxx_DFP`. */
function dfpFamily(device) {
  const name = chipName(device) || String(device || "").toUpperCase();
  if (/^1[02]F[0-9]/.test(name) && !/^1[02]F1\d{3}/.test(name)) return "PIC10-12Fxxx_DFP";
  if (/^(12|16)LF?1\d{3}|^1[26]F1\d{3}/.test(name)) return "PIC12-16F1xxx_DFP";
  if (/^1[26]C/.test(name)) return "PIC12-16Cxxx_DFP";
  if (/^16/.test(name)) return "PIC16Fxxx_DFP";
  if (/^18F\d+K/.test(name)) return "PIC18F-K_DFP";
  if (/^18/.test(name)) return "PIC18Fxxxx_DFP";
  return "PIC16Fxxx_DFP";
}

/** `16f887`, `PIC16F887` -> `16F887`. */
function chipName(text) {
  const match = /^\s*(?:PIC)?(1[0268](?:L?F|C|HV)\w+)\s*$/i.exec(String(text || ""));
  return match ? match[1].toUpperCase() : undefined;
}

/** El PIC que declara el fuente: `PROCESSOR 16F887` en ensamblador, `// PIC: 16F887` en C. */
function declaredDevice(file, text) {
  const match = kindOf(file) === "asm" ? /^\s*PROCESSOR\s+(\w+)/im.exec(text) : /^\s*\/[/*]\s*PIC:\s*(\w+)/im.exec(text);
  return match ? chipName(match[1]) : undefined;
}

/** Las opciones del enlazador que piden los psect habituales: sin ellas el código no queda en el vector de reset. */
function linkerOptions(text) {
  const options = [];
  const psect = (names) => {
    const declaration = new RegExp(`^[ \\t]*PSECT[ \\t]+(${names})\\b([^;\\r\\n]*)`, "im").exec(text);
    return declaration && !/,\s*abs\s*(?:,|$)/i.test(declaration[2]) ? declaration[1] : undefined;
  };
  const reset = psect("resetVec|resetvec|reset_vec");
  const interrupt = psect("intEntry|intentry|isrVec|interrupt_vec");
  if (reset) options.push(`-Wl,-p${reset}=0h`);
  if (interrupt) options.push(`-Wl,-p${interrupt}=4h`);
  return options;
}

/** Dónde queda cada cosa: `build/nombre.hex` junto al fuente y los intermedios en `build/xc8/`. */
function layout(file) {
  const out = path.join(path.dirname(file), "build");
  const stem = path.parse(file).name;
  return { work: path.join(out, "xc8", path.basename(file).replace(/\W/g, "_")), hex: path.join(out, `${stem}.hex`), asm: path.join(out, `${stem}.S`), stem };
}

function command({ file, text, device, tools, dfp, extra = [] }) {
  const { stem } = layout(file);
  const common = [`-mcpu=${device}`, `-mdfp=${dfp}`];
  const files = projectFiles(file);
  if (kindOf(file) === "c") return { executable: tools.xc8cc, args: [...common, ...extra, "-o", `${stem}.elf`, ...files] };
  // solo `.S` en mayúscula pasa por el preprocesador sin pedirlo (hace falta para `#include <xc.inc>`)
  const preprocess = file.endsWith(".S") ? [] : ["-xassembler-with-cpp"];
  return { executable: tools.picAs, args: [...common, ...preprocess, ...linkerOptions(text), ...extra, "-o", `${stem}.elf`, ...files] };
}

/** `archivo:línea:columna: error: texto` (C) y `archivo:línea:: warning: (n) texto` (PIC-AS), del archivo compilado. */
function diagnostics(output, file) {
  const name = path.basename(file).toLowerCase();
  const items = [];
  for (const line of String(output).split(/\r?\n/)) {
    const match = /^(.+?):(\d+):(\d*):? (error|warning): (.*)$/.exec(line);
    if (!match || path.basename(match[1]).toLowerCase() !== name) continue;
    items.push({ line: Math.max(0, Number(match[2]) - 1), column: Math.max(0, Number(match[3] || 1) - 1), severity: match[4], message: match[5] });
  }
  return items;
}

/** El .hex tiene datos en la dirección 0 (el vector de reset). */
function hasResetVector(hex) {
  let upper = 0;
  for (const line of String(hex).split(/\r?\n/)) {
    if (!line.startsWith(":")) continue;
    const count = parseInt(line.slice(1, 3), 16);
    const address = parseInt(line.slice(3, 7), 16);
    const type = line.slice(7, 9);
    if (type === "04") upper = parseInt(line.slice(9, 13), 16);
    if (type === "00" && upper === 0 && address === 0 && count > 0) return true;
  }
  return false;
}

/**
 * Compila `file`. Devuelve `{ ok, output, hex, asm, warnings }`; `asm` solo en C (el que genera XC8).
 * `run(executable, args, cwd)` se puede sustituir en las pruebas.
 */
async function build(options, run = runTool) {
  const { file } = options;
  const out = layout(file);
  fs.mkdirSync(out.work, { recursive: true });
  const produced = path.join(out.work, `${out.stem}.hex`);
  fs.rmSync(produced, { force: true });
  const { executable, args } = command(options);
  const result = await run(executable, args, out.work);
  const output = `${result.stdout}${result.stderr}`;
  if (result.error || !fs.existsSync(produced)) return { ok: false, output: output || result.error?.message || "no se generó el .hex", warnings: [] };
  fs.copyFileSync(produced, out.hex);
  const warnings = [];
  if (!hasResetVector(fs.readFileSync(out.hex, "utf8"))) warnings.push("el .hex no tiene código en el vector de reset (0x0000): revisa los PSECT y las opciones -Wl.");
  let asm;
  const generated = path.join(out.work, `${out.stem}.s`);
  if (kindOf(file) === "c" && fs.existsSync(generated)) {
    if (asmfile.generated(out.asm)) {
      fs.writeFileSync(out.asm, `${asmfile.MARK} desde ${path.basename(file)} (ensamblador de XC8).\n${fs.readFileSync(generated, "utf8")}`);
      asm = out.asm;
    } else warnings.push(`${out.asm} no lo generó PyxPic: no se sobrescribe.`);
  }
  return { ok: true, output, hex: out.hex, asm, warnings };
}

function runTool(executable, args, cwd) {
  return new Promise((resolve) => {
    execFile(executable, args, { cwd, maxBuffer: 8 * 1024 * 1024 }, (error, stdout, stderr) => resolve({ error, stdout: String(stdout), stderr: String(stderr) }));
  });
}

module.exports = { DFP_DOWNLOAD_URL, dfpFamily, kindOf, findToolchain, findDfp, resolveDfp, chipName, declaredDevice, linkerOptions, layout, command, diagnostics, hasResetVector, build };
