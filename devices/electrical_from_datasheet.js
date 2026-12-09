#!/usr/bin/env node
"use strict";
// Genera devices/<pic>/datasheet.json de los PIC18F (no LF) con los datos eléctricos que el .atpack no trae: el VDD y la
// frecuencia máxima de la gráfica voltaje-frecuencia (industrial) y el VBOR de cada valor de BORV.
//
//   node devices/electrical_from_datasheet.js <dfp extraído> [familia…] [--out devices] [--datasheets docs/datasheets]
//
// - Solo los PIC18F: las versiones LF tienen otra curva (FMAX = 16,36 MHz/V × (VDD − 2 V) + 4 MHz) y su propia carpeta
//   (devices/pic18lf…), que no se genera.
// - El VBOR va por patrón de bits (BORV1:BORV0 = 01) y se traduce al nombre del valor en el EDC, que cambia por familia
//   (BORV=1 en el 18F4550, BORV=42 en el 18F452); las filas que el datasheet da solo para PIC18LF o como "N/A" quedan
//   como reservadas.
// - Cada número citado (4.2, 5.5, la FMAX, los VBOR) tiene que aparecer en el texto de la página citada
//   (pdftotext -layout, con el número impreso al pie "DSxxxxx-page N"); si no, no se escribe nada.

const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const edc = require("../vscode-pyxpic/mcc/edc");

// VBOR: [bits, min, typ, max] (typ null si la tabla no lo da); "lf" = solo para PIC18LF; "na" = N/A (reservado)
const ALL_NEW = [["01", 4.11, 4.33, 4.55], ["00", 4.36, 4.59, 4.82]];
const LF_NEW = [["11", "lf"], ["10", "lf"], ...ALL_NEW];
const OLD_F = (p) => [["11", "na"], ["10", "na"], ["01", 4.16, null, 4.5], ["00", 4.45, null, 4.83]].map((r) => r);

