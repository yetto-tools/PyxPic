#!/usr/bin/env node
"use strict";
// Genera la wiki técnica de los PIC (docs/wiki/): una página por PIC y un índice con el estado de cada dato.
//
//   node devices/wiki.js [--packs carpeta] [--out docs/wiki]
//
// Para cada PIC de gama media (14 bits) y PIC18 que traen los .atpack (las versiones LF comparten los datos de la F):
// - existe:        está en un .atpack (registros, fusibles y patas salen de su EDC: dato oficial)
// - documentado:   el dato que el .atpack no trae está en devices/<pic>/ o en mcc/variants/ con su fuente
// - verificado:    ese dato se revisó contra el datasheet (página citada); lo aportado sin revisar queda "sin verificar"
// - probado:       hay una prueba anotada en docs/wiki/pruebas.json (hardware, XC8, pyxpic build) o un fixture de pruebas
// La wiki se regenera; no se edita a mano. Lo que se edita es pruebas.json y los datos de devices/.

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const catalogLib = require("../vscode-pyxpic/mcc/catalog");

const root = path.join(__dirname, "..");
const args = process.argv.slice(2);
const opt = (name, def) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : def;
};
const out = path.resolve(opt("--out", path.join(root, "docs", "wiki")));
const packsFolder = opt("--packs");
const devicesDir = path.join(root, "devices");
const fixturesDir = path.join(root, "vscode-pyxpic", "test", "fixtures", "mcc");
const ledger = JSON.parse(fs.readFileSync(path.join(root, "docs", "wiki", "pruebas.json"), "utf8")).pruebas;

const V = "verificado";
const S = "sin verificar";
const F = "falta";
const NA = "no aplica";
const MARK = { [V]: "✅", [S]: "🟡", [F]: "❌", [NA]: "—" };

/** Qué buscar en el datasheet cuando un dato falta o está sin verificar. */
const HINT = {
  packages: "Capítulo 1, tabla «Pinout I/O Descriptions»: número de pata en cada encapsulado (PDIP, SOIC, SSOP, QFN, TQFP).",
  modes: "Características eléctricas, tabla «External Clock Timing Requirements», parámetro 1A: frecuencia mínima y máxima de cada modo (LP, XT, HS, EC, RC).",
  internal: "Capítulo del oscilador, registro OSCCON: frecuencia de cada valor de IRCF (o la frecuencia fija y OSCCAL).",
  adc: "Capítulo del ADC, registro ADCON1 (o ANSEL): qué patas quedan analógicas con cada valor de PCFG y dónde van VREF+ y VREF−.",
  dac: "Capítulo del DAC: resolución y registros del nivel (DACxREFH/L).",
  electrical: "Características eléctricas: D001 (VDD por frecuencia o gráfica VDD-frecuencia), D005/35 (VBOR) y tabla de capacitores del cristal.",
};

const cite = (text) => String(text || "").replace(/\s+/g, " ").trim();
const unconfirmed = (text) => /conf[ií]rmal|t[ií]pic|aportad[oa] por el usuario, sin|sin p[aá]gina/i.test(text || "");

