"use strict";

// System Module: reloj (fuente y frecuencia), bits de configuración (#pragma config) y OSCILLATOR_Initialize.
// FOSC no se elige a mano: sale de la fuente de reloj, como en MCC.

const calc = require("../calc");
const { opt, header, banner, regWrite } = require("./util");

/** Rangos de frecuencia de los modos de cristal en gama media (DS39582 tabla 17-3, DS41291 tabla 17-2). */
const CRYSTAL = { LP: [5e3, 200e3], XT: [100e3, 4e6], HS: [4e6, 20e6] };

/** El valor (nombre) por omisión de un campo de configuración: el que da la palabra por omisión, con WDT y LVP apagados. */
function defaultValue(word, field) {
  const prefer = { WDTE: "OFF", LVP: "OFF", DEBUG: "OFF", CP: "OFF", CPD: "OFF", WRT: "OFF" }[field.name];
  if (prefer && field.values.some((v) => v.name === prefer)) return prefer;
  const bits = ((word.default ?? 0x3fff) >> field.pos) & field.mask;
  return (field.values.find((v) => v.value === bits) || field.values[0]).name;
}

function defaults(chip) {
  const osc = chip.blocks.osc;
  const internal = osc.sources.find((s) => s.kind === "internal" && !s.clkout) || osc.sources.find((s) => s.kind === "internal");
  const xt = osc.sources.find((s) => s.crystal === "XT");
  const source = internal || xt || osc.sources[0];
  const hz = source?.kind === "internal" && osc.internal?.values?.length ? Math.max(...osc.internal.values.map((v) => v.hz)) : 4e6;
  const config = {};
  for (const word of chip.config) for (const f of word.fields) if (f.name !== "FOSC" && !f.hidden) config[f.name] = defaultValue(word, f);
  return { clock: { source: source?.value, hz }, config };
}

/** El nombre de cada campo -> valor numérico elegido, y la palabra completa. */
function configWords(chip, cfg) {
  return chip.config.map((word) => {
    let value = word.default ?? 0x3fff;
    const settings = [];
    for (const f of word.fields) {
      const name = f.name === "FOSC" ? cfg.clock.source : cfg.config[f.name] ?? defaultValue(word, f);
      const v = f.values.find((x) => x.name === name) || f.values.find((x) => x.name === defaultValue(word, f));
      if (!v) continue;
      value = (value & ~(f.mask << f.pos)) | ((v.value & f.mask) << f.pos);
      if (!f.hidden) settings.push({ field: f.name, value: v.name, desc: v.desc });
    }
    return { name: word.name, address: word.address, value: value & (word.mask ?? 0x3fff), settings };
  });
}

function resolve(chip, cfg) {
  const osc = chip.blocks.osc;
  const source = osc.sources.find((s) => s.value === cfg.clock.source);
  const hz = Number(cfg.clock.hz);
  const messages = [];
  const claims = [];
  const writes = [];
  if (!source) messages.push({ level: "error", text: `La fuente de reloj ${cfg.clock.source} no existe en ${chip.device}.` });
  else {
    if (source.kind === "crystal") {
      const [min, max] = CRYSTAL[source.crystal] || [0, Infinity];
      if (hz < min || hz > max) messages.push({ level: "error", text: `El modo ${source.crystal} admite de ${calc.formatHz(min)} a ${calc.formatHz(max)}; elegiste ${calc.formatHz(hz)}.` });
      claims.push({ fn: "OSC1", dir: "in", label: "cristal" }, { fn: "OSC2", dir: "out", label: "cristal" });
    } else if (source.kind === "external" || source.kind === "rc") {
      claims.push({ fn: "OSC1", dir: "in", label: source.kind === "rc" ? "RC" : "reloj externo" });
      if (source.clkout || (source.kind === "rc" && !/IO|NOCLKOUT/.test(source.value))) claims.push({ fn: "OSC2", dir: "out", label: "CLKOUT" });
    } else if (source.kind === "internal") {
      if (source.clkout) claims.push({ fn: "CLKOUT", dir: "out", label: "CLKOUT" });
      const internal = osc.internal;
      if (internal?.values && !internal.values.some((v) => v.hz === hz)) {
        messages.push({ level: "error", text: `El oscilador interno no da ${calc.formatHz(hz)}; opciones: ${internal.values.map((v) => calc.formatHz(v.hz)).join(", ")}.` });
      }
      if (internal?.kind === "ircf") {
        const v = internal.values.find((x) => x.hz === hz);
        if (v) writes.push({ reg: "OSCCON", field: "IRCF", value: v.ircf });
        if (internal.scs) writes.push({ reg: "OSCCON", field: "SCS", value: 0 });
      }
    }
  }
  const words = configWords(chip, cfg);
  const setting = (name) => words.flatMap((w) => w.settings).find((s) => s.field === name)?.value;
  if (setting("MCLRE") === "ON" || (!chip.config.some((w) => w.fields.some((f) => f.name === "MCLRE")) && chip.pinFor("MCLR"))) claims.push({ fn: "MCLR", dir: "in", label: "MCLR" });
  if (setting("LVP") === "ON") claims.push({ fn: "PGM", dir: "in", label: "LVP" });
  if (setting("DEBUG") === "ON") {
    claims.push({ fn: chip.pinFor("PGC") ? "PGC" : "ICSPCLK", dir: "in", label: "depurador" }, { fn: chip.pinFor("PGD") ? "PGD" : "ICSPDAT", dir: "in", label: "depurador" });
  }
  if (setting("WDTE") === "ON") messages.push({ level: "warning", text: "El watchdog está encendido: el programa tiene que llamar a CLRWDT() con regularidad o el PIC se reinicia." });
  return {
    claims,
    writes,
    init: writes.length ? ["OSCCON"] : [],
    info: [
      { label: "Reloj del sistema (Fosc)", value: calc.formatHz(hz) },
      { label: "Ciclo de instrucción (Fosc/4)", value: calc.formatTime(calc.tcy(hz)) },
      ...words.map((w) => ({ label: `${w.name} (${`0x${w.address.toString(16).toUpperCase()}`})`, value: `0x${w.value.toString(16).toUpperCase().padStart(4, "0")}` })),
    ],
    messages,
    data: { hz, source, words },
  };
}

