"use strict";

// Capa 1 del Code Configurator: lee el archivo EDC (edc/<PIC>.PIC, XML) de un Device Family Pack de Microchip y lo
// convierte a un JSON normalizado (registros con sus campos de bit, pines con sus funciones, palabras de configuración
// con sus valores). Nada de esto se escribe a mano: un PIC nuevo es otro EDC.
// Sin dependencias ni VS Code: se prueba con `node --test` y se usa también como CLI:
//   node mcc/edc.js <carpeta del DFP extraído> <PIC16F887> [salida.json]

const fs = require("node:fs");
const path = require("node:path");

// /2: también oscilador (frecuencia máxima), VDD por omisión, programación e ID del dispositivo
const SCHEMA = "pyxpic-mcc-chip/4";

/** Árbol mínimo de un XML: `{ tag, attrs, children }`, sin espacios de nombres (`edc:SFRDef` -> `SFRDef`). */
function parseXml(text) {
  const root = { tag: "#root", attrs: {}, children: [] };
  const stack = [root];
  const tagRe = /<(\/?)([\w:.-]+)((?:\s+[\w:.-]+\s*=\s*(?:"[^"]*"|'[^']*'))*)\s*(\/?)>|<!--[\s\S]*?-->|<\?[\s\S]*?\?>|<!\[CDATA\[[\s\S]*?\]\]>|<![^>]*>/g;
  const attrRe = /([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
  let match;
  while ((match = tagRe.exec(text))) {
    if (!match[2]) continue; // comentario, declaración o CDATA
    const name = match[2].replace(/^[\w.-]+:/, "");
    if (match[1]) {
      // cierre: se sube hasta la etiqueta que cierra (tolera XML mal anidado)
      for (let i = stack.length - 1; i > 0; i--) {
        if (stack[i].tag === name) {
          stack.length = i;
          break;
        }
      }
      continue;
    }
    const attrs = {};
    let a;
    attrRe.lastIndex = 0;
    while ((a = attrRe.exec(match[3]))) attrs[a[1].replace(/^[\w.-]+:/, "")] = decode(a[2] ?? a[3]);
    const node = { tag: name, attrs, children: [] };
    stack[stack.length - 1].children.push(node);
    if (!match[4]) stack.push(node);
  }
  return root;
}

function decode(value) {
  return value.replace(/&(lt|gt|amp|quot|apos|#\d+|#x[0-9a-f]+);/gi, (all, e) => {
    const named = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" }[e.toLowerCase()];
    if (named) return named;
    return String.fromCodePoint(e[1] === "x" || e[1] === "X" ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10));
  });
}

function* walk(node) {
  yield node;
  for (const child of node.children) yield* walk(child);
}

const find = (node, tag) => {
  for (const n of walk(node)) if (n.tag === tag) return n;
  return undefined;
};
const findAll = (node, tag) => [...walk(node)].filter((n) => n.tag === tag);
const num = (value) => (value === undefined || value === "" ? undefined : Number(value));

/**
 * Los campos de un modo (`SFRMode`/`DCRMode`) en orden desde el bit 0: cada `*FieldDef` ocupa `nzwidth` bits y cada
 * `AdjustPoint` salta `offset` bits sin nombre.
 */
function modeFields(mode, fieldTag) {
  const fields = [];
  let pos = 0;
  for (const child of mode.children) {
    if (child.tag === "AdjustPoint") pos += num(child.attrs.offset) || 0;
    else if (child.tag === fieldTag) {
      const width = num(child.attrs.nzwidth) || 1;
      fields.push({ node: child, name: child.attrs.cname || child.attrs.name, pos, width });
      pos += width;
    }
  }
  return fields;
}

/** `(field & 0x7) == 0x6` -> 6. */
function whenValue(when) {
  const match = /==\s*(0x[0-9a-f]+|\d+)/i.exec(when || "");
  return match ? Number(match[1]) : undefined;
}

function registers(tree) {
  const out = {};
  for (const def of findAll(tree, "SFRDef")) {
    const name = def.attrs.cname || def.attrs.name;
    if (!name) continue;
    const control = def.attrs._addr === undefined && /^TRIS(?:IO|[A-E])$/.test(name) && def.attrs.nmmrid !== undefined;
    if (def.attrs._addr === undefined && !control) continue;
    const fields = {};
    const aliases = {};
    for (const mode of findAll(def, "SFRMode")) {
      const main = mode.attrs.id === "DS.0";
      for (const f of modeFields(mode, "SFRFieldDef")) {
        const entry = { pos: f.pos, width: f.width };
        if (main) fields[f.name] = entry;
        else if (!(f.name in fields)) aliases[f.name] = entry;
      }
    }
    const width = num(def.attrs.nzwidth) || 8;
    out[name] = {
      // En la gama base, el operando de TRIS es el número del puerto, no una dirección de TRIS en RAM.
      address: control ? (name === "TRISIO" ? 6 : 5 + name.charCodeAt(4) - 65) : num(def.attrs._addr),
      ...(control ? { control: true } : {}),
      width,
      reset: def.attrs.por || undefined,
      access: def.attrs.access || undefined,
      fields,
      ...(Object.keys(aliases).length ? { aliases } : {}),
    };
  }
  for (const def of findAll(tree, "JoinedSFRDef")) {
    const name = def.attrs.cname || def.attrs.name;
    if (name && !out[name]) out[name] = { address: num(def.attrs._addr), width: num(def.attrs.nzwidth) || 16, joined: true, fields: {} };
  }
  return out;
}

function configWords(tree) {
  return findAll(tree, "DCRDef").map((def) => {
    const mode = find(def, "DCRMode");
    const fields = (mode ? modeFields(mode, "DCRFieldDef") : []).map((f) => {
      const values = f.node.children
        .filter((c) => c.tag === "DCRFieldSemantic" && c.attrs.cname)
        .map((c) => ({ name: c.attrs.cname, value: whenValue(c.attrs.when), desc: c.attrs.desc || "" }))
        .filter((v) => v.value !== undefined);
      return {
        name: f.name,
        desc: f.node.attrs.desc || "",
        pos: f.pos,
        width: f.width,
        // máscara relativa a `pos`: un campo puede no ser contiguo (FOSC del 16F628A es 0x13, bits 0, 1 y 4)
        mask: num(f.node.attrs.mask) ?? (1 << f.width) - 1,
        hidden: f.node.attrs.ishidden === "true" || undefined,
        values,
      };
    }).filter((f) => f.values.length);
    return {
      name: def.attrs.cname || def.attrs.name,
      address: num(def.attrs._addr),
      default: num(def.attrs.default),
      mask: num(def.attrs.impl),
      width: num(def.attrs.nzwidth),
      fields,
    };
  });
}

/** Los pines tal como los da el EDC: el orden de `PinList` es el de un encapsulado (no siempre el DIP). */
function pins(tree) {
  const list = find(tree, "PinList");
  if (!list) return [];
  return list.children
    .filter((c) => c.tag === "Pin")
    .map((pin, index) => {
      const names = pin.children.filter((c) => c.tag === "VirtualPin").map((c) => c.attrs.name);
      return { pin: index + 1, name: names[0] || "NC", functions: names.slice(1) };
    });
}

/** Un encapsulado plausible para el orden del EDC: en los DIP de gama media la pata 1 es MCLR, RA2 o RE3/MCLR. */
function packageName(pinList) {
  const n = pinList.length;
  const first = pinList[0] ? [pinList[0].name, ...pinList[0].functions].map((x) => x.toUpperCase()) : [];
  const dip = first.some((x) => /^(MCLR|RA2|RA3|RE3|RA5|VDD|GP5)$/.test(x));
  return dip ? `PDIP${n}` : `EDC${n}`;
}

function memory(tree) {
  const sum = (tag) => findAll(tree, tag).reduce((total, s) => total + (num(s.attrs.endaddr) - num(s.attrs.beginaddr) || 0), 0);
  const gpr = findAll(tree, "GPRDataSector").filter((s) => !s.attrs.shadowidref);
  return {
    program_words: sum("CodeSector"),
    eeprom_bytes: sum("EEDataSector"),
    ram_bytes: gpr.reduce((t, s) => t + (num(s.attrs.endaddr) - num(s.attrs.beginaddr) || 0), 0),
  };
}

const ARCH = { "16c5x": "baseline", "16xxxx": "mid-range", "16Exxx": "enhanced-mid-range", "18xxxx": "pic18" };

/**
 * `<edc:Oscillator>`: rangos por "modo" del simulador de MPLAB. Su `id` no es el valor de FOSC (en el 18F4550 hay ids
 * 0, 1, 6…11 y FOSC va de 0x0 a 0xE), así que de aquí solo se toma la frecuencia máxima del dispositivo.
 */
function oscillator(tree) {
  const modes = findAll(tree, "OscillatorMode").map((m) => ({ id: num(m.attrs.id), min: num(m.attrs.min), max: num(m.attrs.max) })).filter((m) => m.max);
  return modes.length ? { max: Math.max(...modes.map((m) => m.max)), modes } : undefined;
}

/** `<edc:Programming>`: si admite programación en bajo voltaje (LVP) y desde qué VDD. */
function programming(tree) {
  const p = find(tree, "Programming");
  if (!p) return undefined;
  // haslvp2 no es "admite LVP" (el 16F887 no lo trae y sí tiene LVP): solo se guarda el umbral y la tecnología
  return { lvpThreshold: num(p.attrs.lvpthresh), memory: p.attrs.memtech };
}

/** `<edc:DeviceIDSector>`: el ID que lee un programador y qué valor tiene cada revisión de silicio. */
function deviceId(tree) {
  const d = find(tree, "DeviceIDSector");
  if (!d) return undefined;
  return {
    address: num(d.attrs.beginaddr),
    mask: num(d.attrs.mask),
    value: num(d.attrs.value),
    revisions: d.children.filter((c) => c.tag === "DEVIDToRev").map((c) => ({ rev: c.attrs.revlist, value: num(c.attrs.value) })),
  };
}

/** El JSON normalizado de un EDC. `source` describe de dónde salió (pack y versión). */
function parseEdc(text, source = {}) {
  const tree = parseXml(text);
  const pic = find(tree, "PIC");
  if (!pic) throw new Error("no es un archivo EDC (falta edc:PIC)");
  const vdd = find(tree, "VDD");
  const pinList = pins(tree);
  return {
    schema: SCHEMA,
    device: pic.attrs.name,
    arch: ARCH[pic.attrs.arch] || pic.attrs.arch,
    datasheet: pic.attrs.dsid || undefined,
    source,
    // VDD: el rango absoluto (incluye las versiones LF) y el rango por omisión de las herramientas de Microchip
    vdd: vdd ? { min: num(vdd.attrs.minvoltage), max: num(vdd.attrs.maxvoltage), nominal: num(vdd.attrs.nominalvoltage), defaultMin: num(vdd.attrs.mindefaultvoltage), defaultMax: num(vdd.attrs.maxdefaultvoltage) } : undefined,
    oscillator: oscillator(tree),
    programming: programming(tree),
    deviceId: deviceId(tree),
    memory: memory(tree),
    packages: pinList.length ? [{ name: packageName(pinList), source: "edc", pins: pinList }] : [],
    registers: registers(tree),
    config: configWords(tree),
  };
}

/** Los PIC de un DFP extraído (`<dfp>/edc/*.PIC`), sin las placas de adaptación (`AC1620..._AS_`). */
function listDevices(dfpDir) {
  const dir = path.join(dfpDir, "edc");
  if (!fs.existsSync(dir)) return [];
  return fs.readdirSync(dir)
    .filter((f) => /^PIC\w+\.PIC$/i.test(f))
    .map((f) => f.replace(/\.PIC$/i, "").toUpperCase());
}

/** Nombre y versión de un DFP a partir de su carpeta (`Microchip.PIC16Fxxx_DFP.1.9.176` o `.../PIC16Fxxx_DFP/1.9.176`). */
function packInfo(dfpDir) {
  const base = path.basename(dfpDir);
  const flat = /^(?:Microchip\.)?(.+_DFP)\.(\d+(?:\.\d+)*)$/.exec(base);
  if (flat) return { pack: flat[1], version: flat[2] };
  return { pack: path.basename(path.dirname(dfpDir)), version: base };
}

function loadFromDfp(dfpDir, device) {
  const name = String(device).toUpperCase().replace(/^(?!PIC)/, "PIC");
  const file = path.join(dfpDir, "edc", `${name}.PIC`);
  const text = fs.readFileSync(file, "utf8");
  return parseEdc(text, { ...packInfo(dfpDir), file: `edc/${name}.PIC`, license: "Apache-2.0, Copyright (c) Microchip Technology Inc." });
}

module.exports = { SCHEMA, parseXml, parseEdc, listDevices, packInfo, loadFromDfp, whenValue };

if (require.main === module) {
  const [dfp, device, out] = process.argv.slice(2);
  if (!dfp || !device) {
    console.error("uso: node mcc/edc.js <carpeta del DFP> <PIC> [salida.json]");
    process.exit(2);
  }
  const json = JSON.stringify(loadFromDfp(dfp, device), null, 1);
  if (out) fs.writeFileSync(out, json + "\n");
  else console.log(json);
}