/** El estado de cada dato de un PIC. */
function assess(chip) {
  const b = chip.blocks;
  const items = [];
  const add = (key, title, state, detail, source) => items.push({ key, title, state, detail, source });

  add("edc", "Registros, fusibles y patas", V, `${Object.keys(chip.registers).length} registros, ${chip.config.length} palabras de configuración`, `EDC del .atpack (${chip.source?.pack || "DFP"})`);

  const own = chip.packages.filter((p) => p.source === "pyxpic");
  if (own.length) {
    const ok = own.every((p) => /^DS\w+/.test(p.origin || ""));
    add("packages", "Encapsulados", ok ? V : S, own.map((p) => p.name).join(", "), own.map((p) => p.origin).filter(Boolean).join("; "));
  } else add("packages", "Encapsulados", F, `solo el orden de patas del EDC (${chip.packages[0]?.name || "ninguno"})`, "");

  const lim = b.osc.limits;
  add("modes", "Rango de cada modo de oscilador", lim ? (lim.confirmed ? V : S) : F, lim ? Object.entries(lim.modes).map(([m, [lo, hi]]) => `${m} ${hz(lo)}–${hz(hi)}`).join(", ") : "", lim?.source || "");

  const int = b.osc.internal;
  if (!int) add("internal", "Oscilador interno", NA, "no tiene", "");
  else if (int.kind === "unknown") add("internal", "Oscilador interno", F, "el EDC solo dice que existe", "");
  else add("internal", "Oscilador interno", int.confirmed === false ? S : V, int.values.map((v) => hz(v.hz)).join(", "), chip.oscSources || "");

  const adc = b.adc;
  if (!adc) add("adc", "ADC (entradas analógicas)", NA, "no tiene", "");
  else if (!adc.supported) add("adc", "ADC (entradas analógicas)", F, adc.select.unsupported || "el ADC de este PIC tiene otro diseño", "");
  else if (adc.select.kind === "pcfg" || adc.select.kind === "pcfg-mask") add("adc", "ADC (entradas analógicas)", adc.select.confirmed === false ? S : V, `${adc.channels.length} canales, ${adc.bits} bits, ${adc.select.kind === "pcfg" ? "tabla PCFG" : "PCFG por pata"}`, adc.select.source);
  else add("adc", "ADC (entradas analógicas)", V, `${adc.channels.length} canales, ${adc.bits} bits, ${adc.select.kind}`, "registros ANSEL del EDC");

  if (b.dac) add("dac", "DAC", b.dac.supported ? V : F, b.dac.supported ? `${b.dac.bits} bits` : b.dac.unsupported, b.dac.supported ? "EDC del .atpack" : "");

  const ds = chip.datasheet;
  add("electrical", "Datos eléctricos (VDD, VBOR, capacitores)", ds ? (unconfirmed(JSON.stringify(ds)) ? S : V) : F, ds ? [ds.supply?.length && "VDD-frecuencia", ds.vbor && "VBOR", ds.crystal_caps && "capacitores"].filter(Boolean).join(", ") : "", ds?.document || "");
  return items;
}

/** Grupo del índice: PIC10F3xx, PIC16F8xx, PIC18F4xxx, PIC18F4xx (los PIC18 antiguos de 3 cifras)... */
function family(name) {
  const m = /^PIC(1[0268])F(\d)(\d+)/.exec(name);
  return m ? `PIC${m[1]}F${m[2]}${"x".repeat(m[3].length)}` : "Otros";
}

const hz = (v) => (v >= 1e6 ? `${+(v / 1e6).toFixed(3)} MHz` : v >= 1e3 ? `${+(v / 1e3).toFixed(3)} kHz` : `${v} Hz`);

function level(items) {
  const applicable = items.filter((i) => i.state !== NA);
  if (applicable.every((i) => i.state === V)) return V;
  if (applicable.every((i) => i.state !== F)) return S;
  return F;
}
const LEVEL = { [V]: "verificado", [S]: "documentado", [F]: "incompleto" };

function testsFor(name) {
  const list = ledger.filter((t) => t.pic === name);
  const fixture = fs.existsSync(path.join(fixturesDir, `${name.toLowerCase()}.json`));
  return { list, fixture };
}

function testSummary({ list, fixture }) {
  const kinds = [...new Set(list.filter((t) => t.resultado === "ok").map((t) => t.tipo))];
  const parts = [...kinds];
  if (fixture) parts.push("unitarias");
  return parts.length ? parts.join(", ") : "—";
}

