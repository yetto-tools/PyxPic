"use strict";

// Capa 1 del Code Configurator: el catálogo de PIC disponibles. Busca los Device Family Packs de Microchip (`*.atpack` en
// ~/.mchp_packs o la carpeta configurada, o DFP ya extraídos), extrae solo su carpeta `edc/` y guarda el JSON normalizado
// de cada chip en `store` para no volver a leer el XML. Si dos packs traen el mismo PIC gana la versión más nueva.

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFile } = require("node:child_process");
const edc = require("./edc");
const { buildChip } = require("./chip");
const { pdscFile, pdscInfo } = require("./pdsc");
const header = require("./header");

function runTool(executable, args, cwd) {
  return new Promise((resolve) => {
    execFile(executable, args, { cwd, maxBuffer: 8 * 1024 * 1024 }, (error, stdout, stderr) => resolve({ error, stdout: String(stdout), stderr: String(stderr) }));
  });
}

const compareVersions = (a, b) => {
  const pa = String(a).split(".").map(Number);
  const pb = String(b).split(".").map(Number);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) if ((pa[i] || 0) !== (pb[i] || 0)) return (pa[i] || 0) - (pb[i] || 0);
  return 0;
};

/** Las fuentes de DFP en `folders`: `.atpack` sueltos y carpetas que ya tienen `edc/`. */
function findPacks(folders) {
  const packs = [];
  const visit = (dir, depth) => {
    if (!dir || !fs.existsSync(dir) || depth > 3) return;
    if (fs.statSync(dir).isFile()) {
      if (/\.atpack$/i.test(dir)) packs.push({ kind: "atpack", file: dir, ...edc.packInfo(dir.replace(/\.atpack$/i, "")) });
      return;
    }
    if (fs.existsSync(path.join(dir, "edc"))) {
      packs.push({ kind: "dir", dir, ...edc.packInfo(dir) });
      return;
    }
    for (const entry of fs.readdirSync(dir)) visit(path.join(dir, entry), depth + 1);
  };
  for (const folder of folders) visit(folder, 0);
  return packs;
}

/** Las carpetas donde buscar por defecto: lo configurado, ~/.mchp_packs y los packs de MPLAB X. */
function defaultFolders(configured, home = os.homedir()) {
  const list = [];
  if (configured) list.push(configured);
  list.push(path.join(home, ".mchp_packs"));
  for (const base of [process.env.ProgramFiles, process.env["ProgramFiles(x86)"]].filter(Boolean)) {
    const mplab = path.join(base, "Microchip", "MPLABX");
    if (fs.existsSync(mplab)) for (const v of fs.readdirSync(mplab)) list.push(path.join(mplab, v, "packs", "Microchip"));
  }
  return list;
}

/** Extrae `edc/` de un `.atpack` (un ZIP) en `store`; se reutiliza si ya está. Devuelve la carpeta del DFP. */
async function extractEdc(pack, store, run = runTool) {
  if (pack.kind === "dir") return pack.dir;
  const target = path.join(store, "dfp", `${pack.pack}.${pack.version}`);
  // Pinout y Code Configurator pueden pedirlo a la vez: la segunda llamada espera a la primera
  if (!extracting.has(target)) extracting.set(target, extract(pack, target, run).finally(() => extracting.delete(target)));
  return extracting.get(target);
}

const extracting = new Map();

async function extract(pack, target, run) {
  // edc/ y el .pdsc (enlaces al datasheet, erratas y manuales de cada PIC); una extracción vieja sin .pdsc se repite
  if (fs.existsSync(path.join(target, "edc")) && pdscFile(target) && fs.existsSync(path.join(target, "xc8", "pic", "dat", "ini")) && fs.existsSync(path.join(target, "xc8", "pic", "dat", "cfgdata"))) return target;
  fs.rmSync(target, { recursive: true, force: true });
  const partial = `${target}.partial`;
  fs.rmSync(partial, { recursive: true, force: true });
  fs.mkdirSync(partial, { recursive: true });
  const pdsc = `Microchip.${pack.pack}.pdsc`;
  // en Windows el tar del sistema (bsdtar) lee ZIP; el de Git, que puede estar antes en el PATH, no
  const [tool, args] = process.platform === "win32"
    ? [path.join(process.env.SystemRoot || "C:/Windows", "System32", "tar.exe"), ["-xf", pack.file, "-C", partial, "edc", pdsc, "xc8/pic/dat/ini", "xc8/pic/dat/cfgdata"]]
    : process.platform === "darwin" ? ["tar", ["-xf", pack.file, "-C", partial, "edc", pdsc, "xc8/pic/dat/ini", "xc8/pic/dat/cfgdata"]] : ["unzip", ["-q", pack.file, "edc/*", pdsc, "xc8/pic/dat/ini/*", "xc8/pic/dat/cfgdata/*", "-d", partial]];
  const result = await run(tool, args, partial);
  if (result.error) throw new Error(`no se pudo extraer ${pack.file}: ${result.stderr || result.error.message}`);
  fs.renameSync(partial, target);
  return target;
}