// Por familia: PDF, documento, PIC18F, la fuente del VDD (parámetro D001 o la figura), la figura industrial con su FMAX,
// el VBOR con su página y las filas por modo de memoria externa (`modes`)
const FAMILIES = {
  "18f1320": { pdf: "PIC18F1220-1320.pdf", ds: "DS30009605G", chips: ["PIC18F1220", "PIC18F1320"], vdd: { param: "D001", page: 233 }, figure: { id: "22-1", page: 231, mhz: 40 },
    vbor: { page: 233, rows: [["11", "na"], ["10", "lf"], ["01", 3.88, 4.22, 4.56], ["00", 4.18, 4.54, 4.90]], conditions: "PIC18F industrial de -10 °C a +85 °C (de -40 °C a -10 °C, BORV = 01 no está especificado)" } },
  "18f1330": { pdf: "PIC18F1230-1330.pdf", ds: "DS39758D", chips: ["PIC18F1230", "PIC18F1330"], vdd: { param: "D001", page: 268 }, figure: { id: "23-1", page: 266, mhz: 40 },
    vbor: { page: 268, rows: [["11", "lf"], ["10", "lf"], ["01", 4.11, 4.33, 4.55], ["00", 4.36, 4.59, 4.82]] } },
  "18f4320": { pdf: "PIC18F2220-4320.pdf", ds: "DS39599G", chips: ["PIC18F2220", "PIC18F2320", "PIC18F4220", "PIC18F4320"], vdd: { param: "D001", page: 308 }, figure: { id: "26-1", page: 306, mhz: 40 },
    vbor: { page: 308, rows: [["11", "na"], ["10", "lf"], ["01", 3.80, 4.22, 4.64], ["00", 4.09, 4.54, 4.99]] } },
  "18f4321": { pdf: "PIC18F2221-4321.pdf", ds: "DS39689F", chips: ["PIC18F2221", "PIC18F2321", "PIC18F4221", "PIC18F4321"], vdd: { param: "D001", page: 336 }, figure: { id: "27-1", page: 334, mhz: 40 },
    vbor: { page: 336, rows: LF_NEW } },
  "18f4431": { pdf: "PIC18F2331-4431.pdf", ds: "DS39616D", chips: ["PIC18F2331", "PIC18F2431", "PIC18F4331", "PIC18F4431"], vdd: { param: "D001", page: 331 }, figure: { id: "26-1", page: 330, mhz: 40 },
    vbor: { page: 331, rows: [["11", "na"], ["10", "lf"], ["01", 3.88, 4.22, 4.56], ["00", 4.18, 4.54, 4.90]], conditions: "PIC18F industrial de -10 °C a +85 °C (de -40 °C a -10 °C, BORV = 01 no está especificado)" } },
  "18f4520": { pdf: "PIC18F2420-4520.pdf", ds: "DS30009631F", chips: ["PIC18F2420", "PIC18F2520", "PIC18F4420", "PIC18F4520"], vdd: { param: "D001", page: 310 }, figure: { id: "26-1", page: 308, mhz: 40 },
    vbor: { page: 310, rows: [["11", "lf"], ["10", "lf"], ["01", 4.11, 4.33, 4.55], ["00", 4.36, 4.59, 4.82]] } },
  "18f4523": { pdf: "PIC18F2423-4523.pdf", ds: "DS39755C", chips: ["PIC18F2423", "PIC18F2523", "PIC18F4423", "PIC18F4523"], vdd: { figure: "4-1", page: 38 }, figure: { id: "4-1", page: 38, mhz: 40 },
    note: "El suplemento DS39755C no trae la tabla de VBOR (remite al datasheet de la familia PIC18F2420/2520/4420/4520)." },
  "18f4450": { pdf: "PIC18F2450-4450.pdf", ds: "DS39760D", chips: ["PIC18F2450", "PIC18F4450"], vdd: { figure: "21-1", page: 268 }, figure: { id: "21-1", page: 268, mhz: 48 },
    vbor: { page: 269, rows: [["11", 2.00, 2.11, 2.22], ["10", 2.65, 2.79, 2.93], ["01", 4.11, 4.33, 4.55], ["00", 4.36, 4.59, 4.82]] } },
  "18f4550": { pdf: "PIC18F2455-4550.pdf", ds: "DS39632E", chips: ["PIC18F2455", "PIC18F2550", "PIC18F4455", "PIC18F4550"], vdd: { param: "D001", page: 369, text: "rated for 4.2V minimum" }, figure: { id: "28-1", page: 368, mhz: 48 },
    vbor: { page: 369, rows: [["11", 2.00, 2.05, 2.16], ["10", 2.65, 2.79, 2.93], ["01", 4.11, 4.33, 4.55], ["00", 4.36, 4.59, 4.82]] } },
  "18f4553": { pdf: "PIC18F2458-4553.pdf", ds: "DS39887C", chips: ["PIC18F2458", "PIC18F2553", "PIC18F4458", "PIC18F4553"], vdd: { figure: "4-1", page: 34 }, figure: { id: "4-1", page: 34, mhz: 48 },
    note: "El suplemento DS39887C no trae la tabla de VBOR (remite al datasheet de la familia PIC18F2455/2550/4455/4550)." },
  "18f458": { pdf: "PIC18F248-458.pdf", ds: "DS41159E", chips: ["PIC18F248", "PIC18F258", "PIC18F448", "PIC18F458"], vdd: { param: "D001", page: 332 }, figure: { id: "27-1", page: 330, mhz: 40 },
    vbor: { page: 332, rows: [["11", "na"], ["10", "na"], ["01", 4.07, null, 4.59], ["00", 4.36, null, 4.92]] } },
  "18f4580": { pdf: "PIC18F2480-4580.pdf", ds: "DS39637D", chips: ["PIC18F2480", "PIC18F2580", "PIC18F4480", "PIC18F4580"], vdd: { param: "D001", page: 423 }, figure: { id: "28-1", page: 422, mhz: 40 },
    vbor: { page: 423, rows: LF_NEW } },
  "18f4620": { pdf: "PIC18F2525-4620.pdf", ds: "DS39626E", chips: ["PIC18F2525", "PIC18F2620", "PIC18F4525", "PIC18F4620"], vdd: { param: "D001", page: 324 }, figure: { id: "26-1", page: 322, mhz: 40 },
    vbor: { page: 324, rows: LF_NEW } },
  "18f4680": { pdf: "PIC18F2585-4680.pdf", ds: "DS30009625D", chips: ["PIC18F2585", "PIC18F2680", "PIC18F4585", "PIC18F4680"], vdd: { param: "D001", page: 405 }, figure: { id: "27-1", page: 404, mhz: 40 },
    vbor: { page: 405, rows: LF_NEW } },
  "18f4685": { pdf: "PIC18F2682-4685.pdf", ds: "DS39761C", chips: ["PIC18F2682", "PIC18F2685", "PIC18F4682", "PIC18F4685"], vdd: { figure: "27-1", page: 420 }, figure: { id: "27-1", page: 420, mhz: 40 },
    vbor: { page: 421, rows: LF_NEW } },
  "18f4610": { pdf: "PIC18F2X1X-4X1X.pdf", ds: "DS39636D", chips: ["PIC18F2410", "PIC18F2510", "PIC18F2515", "PIC18F2610", "PIC18F4410", "PIC18F4510", "PIC18F4515", "PIC18F4610"], vdd: { param: "D001", page: 316 }, figure: { id: "25-1", page: 314, mhz: 40 },
    vbor: { page: 316, rows: LF_NEW } },
  // 8 bits de bus externo (PM = MP/MPB/EM con BW = 8): hasta 20 MHz
  "18f8410": { pdf: "PIC18F6310-8410.pdf", ds: "DS39635C", chips: ["PIC18F6310", "PIC18F6410", "PIC18F8310", "PIC18F8410"], vdd: { param: "D001", page: 354 }, figure: { id: "27-1", page: 352, mhz: 40 },
    modes: { mhz: 20, fields: { PM: ["MP", "MPB", "EM"], BW: ["8"] }, conditions: "modo de memoria externa de 8 bits" },
    vbor: { page: 354, rows: [["11", 1.96, 2.06, 2.16], ["10", 2.64, 2.78, 2.92], ["01", 4.11, 4.33, 4.55], ["00", 4.41, 4.64, 4.87]] } },
  "18f8490": { pdf: "PIC18F6390-8490.pdf", ds: "DS39629C", chips: ["PIC18F6390", "PIC18F6490", "PIC18F8390", "PIC18F8490"], vdd: { param: "D001", page: 351 }, figure: { id: "26-1", page: 350, mhz: 40 },
    vbor: { page: 351, rows: [["11", "lf"], ["10", "lf"], ["01", 4.11, 4.33, 4.55], ["00", 4.36, 4.59, 4.82]] } },
  "18f8493": { pdf: "PIC18F6393-8493.pdf", ds: "DS39896C", chips: ["PIC18F6393", "PIC18F6493", "PIC18F8393", "PIC18F8493"], vdd: { figure: "4-1", page: 44 }, figure: { id: "4-1", page: 44, mhz: 40 },
    note: "El suplemento DS39896C no trae la tabla de VBOR (remite al datasheet de la familia PIC18F6390/6490/8390/8490)." },
  // fuera del modo microcontrolador (MODE = MP/MPB/EM, solo en los de 80 patas) la FMAX baja
  "18f8520": { pdf: "PIC18F6520-8720.pdf", ds: "DS39609C", chips: ["PIC18F6520", "PIC18F8520"], vdd: { param: "D001", page: 308 }, figure: { id: "26-1", page: 306, mhz: 40 },
    modes: { mhz: 25, fields: { MODE: ["MP", "MPB", "EM"] }, conditions: "fuera del modo microcontrolador" },
    vbor: { page: 308, rows: [["11", "na"], ["10", 2.64, null, 2.92], ["01", 4.11, null, 4.55], ["00", 4.41, null, 4.87]] } },
  "18f8720": { pdf: "PIC18F6520-8720.pdf", ds: "DS39609C", chips: ["PIC18F6620", "PIC18F6720", "PIC18F8620", "PIC18F8720"], vdd: { param: "D001", page: 308 }, figure: { id: "26-3", page: 307, mhz: 25 },
    modes: { mhz: 16, fields: { MODE: ["MP", "MPB", "EM"] }, conditions: "fuera del modo microcontrolador" },
    vbor: { page: 308, rows: [["11", "na"], ["10", 2.64, null, 2.92], ["01", 4.11, null, 4.55], ["00", 4.41, null, 4.87]] } },
  "18f8621": { pdf: "PIC18F6525-8621.pdf", ds: "DS39612C", chips: ["PIC18F6525", "PIC18F6621", "PIC18F8525", "PIC18F8621"], vdd: { param: "D001", page: 326 }, figure: { id: "27-1", page: 324, mhz: 40 },
    vbor: { page: 326, rows: [["11", 1.96, null, 2.18], ["10", 2.64, null, 2.92], ["01", 4.11, null, 4.55], ["00", 4.41, null, 4.87]] } },
  "18f8680": { pdf: "PIC18F6585-8680.pdf", ds: "DS30491D", chips: ["PIC18F6585", "PIC18F6680", "PIC18F8585", "PIC18F8680"], vdd: { param: "D001", page: 416 }, figure: { id: "27-1", page: 414, mhz: 40 },
    modes: { mhz: 25, fields: { MODE: ["MP", "MPB", "EM"] }, conditions: "PIC18F8X8X fuera del modo microcontrolador" },
    vbor: { page: 416, rows: [["11", 1.96, null, 2.18], ["10", 2.64, null, 2.92], ["01", 4.11, null, 4.55], ["00", 4.41, null, 4.87]] } },
  // el modo de 8 bits de bus externo se elige en ejecución (MEMCON), no en los fusibles: va como nota
  "18f8722": { pdf: "PIC18F8722-familia.pdf", ds: "DS39646C", chips: ["PIC18F6527", "PIC18F6622", "PIC18F6627", "PIC18F6722", "PIC18F8527", "PIC18F8622", "PIC18F8627", "PIC18F8722"], vdd: { param: "D001", page: 378 }, figure: { id: "28-1", page: 376, mhz: 40 },
    vbor: { page: 378, rows: LF_NEW }, note: "Con la memoria externa en modo de 8 bits la FMAX es de 20 MHz (figura 28-1); ese modo se elige en ejecución y el configurador no lo comprueba." },
  "18f8723": { pdf: "PIC18F8723-familia.pdf", ds: "DS39894B", chips: ["PIC18F6628", "PIC18F6723", "PIC18F8628", "PIC18F8723"], vdd: { figure: "4-1", page: 44 }, figure: { id: "4-1", page: 44, mhz: 40 },
    note: "El suplemento DS39894B no trae la tabla de VBOR (remite al datasheet de la familia PIC18F8722). Con la memoria externa en modo de 8 bits la FMAX es de 20 MHz (figura 4-1)." },
  "18f452": { pdf: "PIC18FXX2.pdf", ds: "DS39564C", chips: ["PIC18F242", "PIC18F252", "PIC18F442", "PIC18F452"], vdd: { param: "D001", page: 261 }, figure: { id: "22-1", page: 260, mhz: 40 },
    vbor: { page: 261, rows: OLD_F() } },
  "18f4539": { pdf: "PIC18FXX39.pdf", ds: "DS30485B", chips: ["PIC18F2439", "PIC18F2539", "PIC18F4439", "PIC18F4539"], vdd: { param: "D001", page: 261 }, figure: { id: "23-1", page: 260, mhz: 40 },
    vbor: { page: 261, rows: OLD_F() } },
};