function page(chip, entry, items, tests) {
  const L = [];
  L.push(`# ${chip.device}`, "");
  L.push(`> Página generada por \`node devices/wiki.js\`. No se edita a mano: los datos están en \`devices/${chip.device.toLowerCase()}/\`, \`vscode-pyxpic/mcc/variants/\` y \`docs/wiki/pruebas.json\`.`, "");
  L.push(`**Estado: ${LEVEL[level(items)]}.** Arquitectura ${entry.arch}${entry.supported ? "" : ` (el configurador aún no la admite: ${entry.reason})`}.`, "");
  L.push("## Del .atpack", "");
  L.push("| Dato | Valor |", "|---|---|");
  L.push(`| Device Family Pack | ${entry.pack} ${entry.version} |`);
  const m = chip.memory || {};
  for (const [k, v] of Object.entries(m)) if (typeof v === "number") L.push(`| ${k.replace(/_/g, " ")} | ${v} |`);
  if (chip.deviceId?.value !== undefined) L.push(`| Device ID | 0x${chip.deviceId.value.toString(16).toUpperCase().padStart(4, "0")}${chip.deviceId.revisions.length ? ` (revisiones ${chip.deviceId.revisions.map((r) => r.rev).join(", ")})` : ""} |`);
  if (chip.xc8?.errata?.length) L.push(`| Erratas que XC8 corrige | ${chip.xc8.errata.join(", ")} |`);
  if (chip.docs?.datasheet) L.push(`| Datasheet | [${cite(chip.docs.datasheet.title) || "PDF"}](${chip.docs.datasheet.url}) |`);
  for (const e of chip.docs?.errata || []) L.push(`| Erratas | [${cite(e.title) || "PDF"}](${e.url}) |`);
  L.push(`| Compilador PyxPic | ${fs.existsSync(path.join(devicesDir, chip.device.toLowerCase(), "device.json")) ? "sí (Device Pack completo)" : "no: el código del configurador es para XC8"} |`);
  L.push("");
  L.push("## Datos que el .atpack no trae", "");
  L.push("| Dato | Estado | Contenido | Fuente |", "|---|---|---|---|");
  for (const i of items) L.push(`| ${i.title} | ${MARK[i.state]} ${i.state} | ${cite(i.detail) || "—"} | ${cite(i.source) || "—"} |`);
  L.push("");
  const pending = items.filter((i) => (i.state === F || i.state === S) && HINT[i.key]);
  if (pending.length) {
    L.push("## Pendiente", "");
    for (const i of pending) L.push(`- **${i.title}** (${i.state}): ${HINT[i.key]}`);
    L.push("");
  }
  L.push("## Pruebas", "");
  if (!tests.list.length && !tests.fixture) L.push("Ninguna todavía.");
  else {
    L.push("| Tipo | Qué | Resultado | Fecha | Evidencia |", "|---|---|---|---|---|");
    for (const t of tests.list) L.push(`| ${t.tipo} | ${t.que} | ${t.resultado} | ${t.fecha || "—"} | ${t.evidencia || "—"} |`);
    if (tests.fixture) L.push(`| unitarias | el chip está en los fixtures de \`npm test\` (vscode-pyxpic/test/fixtures/mcc) | ok | — | \`npm test\` |`);
  }
  L.push("");
  return L.join("\n");
}

