"use strict";

// Asistente de proyecto tipo MPLAB X (lógica pura, sin VS Code): los archivos de un proyecto nuevo, la lectura de un
// proyecto de MPLAB X (nbproject/configurations.xml) y un proyecto "prebuilt" a partir de un .hex ya compilado.

const S = require("./state");
const gen = require("./gen");
const { parseXml } = require("./edc");

/** Los lenguajes del asistente y quién los compila. */
const LANGUAGES = [
  { id: "c", label: "C (estilo XC8, API de MCC)", configurator: true, compilers: ["pyxpic", "xc8"] },
  // archs: para qué arquitecturas hay generador (el ensamblador y el SDK de PyxPic son de gama media)
  { id: "asm", label: "Ensamblador PIC-AS", configurator: true, compilers: ["pyxpic", "xc8"], archs: ["mid-range"] },
  { id: "python", label: "Python de PyxPic", configurator: true, compilers: ["pyxpic"], pyxpicOnly: true, archs: ["mid-range"] },
  { id: "basic", label: "BASIC de PyxPic (estilo PICAXE)", configurator: true, compilers: ["pyxpic"], pyxpicOnly: true, archs: ["mid-range"] },
];

const safeName = (name) => String(name || "proyecto").trim().replace(/[^\w.-]+/g, "_") || "proyecto";

/** El programa de partida en ensamblador PIC-AS (el configurador no genera ensamblador). */
function asmTemplate(chip, state) {
  const words = S.SYSTEM.configWords(chip, state.system);
  const config = words.map((w) => `CONFIG ${w.settings.map((s) => `${s.field} = ${s.value}`).join(", ")}`).join("\n");
  return `; ${chip.device} · ensamblador PIC-AS (compila con PyxPic: pyxpic asm, o con pic-as de XC8)
PROCESSOR ${chip.device.replace(/^PIC/, "")}
#include <xc.inc>

${config}

PSECT resetVec, class=CODE, delta=2
resetVec:
    PAGESEL main
    goto    main

PSECT code, class=CODE, delta=2
main:
    ; agrega aquí el programa
    goto    $

END resetVec
`;
}

/**
 * Los archivos de un proyecto nuevo: `{ "ruta": texto }` relativos a la carpeta. `clock` es `{ source, hz }` o nada.
 * Con un lenguaje del configurador, el main sale del mismo generador que usa Generate.
 */
function newProjectFiles({ chip, name, language, compiler, clock }) {
  const lang = LANGUAGES.find((l) => l.id === language) || LANGUAGES[0];
  const state = S.newState(chip, { language: lang.configurator ? lang.id : "c" });
  if (clock?.source) state.system.clock = { source: clock.source, hz: Number(clock.hz) || state.system.clock.hz };
  const files = {};
  const folder = safeName(name);
  if (lang.configurator) {
    const resolved = S.resolve(chip, state);
    const out = gen.generate(chip, state, resolved);
    Object.assign(files, out.files, out.once);
    for (const [rel, patch] of Object.entries(out.patch || {})) {
      const text = patch(files[rel], folder);
      if (text !== undefined) files[rel] = text;
    }
    files[S.FILE] = S.serialize(state);
  } else {
    files["main.s"] = asmTemplate(chip, state);
    files["pyxpic.toml"] = `[project]\nname = "${folder}"\nmain = "main.s"\n`;
  }
  if (compiler && (lang.id === "c" || lang.id === "asm")) files[".vscode/settings.json"] = `${JSON.stringify({ "pyxpic.cAsmCompiler": compiler }, null, 2)}\n`;
  return files;
}

/**
 * Lo que interesa de un proyecto de MPLAB X: el PIC, el compilador y los fuentes. `xml` es nbproject/configurations.xml.
 * `parseXml` no guarda el texto de los nodos, así que los valores sueltos se leen con expresiones.
 */
function parseMplabX(xml) {
  const value = (tag) => new RegExp(`<${tag}>\\s*([^<]+?)\\s*</${tag}>`, "i").exec(xml)?.[1];
  const items = [...xml.matchAll(/<itemPath>\s*([^<]+?)\s*<\/itemPath>/gi)].map((m) => m[1].replace(/\\/g, "/"));
  const tree = parseXml(xml);
  const confName = [...walkNames(tree)].find(Boolean);
  return {
    device: value("targetDevice")?.toUpperCase(),
    toolchain: value("languageToolchain"),
    toolchainVersion: value("languageToolchainVersion"),
    configuration: confName,
    sources: items.filter((p) => /\.(c|s|asm|as)$/i.test(p)),
    headers: items.filter((p) => /\.h$/i.test(p)),
    mcc: items.some((p) => /mcc_generated_files\//i.test(p)),
  };
}

function* walkNames(node) {
  if (node.tag === "conf" && node.attrs.name) yield node.attrs.name;
  for (const c of node.children) yield* walkNames(c);
}

/** pyxpic.toml para un proyecto importado de MPLAB X (el PIC va en el perfil: los fuentes de MPLAB no lo declaran). */
function importToml(info, folderName) {
  const sources = info.sources;
  const main = sources.find((s) => /(^|\/)main\.(c|s|asm)$/i.test(s)) || sources[0];
  const rest = sources.filter((s) => s !== main && /\.c$/i.test(main || "") === /\.c$/i.test(s));
  return `[project]
name = "${safeName(folderName)}"
${main ? `main = "${main}"\n` : ""}${rest.length ? `sources = [${rest.map((s) => `"${s}"`).join(", ")}]\n` : ""}default_target = "mplab"

[target.mplab]
device = "${info.device.replace(/^PIC/, "")}"
`;
}

/** Un proyecto "prebuilt": el .hex copiado y un pyxpic.toml con el PIC, para verificar o grabar sin compilar. */
function prebuiltFiles({ name, device, hexName }) {
  return {
    "pyxpic.toml": `# proyecto con un .hex ya compilado (${hexName}): no hay fuentes que compilar\n[project]\nname = "${safeName(name)}"\ndefault_target = "chip"\n\n[target.chip]\ndevice = "${device.replace(/^PIC/, "")}"\n`,
  };
}

/** Las fuentes de reloj del chip para el paso "Reloj": `[{ value, label, kind, hz: [...] | undefined }]`. */
function clockChoices(chip) {
  const osc = chip.blocks.osc;
  const kinds = { internal: "Oscilador interno", crystal: "Cristal o resonador", external: "Reloj externo (EC)", rc: "Red RC", other: "Otro" };
  return osc.sources.map((s) => ({
    value: s.value,
    label: `${kinds[s.kind]} · ${s.value}`,
    kind: s.kind,
    detail: s.desc,
    hz: s.kind === "internal" ? osc.internal?.values?.map((v) => v.hz) : undefined,
    // las frecuencias comerciales que caben en el rango del modo según el datasheet (Device Pack), y el rango
    ...(() => {
      const range = s.kind === "internal" ? undefined : S.SYSTEM.rangeFor(chip, s);
      const all = require("./variants/crystals.json").hz;
      return range ? { options: all.filter((h) => h >= range.min && h <= range.max), range: { min: range.min, max: range.max, source: range.source, confirmed: range.confirmed } } : {};
    })(),
  }));
}

module.exports = { LANGUAGES, safeName, asmTemplate, newProjectFiles, parseMplabX, importToml, prebuiltFiles, clockChoices };