/** Secciones del System Module, como en MCC: cada ajuste de configuración va a la suya por su nombre. */
const GROUPS = [
  { title: "Oscilador", match: /^(FOSC|IESO|FCMEN|CLKOUTEN|PLLEN|CPUDIV|OSC)/ },
  { title: "WDT", match: /^(WDT|SWDTEN)/ },
  { title: "Reset y alimentación", match: /^(PWRT|MCLR|BOR|STVREN|LPBOR|ZCD)/ },
  { title: "Programming", match: /^(LVP|DEBUG|ICS)/ },
  { title: "Protección de memoria", match: /^(CP|WRT|EBTR)/ },
];

/** Frecuencias habituales de cristal y de reloj externo para el selector editable. */
const COMMON_HZ = [32768, 1e6, 2e6, 3.579545e6, 4e6, 4.194304e6, 6e6, 8e6, 10e6, 11.0592e6, 12e6, 16e6, 20e6];

const cleanDesc = (text) => String(text || "").replace(/\s+bits?$/i, "").trim();

function form(chip, cfg) {
  const osc = chip.blocks.osc;
  const source = osc.sources.find((s) => s.value === cfg.clock.source);
  const hz = Number(cfg.clock.hz);
  const freq = source?.kind === "internal" && osc.internal?.values
    ? { key: "clock.hz", label: "Internal Clock", type: "select", options: osc.internal.values.map((v) => opt(v.hz, calc.formatHz(v.hz))) }
    : { key: "clock.hz", label: source?.kind === "crystal" ? "Frecuencia del cristal" : "External Clock", type: "hz", value: calc.formatHz(hz).replace(" ", ""), options: COMMON_HZ.map((h) => opt(calc.formatHz(h).replace(" ", ""), calc.formatHz(h))) };
  const fields = [
    { section: "Oscilador" },
    { label: "Current System clock", type: "readonly", value: `${calc.formatHz(hz)} · ciclo de instrucción ${calc.formatTime(calc.tcy(hz))}` },
    // como en MCC, la fuente se elige por su descripción; el nombre del valor de FOSC queda entre paréntesis
    { key: "clock.source", label: "Oscillator Select", type: "select", options: osc.sources.map((s) => opt(s.value, `${s.desc || s.value} (${s.value})`)) },
    freq,
  ];
  const settings = chip.config.flatMap((w) => w.fields.filter((f) => !f.hidden && f.name !== "FOSC").map((f) => ({ f, word: w })));
  const grouped = new Map(GROUPS.map((g) => [g.title, []]));
  grouped.set("Otros", []);
  for (const s of settings) grouped.get(GROUPS.find((g) => g.match.test(s.f.name))?.title || "Otros").push(s);
  for (const [title, list] of grouped) {
    if (!list.length) continue;
    if (title !== "Oscilador") fields.push({ section: title });
    for (const { f, word } of list) {
      const value = cfg.config[f.name];
      const names = f.values.map((v) => v.name).sort().join();
      const hint = f.values.find((v) => v.name === value)?.desc;
      if (names === "OFF,ON") {
        // un ajuste ON/OFF es una casilla con su descripción, como "Low-voltage Programming Enable" en MCC
        fields.push({ key: `config.${f.name}`, label: `${cleanDesc(f.desc) || f.name} (${f.name})`, type: "toggle", on: "ON", off: "OFF", value: value === "ON", hint });
      } else {
        fields.push({ key: `config.${f.name}`, label: `${cleanDesc(f.desc) || f.name} (${f.name})`, type: "select", options: f.values.map((v) => opt(v.name, `${v.desc || v.name} (${v.name})`)), hint: word.name === chip.config[0].name ? undefined : word.name });
      }
    }
  }
  return fields;
}

function c(chip, cfg, ctx, r) {
  const words = r.data.words;
  const pragmas = words.map((w) => `// ${w.name} @ 0x${w.address.toString(16).toUpperCase()}\n${w.settings.map((s) => `#pragma config ${s.field} = ${s.value}${" ".repeat(Math.max(1, 28 - s.field.length - s.value.length))}// ${s.desc}`).join("\n")}`).join("\n\n");
  const osc = r.init.length ? r.init.map((reg) => regWrite(ctx, reg)).join("\n") : "    // el reloj lo fijan los bits de configuración (FOSC); no hay registros que escribir";
  return {
    "device_config.h": header("device_config.h", "Frecuencia del reloj para __delay_ms() y __delay_us()", ctx, `#define _XTAL_FREQ ${r.data.hz}`, []),
    "device_config.c": `${banner("device_config.c", "Bits de configuración", ctx)}${pragmas}\n`,
    oscillator: `void OSCILLATOR_Initialize(void)\n{\n${osc}\n}\n`,
  };
}

module.exports = { id: "SYSTEM", title: "System Module", group: "Sistema", fixed: true, available: () => true, defaults, resolve, form, c, configWords };