/**
 * El catálogo: `{ devices: [{ name, pack, version, dfp }], packs }`. Con varios packs que traen el mismo PIC queda el más nuevo.
 */
async function catalog({ folders, store, run = runTool }) {
  const packs = findPacks(folders);
  const devices = new Map();
  for (const pack of packs) {
    let dfp;
    try {
      dfp = await extractEdc(pack, store, run);
    } catch (error) {
      pack.error = error.message;
      continue;
    }
    for (const name of edc.listDevices(dfp)) {
      const prev = devices.get(name);
      if (!prev || compareVersions(pack.version, prev.version) > 0) devices.set(name, { name, pack: pack.pack, version: pack.version, dfp, file: pack.file, ...support(dfp, name) });
    }
  }
  return { packs, devices: [...devices.values()].sort((a, b) => a.name.localeCompare(b.name, "en", { numeric: true })), signature: packSignature(folders) };
}

/** Arquitecturas del EDC (`edc:arch`) y si el configurador tiene generadores para ellas. */
const ARCHS = {
  "16xxxx": { arch: "mid-range", supported: true },
  "16c5x": { arch: "baseline", supported: true },
  "16Exxx": { arch: "enhanced-mid-range", supported: true },
  "18xxxx": { arch: "pic18", supported: true },
};

/** La arquitectura de un PIC leyendo solo la cabecera de su EDC (`<edc:PIC edc:arch="16xxxx" …>`). */
function support(dfp, name) {
  let arch;
  try {
    const fd = fs.openSync(path.join(dfp, "edc", `${name}.PIC`), "r");
    const buf = Buffer.alloc(2048);
    fs.readSync(fd, buf, 0, buf.length, 0);
    fs.closeSync(fd);
    arch = /edc:arch="([^"]+)"/.exec(buf.toString("utf8"))?.[1];
  } catch {
    arch = undefined;
  }
  const known = ARCHS[arch];
  if (known) return { arch: known.arch, supported: !!known.supported, reason: known.reason };
  return { arch: arch || "desconocida", supported: false, reason: `arquitectura ${arch || "desconocida"}: aún no soportada` };
}

/**
 * Una huella de los .atpack de las carpetas (nombre, tamaño y fecha): si cambia, hay que volver a leer el catálogo.
 * Es barata (solo lista carpetas), así que se calcula cada vez que se abre el configurador o el asistente.
 */
function packSignature(folders) {
  const parts = [];
  for (const pack of findPacks(folders)) {
    try {
      const st = fs.statSync(pack.file || pack.dir);
      parts.push(`${pack.file || pack.dir}|${st.size}|${st.mtimeMs}`);
    } catch {
      parts.push(pack.file || pack.dir);
    }
  }
  return parts.sort().join("\n");
}

/** Familia para agrupar en listas: PIC10F, PIC12F, PIC16F8xx, PIC18F4xx... */
function family(name) {
  const m = /^PIC(1[0268])(L?F|HV|C)(\d)/.exec(name);
  return m ? `PIC${m[1]}${m[2]}${m[3]}xx` : "Otros";
}

/** El JSON normalizado de un PIC, desde la caché de `store` o leyendo su EDC. */
function loadEdc(entry, store) {
  const cache = store && path.join(store, "chips", `${entry.pack}.${entry.version}`, `${entry.name.toLowerCase()}.json`);
  if (cache && fs.existsSync(cache)) {
    try {
      const json = JSON.parse(fs.readFileSync(cache, "utf8"));
      if (json.schema === edc.SCHEMA) return json;
    } catch {
      // caché dañada: se vuelve a leer el EDC
    }
  }
  const json = edc.loadFromDfp(entry.dfp, entry.name);
  if (cache) {
    fs.mkdirSync(path.dirname(cache), { recursive: true });
    fs.writeFileSync(cache, JSON.stringify(json));
  }
  return json;
}

/** El chip del configurador; `devicesDir` (los Device Packs de PyxPic) aporta el encapsulado DIP verificado si existe. */
function loadChip(entry, { store, devicesDir } = {}) {
  // del Device Pack de PyxPic (si existe): el encapsulado DIP verificado y los límites del oscilador del datasheet
  const pack = (file) => {
    if (!devicesDir) return undefined;
    try {
      const full = path.join(devicesDir, entry.name.toLowerCase(), file);
      return fs.existsSync(full) ? JSON.parse(fs.readFileSync(full, "utf8")) : undefined;
    } catch {
      return undefined;
    }
  };
  const chip = buildChip(loadEdc(entry, store), { pyxpicPins: pack("pins.json"), pyxpicPackages: pack("packages.json"), pyxpicOsc: pack("oscillator.json"), pyxpicDevice: pack("device.json"), pyxpicDatasheet: pack("datasheet.json") });
  // del .pdsc del mismo pack: datasheet, erratas y manuales de referencia de este PIC
  chip.docs = entry.dfp ? pdscInfo(entry.dfp, entry.name) : undefined;
  chip.xc8 = entry.dfp ? xc8Ini(entry.dfp, entry.name) : undefined;
  return chip;
}