const args = process.argv.slice(2);
const opt = (name, def) => {
  const i = args.indexOf(name);
  return i >= 0 ? args.splice(i, 2)[1] : def;
};
const out = opt("--out", __dirname);
const dsDir = opt("--datasheets", path.join(__dirname, "..", "docs", "datasheets"));
const [dfp, ...wanted] = args;
if (!dfp) {
  console.error("uso: node devices/electrical_from_datasheet.js <dfp extraído> [familia…] [--out devices] [--datasheets docs/datasheets]");
  console.error(`familias: ${Object.keys(FAMILIES).join(", ")}`);
  process.exit(2);
}

/** El texto de cada página impresa del PDF (por el pie "DSxxxxx-page N"), con los espacios juntados. */
function printedPages(pdf) {
  const text = execFileSync("pdftotext", ["-layout", pdf, "-"], { maxBuffer: 64 * 1024 * 1024 }).toString("utf8");
  const pages = new Map();
  for (const chunk of text.split("\f")) {
    const m = [...chunk.matchAll(/DS\w+-page\s+(\d+)/g)].at(-1);
    if (m) pages.set(Number(m[1]), chunk.replace(/\s+/g, " "));
  }
  return pages;
}

const fmt = (v) => (Number.isInteger(v) ? v.toFixed(1) : String(v));