(async () => {
  const store = path.join(os.tmpdir(), "pyxpic-wiki");
  const folders = catalogLib.defaultFolders(packsFolder);
  const cat = await catalogLib.catalog({ folders, store });
  const entries = cat.devices.filter((d) => ["mid-range", "pic18"].includes(d.arch) && /^PIC1[02368]F\d/.test(d.name));
  if (!entries.length) {
    console.error(`No hay .atpack en ${folders.join(", ")}. Indica la carpeta con --packs.`);
    process.exit(1);
  }
  fs.mkdirSync(path.join(out, "pic"), { recursive: true });
  const rows = [];
  for (const entry of entries) {
    const chip = catalogLib.loadChip(entry, { store, devicesDir });
    try {
      chip.oscSources = JSON.parse(fs.readFileSync(path.join(devicesDir, entry.name.toLowerCase(), "oscillator.json"), "utf8")).sources?.[0];
    } catch {
      chip.oscSources = "";
    }
    const items = assess(chip);
    const tests = testsFor(entry.name);
    fs.writeFileSync(path.join(out, "pic", `${entry.name.toLowerCase()}.md`), page(chip, entry, items, tests));
    rows.push({ entry, items, tests, family: family(entry.name) });
  }

  // índice
  const count = (lv) => rows.filter((r) => level(r.items) === lv).length;
  const tested = (kind) => rows.filter((r) => r.tests.list.some((t) => t.tipo === kind && t.resultado === "ok")).length;
  const col = (r, key) => MARK[r.items.find((i) => i.key === key)?.state ?? NA];
  const L = [];
  L.push("# Wiki técnica de los PIC", "");
  L.push("> Generada por `node devices/wiki.js` a partir de los .atpack, de `devices/<pic>/`, de `vscode-pyxpic/mcc/variants/` y de `docs/wiki/pruebas.json`. No se edita a mano.", "");
  L.push("## Cómo se lleva el control", "");
  L.push("- **Existe**: el PIC está en un .atpack de Microchip. Registros, fusibles y patas salen de su EDC y son dato oficial.");
  L.push("- **Documentado**: lo que el .atpack no trae (encapsulados, límites del oscilador, frecuencias internas, tabla del ADC, datos eléctricos) está en `devices/<pic>/` o en `mcc/variants/` con su fuente.");
  L.push("- **Verificado**: ese dato se revisó contra el datasheet, con página citada. Lo aportado sin revisar queda «sin verificar» y el configurador lo avisa.");
  L.push("- **Probado**: hay una prueba en `docs/wiki/pruebas.json` (hardware, XC8, pyxpic build) o el chip está en los fixtures de `npm test`.");
  L.push("", "Para agregar un dato: se escribe en `devices/<pic>/` con su página del datasheet. Para anotar una prueba: se agrega a `pruebas.json` (con evidencia). Después: `node devices/wiki.js`.", "");
  L.push(`Leyenda: ${MARK[V]} verificado · ${MARK[S]} sin verificar · ${MARK[F]} falta · ${MARK[NA]} no aplica`, "");
  L.push("## Resumen", "");
  L.push("| | PIC |", "|---|---|");
  L.push(`| En los .atpack (gama media y PIC18, versión F) | ${rows.length} |`);
  L.push(`| Todo verificado | ${count(V)} |`);
  L.push(`| Todo documentado, algo sin verificar | ${count(S)} |`);
  L.push(`| Con datos que faltan | ${count(F)} |`);
  L.push(`| Probados en hardware | ${tested("hardware")} |`);
  L.push(`| Código del configurador compilado con XC8 | ${tested("xc8")} |`);
  L.push(`| Compilados con pyxpic build | ${tested("pyxpic")} |`);
  L.push("");
  const families = [...new Set(rows.map((r) => r.family))].sort((a, b) => a.localeCompare(b, "en", { numeric: true }));
  for (const fam of families) {
    L.push(`## ${fam}`, "");
    L.push("| PIC | Encapsulados | Osc. modos | Osc. interno | ADC | Eléctricos | Probado | Estado |", "|---|---|---|---|---|---|---|---|");
    for (const r of rows.filter((x) => x.family === fam)) {
      L.push(`| [${r.entry.name}](pic/${r.entry.name.toLowerCase()}.md) | ${col(r, "packages")} | ${col(r, "modes")} | ${col(r, "internal")} | ${col(r, "adc")} | ${col(r, "electrical")} | ${testSummary(r.tests)} | ${LEVEL[level(r.items)]} |`);
    }
    L.push("");
  }
  fs.writeFileSync(path.join(out, "README.md"), L.join("\n"));
  console.log(`${rows.length} PIC: ${count(V)} verificados, ${count(S)} documentados, ${count(F)} incompletos → ${path.relative(root, out)}`);
})().catch((error) => {
  console.error(error.message);
  process.exit(1);
});