/**
 * El .ini de XC8 del pack (xc8/pic/dat/ini/<chip>.ini): tamaños de memoria y las erratas de silicio que XC8 corrige
 * solo (ERRATA=FASTINTS…). `undefined` si el pack no lo trae.
 */
function xc8Ini(dfp, device) {
  const file = path.join(dfp, "xc8", "pic", "dat", "ini", `${device.replace(/^PIC/, "").toLowerCase()}.ini`);
  if (!fs.existsSync(file)) return undefined;
  const get = (key) => new RegExp(`^${key}=(.*)$`, "m").exec(fs.readFileSync(file, "utf8"))?.[1]?.trim();
  return {
    settings: xc8Settings(dfp, device),
    arch: get("ARCH"),
    errata: (get("ERRATA") || "").split(",").map((x) => x.trim()).filter(Boolean),
    romWords: get("ROMSIZE") ? parseInt(get("ROMSIZE"), 16) : undefined,
    ramBytes: get("RAMSIZE") ? parseInt(get("RAMSIZE"), 16) : undefined,
  };
}

/**
 * Los ajustes de `#pragma config` que XC8 y PIC-AS conocen de este PIC (xc8/pic/dat/cfgdata/<chip>.cfgdata): `{ AJUSTE: [valores] }`, con los
 * alias de cada nombre. El EDC trae ajustes que el compilador no acepta (DEBUG en el 16F753 y el 12F752): son los únicos que dan
 * "unknown configuration setting". `undefined` si el pack no trae el archivo.
 */
function xc8Settings(dfp, device) {
  const file = path.join(dfp, "xc8", "pic", "dat", "cfgdata", `${device.replace(/^PIC/, "").toLowerCase()}.cfgdata`);
  if (!fs.existsSync(file)) return undefined;
  const settings = {};
  let current;
  for (const line of fs.readFileSync(file, "utf8").split(String.fromCharCode(10))) {
    const [kind, , names] = line.trim().split(":");
    if (kind !== "CSETTING" && kind !== "CVALUE") continue;
    const list = (names || "").split(",").map((x) => x.trim()).filter(Boolean);
    if (kind === "CSETTING") {
      current = [];
      for (const n of list) settings[n] = current;
    } else if (current) current.push(...list);
  }
  return settings;
}

/**
 * Los nombres de la cabecera de XC8 de este PIC (xc8/pic/include/proc/<chip>.h): registros, campos de bits y bits sueltos. Es el mapa de lo
 * que el compilador acepta. Se extrae del .atpack solo ese archivo (los de PIC18 pesan cientos de MB juntos) la primera vez que se pide y
 * queda junto a los demás datos extraídos del pack. `undefined` si el pack no lo trae.
 */
async function loadHeader(entry, { run = runTool } = {}) {
  const rel = `xc8/pic/include/proc/${entry.name.toLowerCase()}.h`;
  const target = path.join(entry.dfp, rel);
  if (!fs.existsSync(target) && entry.file) {
    const [tool, args] = process.platform === "win32"
      ? [path.join(process.env.SystemRoot || "C:/Windows", "System32", "tar.exe"), ["-xf", entry.file, "-C", entry.dfp, rel]]
      : process.platform === "darwin" ? ["tar", ["-xf", entry.file, "-C", entry.dfp, rel]] : ["unzip", ["-q", "-o", entry.file, rel, "-d", entry.dfp]];
    await run(tool, args, entry.dfp);
  }
  return fs.existsSync(target) ? header.parseHeader(fs.readFileSync(target, "utf8")) : undefined;
}

/** ¿Lo compila PyxPic hoy? Solo si hay Device Pack propio; si no, el código generado es para XC8. */
function pyxpicSupports(name, devicesDir) {
  if (!devicesDir) return false;
  try {
    // un PIC18 ya tiene Device Pack (del .atpack), pero el compilador todavía no genera código para él
    return JSON.parse(fs.readFileSync(path.join(devicesDir, name.toLowerCase(), "device.json"), "utf8")).cpu?.core !== "pic18";
  } catch {
    return false;
  }
}

/** Quita del catálogo los PIC de los packs que el usuario dejó de usar (`pyxpic.dfpDisabled`, por nombre de pack) y marca esos packs. */
function applyPackUse(result, disabled = []) {
  const off = new Set(disabled);
  return { ...result, packs: result.packs.map((p) => ({ ...p, disabled: off.has(p.pack) })), devices: result.devices.filter((d) => !off.has(d.pack)) };
}

module.exports = { applyPackUse, packSignature, support, ARCHS, findPacks, defaultFolders, extractEdc, catalog, family, loadEdc, loadChip, pyxpicSupports, compareVersions, xc8Settings, loadHeader };