function build(family, spec, dfpDir) {
  const pages = printedPages(path.join(dsDir, spec.pdf));
  // cada dato citado tiene que estar en el texto de su página
  const need = (page, what, ...needles) => {
    const text = pages.get(page);
    if (!text) throw new Error(`${family}: no hay página ${page} en ${spec.pdf}`);
    for (const n of needles) if (!text.includes(n)) throw new Error(`${family}: "${n}" (${what}) no está en la p.${page} de ${spec.pdf}`);
  };
  const fig = spec.figure;
  need(fig.page, "figura", spec.ds, `FIGURE ${fig.id}:`, "4.2V", `${fig.mhz} MHz`);
  if (spec.modes) need(fig.page, "FMAX por modo", `${spec.modes.mhz} MHz`);
  if (spec.vdd.param) need(spec.vdd.page, "VDD", spec.vdd.param, "4.2", "5.5", ...(spec.vdd.text ? [spec.vdd.text] : []));
  if (spec.vbor) {
    need(spec.vbor.page, "VBOR", "D005", "VBOR");
    for (const [bits, min, typ, max] of spec.vbor.rows) {
      if (typeof min === "number") need(spec.vbor.page, `VBOR ${bits}`, ...[min, typ, max].filter((x) => x != null).map(fmt));
    }
  }
  const figText = `figura ${fig.id}, p.${fig.page}`;
  const result = {};
  for (const chip of spec.chips) {
    const e = edc.loadFromDfp(dfpDir, chip);
    const fields = e.config.flatMap((w) => w.fields);
    const field = (name) => fields.find((f) => f.name === name);
    const base = {
      ...(spec.vdd.param ? { param: spec.vdd.param } : { figure: spec.vdd.figure }), page: spec.vdd.page,
      vdd_min: 4.2, vdd_max: 5.5, fmax_hz: fig.mhz * 1e6,
      conditions: `PIC18F industrial, de -40 °C a +85 °C: hasta ${fig.mhz} MHz (${figText})`,
    };
    const supply = [base];
    // filas por modo de memoria externa: una por combinación de valores que existe en el EDC de este PIC
    if (spec.modes) {
      const entries = Object.entries(spec.modes.fields);
      if (entries.every(([name, values]) => field(name) && values.every((v) => field(name).values.some((x) => x.name === v)))) {
        const combos = entries.reduce((acc, [name, values]) => acc.flatMap((c) => values.map((v) => ({ ...c, [name]: v }))), [{}]);
        for (const when of combos) supply.push({ figure: fig.id, page: fig.page, when, vdd_min: 4.2, vdd_max: 5.5, fmax_hz: spec.modes.mhz * 1e6, conditions: `${spec.modes.conditions}: hasta ${spec.modes.mhz} MHz` });
      }
    }
    const doc = { schema_version: 1, description: "Valores del datasheet que el .atpack de Microchip no trae (características eléctricas y del oscilador). Los usa el Code Configurator; el compilador no lee este archivo. Cada dato cita el parámetro, la tabla o la figura y la página.", document: `${spec.ds} (${spec.pdf.replace(/\.pdf$/, "")})`, supply };
    if (spec.vbor) {
      const borv = field("BORV");
      if (!borv) throw new Error(`${chip}: el EDC no tiene BORV`);
      const vbor = [];
      for (const [bits, min, typ, max] of spec.vbor.rows) {
        const value = borv.values.find((v) => v.value === parseInt(bits, 2));
        if (!value) continue; // el 18F1220 no tiene BORV = 11 en el EDC
        const when = { BORV: value.name };
        if (min === "lf" || min === "na") {
          vbor.push({ param: "D005", page: spec.vbor.page, when, reserved: true, conditions: min === "lf" ? `BORV<1:0> = ${bits}: el datasheet lo especifica solo para PIC18LF` : `BORV<1:0> = ${bits}: reservado (N/A) en PIC18F` });
        } else {
          vbor.push({ param: "D005", page: spec.vbor.page, when, min, ...(typ != null ? { typ } : {}), max, conditions: `BORV<1:0> = ${bits}${spec.vbor.conditions ? `; ${spec.vbor.conditions}` : ""}` });
        }
      }
      doc.vbor = vbor;
    }
    const notes = [spec.note].filter(Boolean);
    if (notes.length) doc.notes = notes;
    result[chip] = doc;
  }
  return result;
}

let ok = true;
for (const family of wanted.length ? wanted : Object.keys(FAMILIES)) {
  const spec = FAMILIES[family];
  if (!spec) {
    console.error(`familia desconocida: ${family}`);
    ok = false;
    continue;
  }
  try {
    for (const [chip, doc] of Object.entries(build(family, spec, dfp))) {
      const dir = path.join(out, chip.toLowerCase());
      fs.mkdirSync(dir, { recursive: true });
      fs.writeFileSync(path.join(dir, "datasheet.json"), `${JSON.stringify(doc, null, 2)}\n`);
      console.log(`${chip}: hasta ${doc.supply[0].fmax_hz / 1e6} MHz, ${doc.vbor ? `${doc.vbor.length} VBOR` : "sin VBOR"}`);
    }
  } catch (error) {
    console.error(error.message);
    ok = false;
  }
}
process.exit(ok ? 0 : 1);
