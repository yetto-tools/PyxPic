"use strict";

// System Module: reloj (fuente y frecuencia), bits de configuración (#pragma config) y OSCILLATOR_Initialize.
// FOSC no se elige a mano: sale de la fuente de reloj, como en MCC.

const calc = require("../calc");
const { opt, header, banner, regWrite } = require("./util");

/** El modo de la tabla de límites para una fuente de FOSC: el cristal (LP/XT/HS, o HSPLL/XTPLL con PLL), EC o RC. */
const modeOf = (source) => (source?.kind === "crystal" ? `${source.crystal}${source.pll ? "PLL" : ""}` : source?.kind === "external" ? "EC" : source?.kind === "rc" ? "RC" : undefined);

/**
 * La frecuencia del sistema (Fosc) a partir de la entrada (cristal o reloj externo) y los fusibles:
 * - 18F2455/4550 (PLLDIV y CPUDIV): con PLL, cristal ÷ PLLDIV = 4 MHz → PLL de 96 MHz → ÷ CPUDIV; sin PLL, el oscilador
 *   primario ÷ CPUDIV (DS39632E 2.2.5: "a fixed 96 MHz reference clock from a fixed 4 MHz input").
 * - HSPLL del resto de PIC18: entrada × 4 (DS39631 2.5.1: "multiplies the oscillator output frequency by 4").
 * - Sin PLL ni divisores (gama media, oscilador interno): Fosc = entrada.
 */
function clockTree(chip, source, hz, setting) {
  const f = calc.formatHz;
  const messages = [];
  if (!source || source.kind === "internal") return { fosc: hz, steps: [], messages };
  const cpudiv = /^OSC(\d)_PLL(\d)$/.exec(setting("CPUDIV") || "");
  const plldiv = setting("PLLDIV");
  if (cpudiv && plldiv !== undefined) {
    const primary = Number(cpudiv[1]);
    const post = Number(cpudiv[2]);
    if (source.pll) {
      const n = Number(plldiv);
      const pllIn = hz / n;
      if (Math.abs(pllIn - 4e6) > 1) {
        const field = chip.config.flatMap((w) => w.fields).find((x) => x.name === "PLLDIV");
        const good = field?.values.find((v) => Math.abs(hz / Number(v.name) - 4e6) < 1);
        messages.push({ level: "error", text: `El PLL necesita 4 MHz a su entrada: ${f(hz)} ÷ ${n} (PLLDIV) da ${f(pllIn)}. ${good ? `Usa PLLDIV = ${good.name} (${good.desc || `÷${good.name}`}).` : `Con ${f(hz)} ningún PLLDIV da 4 MHz: usa un cristal múltiplo de 4 MHz (4, 8, 12, 16, 20, 24, 40 o 48 MHz).`}` });
      }
      const usb = setting("USBDIV") === "2" ? "96 MHz ÷ 2 = 48 MHz (USBDIV)" : undefined;
      return { fosc: 96e6 / post, steps: [`${f(hz)} ÷ ${n} (PLLDIV) = ${f(pllIn)}`, "PLL → 96 MHz", `÷ ${post} (CPUDIV) = ${f(96e6 / post)}`], messages, usb };
    }
    return { fosc: hz / primary, steps: primary > 1 ? [`${f(hz)} ÷ ${primary} (CPUDIV) = ${f(hz / primary)}`] : [], messages };
  }
  if (source.pll) return { fosc: hz * 4, steps: [`${f(hz)} × 4 (PLL) = ${f(hz * 4)}`], messages };
  return { fosc: hz, steps: [], messages };
}

/**
 * El rango seguro de frecuencia de una fuente según el datasheet del PIC (`chip.blocks.osc.limits`), recortado al máximo
 * del dispositivo: `{ min, max, mode, source, confirmed }`. `undefined` para el oscilador interno (tiene su lista) y cuando
 * el Device Pack no trae ese modo: no se inventa un rango.
 */
function rangeFor(chip, source, grade) {
  const limits = chip.blocks.osc.limits;
  const mode = modeOf(source);
  if (!mode || !limits) return undefined;
  // con grados de velocidad, el del chip elegido (o el más bajo, que es el seguro)
  const g = limits.byGrade?.[grade] || limits.byGrade?.[limits.grades?.[0]];
  const modes = g?.modes || limits.modes;
  if (!modes[mode]) return undefined;
  const [min, max] = modes[mode];
  return { min, max: Math.min(max, g?.max ?? limits.max), mode, source: limits.source, confirmed: limits.confirmed, grade: g ? grade || limits.grades[0] : undefined };
}

/** Las frecuencias habituales de cristal/reloj que caben en un rango (para sugerirlas). */
const fitting = (range) => COMMON_HZ.filter((h) => h >= range.min && h <= range.max);
const internalFrequencies = (osc, source) => source.fixedHz ? [source.fixedHz] : osc.internal?.values?.map(({ hz }) => hz);

/**
 * Deja la frecuencia en un valor seguro para la fuente elegida: al pasar de HS 20 MHz a XT queda en 4 MHz, al elegir el
 * oscilador interno en una de sus frecuencias. Devuelve el texto de lo que cambió o `undefined`.
 */
function fitClock(chip, cfg) {
  const source = chip.blocks.osc.sources.find((s) => s.value === cfg.clock.source);
  const hz = Number(cfg.clock.hz);
  if (source?.kind === "internal") {
    const values = internalFrequencies(chip.blocks.osc, source);
    if (values?.length && !values.includes(hz)) {
      cfg.clock.hz = values.includes(4e6) ? 4e6 : Math.max(...values);
      return `${calc.formatHz(cfg.clock.hz)}`;
    }
    return undefined;
  }
  const range = rangeFor(chip, source, cfg.clock.grade);
  let changed;
  if (range && !(hz >= range.min && hz <= range.max)) {
    const options = fitting(range);
    cfg.clock.hz = options.length ? options.reduce((best, h) => (Math.abs(h - hz) < Math.abs(best - hz) ? h : best)) : Math.min(Math.max(hz, range.min), range.max);
    changed = calc.formatHz(cfg.clock.hz);
  }
  // 18F4550: con PLL, PLLDIV tiene que dejar 4 MHz a la entrada del PLL
  const plldiv = chip.config.flatMap((w) => w.fields).find((x) => x.name === "PLLDIV");
  if (source?.pll && plldiv) {
    const good = plldiv.values.find((v) => Math.abs(Number(cfg.clock.hz) / Number(v.name) - 4e6) < 1);
    if (good && cfg.config.PLLDIV !== good.name) {
      cfg.config.PLLDIV = good.name;
      changed = `${changed ? `${changed} y ` : ""}PLLDIV = ${good.name}`;
    }
  }
  return changed;
}

/** El nombre del campo de configuración del oscilador (FOSC, FOSC0...): lo fija la fuente de reloj. */
const oscField = (chip) => chip.blocks.osc.field?.name;

/** El valor (nombre) por omisión de un campo de configuración: el que da la palabra por omisión, con WDT y LVP apagados. */
function defaultValue(word, field) {
  const prefer = { WDT: "OFF", WDTE: "OFF", XINST: "OFF", LVP: "OFF", DEBUG: "OFF", CP: "OFF", CPD: "OFF", WRT: "OFF" }[field.name];
  if (prefer && field.values.some((v) => v.name === prefer)) return prefer;
  const bits = ((word.default ?? 0x3fff) >> field.pos) & field.mask;
  return (field.values.find((v) => v.value === bits) || field.values[0]).name;
}

function defaults(chip) {
  const osc = chip.blocks.osc;
  const internal = osc.sources.find((s) => s.kind === "internal" && !s.clkout) || osc.sources.find((s) => s.kind === "internal");
  const xt = osc.sources.find((s) => s.crystal === "XT");
  const source = internal || xt || osc.sources[0];
  const hz = source?.kind === "internal" ? Math.max(...(internalFrequencies(osc, source) ?? [4e6])) : 4e6;
  const config = {};
  for (const word of chip.config) for (const f of word.fields) if (f.name !== oscField(chip) && !f.hidden) config[f.name] = defaultValue(word, f);
  return { clock: { source: source?.value, hz, vdd: 5 }, config };
}

/** El nombre de cada campo -> valor numérico elegido, y la palabra completa. */
/** ¿Acepta XC8 este ajuste en `#pragma config`? El EDC puede traer ajustes que el compilador no conoce; sin el cfgdata del pack se supone que sí. */
function knownToXc8(chip, field) {
  const known = chip.xc8?.settings;
  return !known || !!known[field];
}

function configWords(chip, cfg) {
  return chip.config.map((word) => {
    let value = word.default ?? 0x3fff;
    const settings = [];
    for (const f of word.fields) {
      const name = f.name === oscField(chip) ? cfg.clock.source : cfg.config[f.name] ?? defaultValue(word, f);
      const v = f.values.find((x) => x.name === name) || f.values.find((x) => x.name === defaultValue(word, f));
      if (!v) continue;
      value = (value & ~(f.mask << f.pos)) | ((v.value & f.mask) << f.pos);
      if (!f.hidden && knownToXc8(chip, f.name)) settings.push({ field: f.name, value: v.name, desc: v.desc });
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
    // la frecuencia tiene que estar en el rango del modo según el datasheet; si no, se dice qué modo sí la admite
    const range = rangeFor(chip, source, cfg.clock.grade);
    if (range && !(hz >= range.min && hz <= range.max)) {
      const other = osc.sources.filter((s) => s.kind === source.kind && s.value !== source.value).map((s) => ({ s, r: rangeFor(chip, s, cfg.clock.grade) })).find(({ r }) => r && hz >= r.min && hz <= r.max);
      const limits = chip.blocks.osc.limits;
      const over = limits && hz > limits.max ? ` ${chip.device} funciona hasta ${calc.formatHz(limits.max)}.` : "";
      messages.push({
        level: "error",
        text: `${calc.formatHz(hz)} está fuera del rango seguro del modo ${range.mode}${range.grade ? ` en el grado ${range.grade}` : ""}: de ${calc.formatHz(range.min)} a ${calc.formatHz(range.max)} (${shortRef(range.source)}).${over}${other ? ` Usa ${other.s.value} (${calc.formatHz(other.r.min)} a ${calc.formatHz(other.r.max)}).` : ""}${range.grade && chip.blocks.osc.limits.grades.at(-1) !== range.grade ? ` Si tu chip es de otro grado (${chip.blocks.osc.limits.grades.join(", ")}), elígelo en "Grado de velocidad".` : ""}`,
      });
    }
    // lo que el .atpack no trae y el Device Pack tampoco: se dice, no se inventa
    const DATA = "Entorno → Generar Device Pack desde un DFP / Editar Device Pack (oscillator.json)";
    const lim = chip.blocks.osc.limits;
    // el máximo del PIC siempre se comprueba (sale del EDC del .atpack aunque no haya Device Pack)
    if (lim && hz > lim.max && !(range && hz > range.max)) messages.push({ level: "error", text: `${calc.formatHz(hz)} supera la frecuencia máxima de ${chip.device}: ${calc.formatHz(lim.max)} (${shortRef(lim.source)}).` });
    if (!lim && source.kind !== "internal") messages.push({ level: "warning", text: `Sin límites de frecuencia para ${chip.device}: el .atpack no los trae (están en la tabla de características AC del datasheet). Créalos en su Device Pack: ${DATA}.` });
    else if (range && !range.confirmed) messages.push({ level: "warning", text: `Los límites del modo ${range.mode} de ${chip.device} están marcados en su Device Pack como típicos, sin confirmar con el datasheet: revísalos (${DATA}).` });
    else if (chip.blocks.osc.limits && !range && source.kind !== "internal" && chip.blocks.osc.limits.grades?.some((x) => chip.blocks.osc.limits.byGrade[x].modes[modeOf(source)])) {
      // el modo existe, pero no en este grado (16F84A: HS solo en el -20)
      const ok = chip.blocks.osc.limits.grades.filter((x) => chip.blocks.osc.limits.byGrade[x].modes[modeOf(source)]);
      messages.push({ level: "error", text: `El modo ${modeOf(source)} solo existe en ${chip.device}${ok.join(" / ")} (${shortRef(chip.blocks.osc.limits.source)}). Si tu chip es de ese grado, elígelo en "Grado de velocidad"; si no, usa otro modo.` });
    }
    else if (chip.blocks.osc.limits && !range && source.kind !== "internal") messages.push({ level: "warning", text: `El Device Pack de ${chip.device} no trae el rango del modo ${modeOf(source)}: agrégalo (${DATA}).` });
    if (source.kind === "internal" && !source.fixedHz && osc.internal?.kind === "unknown") messages.push({ level: "warning", text: `Las frecuencias del oscilador interno de ${chip.device} no están descritas en el .atpack: créalas en su Device Pack (${DATA}).` });
    if (source.kind === "crystal" && externalIn(chip, cfg, source)) {
      // un reloj de otro circuito en OSC1 con el modo LP/XT/HS (el 16F876A no tiene modo EC): OSC2 queda abierta
      claims.push({ fn: "OSC1", dir: "in", label: "reloj externo" }, { fn: "OSC2", dir: "in", label: "abierta" });
    } else if (source.kind === "crystal") {
      claims.push({ fn: "OSC1", dir: "in", label: "cristal" }, { fn: "OSC2", dir: "out", label: "cristal" });
    } else if (source.kind === "external" || source.kind === "rc") {
      claims.push({ fn: "OSC1", dir: "in", label: source.kind === "rc" ? "RC" : "reloj externo" });
      if (source.clkout || (source.kind === "rc" && !/IO|NOCLKOUT/.test(source.value))) claims.push({ fn: "OSC2", dir: "out", label: "CLKOUT" });
    } else if (source.kind === "internal") {
      if (source.clkout) claims.push({ fn: "CLKOUT", dir: "out", label: "CLKOUT" });
      const internal = osc.internal;
      const values = internalFrequencies(osc, source);
      if (values && !values.includes(hz)) {
        messages.push({ level: "error", text: `El oscilador interno no da ${calc.formatHz(hz)}; opciones: ${values.map(calc.formatHz).join(", ")}.` });
      }
      if (internal && internal.confirmed === false) messages.push({ level: "warning", text: `Las frecuencias del oscilador interno de ${chip.device} están en su Device Pack sin confirmar con el datasheet: revísalas (oscillator.json).` });
      if (internal?.kind === "ircf") {
        const v = internal.values.find((x) => x.hz === hz);
        if (v) writes.push({ reg: "OSCCON", field: internal.field || "IRCF", value: v.ircf });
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
  // Fosc: con PLL o con divisores de CPU no es la frecuencia de entrada
  const tree = clockTree(chip, source, hz, setting);
  const fosc = tree.fosc;
  messages.push(...tree.messages);
  const lim = chip.blocks.osc.limits;
  if (lim && fosc > lim.max && fosc !== hz) messages.push({ level: "error", text: `Fosc = ${calc.formatHz(fosc)} supera el máximo de ${chip.device}: ${calc.formatHz(lim.max)} (${shortRef(lim.source)}).` });
  const electrical = checkSupply(chip, cfg, fosc, setting, source);
  // del .ini de XC8 del .atpack: erratas de silicio que el compilador ya corrige
  if (chip.xc8?.errata?.length) messages.push({ level: "info", text: `XC8 corrige solo estas erratas de silicio de ${chip.device}: ${chip.xc8.errata.join(", ")} (el detalle está en Erratas).` });  messages.push(...electrical.messages);
  const board = boardChecks(chip, cfg, source, hz, fosc, setting);
  const dropped = chip.config.flatMap((w) => w.fields).filter((f) => !f.hidden && !knownToXc8(chip, f.name)).map((f) => f.name);
  if (dropped.length) messages.push({ level: "info", text: `XC8 no tiene ${dropped.length > 1 ? "los ajustes" : "el ajuste"} ${dropped.join(", ")} en ${chip.device}: no se escribe${dropped.length > 1 ? "n" : ""} en #pragma config y queda${dropped.length > 1 ? "n" : ""} el valor por defecto del PIC.` });
  messages.push(...board.messages);
  return {
    claims,
    writes,
    init: writes.length ? ["OSCCON"] : [],
    info: [
      { group: "Reloj", label: "Frecuencia del sistema", value: calc.formatHz(fosc), detail: tree.steps.length ? tree.steps.join(" → ") : "Fosc", emphasis: true },
      { group: "Reloj", label: "Ciclo de instrucción", value: calc.formatTime(calc.tcy(fosc)), detail: `Fosc/4 · ${calc.formatHz(fosc / 4)} (MIPS)` },
      ...(tree.usb ? [{ group: "Reloj", label: "Reloj del USB", value: "48 MHz", detail: tree.usb }] : []),
      ...electrical.info,
      ...board.info,
      ...capacitorInfo(chip, cfg, source, hz),
      ...words.map((w) => ({ group: "Configuración", label: `${w.name} @ 0x${w.address.toString(16).toUpperCase()}`, value: `0x${w.value.toString(16).toUpperCase().padStart(4, "0")}`, detail: "Ver Configuration Bits", tab: "config", mono: true })),
      // del EDC del .atpack: el ID que lee un programador (K150) y qué valor da cada revisión de silicio
      ...(chip.deviceId?.value !== undefined ? [{ group: "Configuración", label: "Device ID", value: `0x${chip.deviceId.value.toString(16).toUpperCase().padStart(4, "0")}`, detail: chip.deviceId.revisions.length ? `revisiones de silicio: ${chip.deviceId.revisions.map((r) => r.rev).join(", ")}` : "lo lee el programador para identificar el PIC", source: "EDC del .atpack", mono: true }] : []),
    ],
    messages,
    data: { hz, fosc, source, words },
  };
}

/**
 * Lo que hay que repetir fuera del configurador para que el código generado se comporte igual en el simulador (Proteus) y en la placa:
 * la frecuencia que debe tener el PIC allí (la misma que `_XTAL_FREQ`, de la que salen las esperas y los baudios) y el temporizador de
 * arranque con un oscilador externo. Vale para cualquier PIC: sale de la fuente de reloj y de los fusibles del chip.
 */
function boardChecks(chip, cfg, source, hz, fosc, setting) {
  const info = [];
  const messages = [];
  if (!source || !Number.isFinite(hz) || hz <= 0) return { info, messages };
  const external = source.kind !== "internal";
  const where = external ? "el cristal, el resonador o el reloj externo de la placa" : "el oscilador interno (no lleva cristal)";
  info.push({
    group: "Simulación y placa",
    label: "Frecuencia del PIC en Proteus",
    value: calc.formatHz(fosc),
    detail: `Propiedad "Clock Frequency" del PIC; tiene que ser ${where}. Si no coincide con _XTAL_FREQ = ${fosc}, las esperas y los baudios salen distintos.`,
    emphasis: true,
  });
  // el temporizador de arranque (PWRTE en la gama media, PWRT en PIC18): con un oscilador externo espera a que VDD y el cristal se estabilicen
  const pwrt = ["PWRTE", "PWRT"].find((n) => chip.config.some((w) => w.fields.some((f) => f.name === n && f.values.some((v) => v.name === "ON") && f.values.some((v) => v.name === "OFF"))));
  if (external && pwrt && setting(pwrt) === "OFF") {
    messages.push({ level: "info", text: `${pwrt} = OFF: en la placa real, con un cristal o un reloj externo, conviene encenderlo (Configuration Bits): el PIC espera a que VDD y el oscilador se estabilicen antes de ejecutar. En el simulador no hace falta.` });
  }
  return { info, messages };
}

/** "DS39582C tabla 17-3 (p.182): LP 5-200 kHz..." -> "DS39582C tabla 17-3, p.182": la cita sin el texto de la tabla. */
const shortRef = (text) => {
  const m = /^(\S+)?\s*(tabla|table|figura|figure)\s+([\w.-]+)\s*\(p\.?\s*(\d+)\)/i.exec(String(text || ""));
  return m ? `${m[1] ? `${m[1]} ` : ""}${m[2].toLowerCase()} ${m[3]}, p.${m[4]}` : String(text || "").split(":")[0];
};

/** 4 -> "4.0"; los voltajes siempre con un decimal. "15-33 pF" -> "15–33 pF". */
const volts = (v) => (typeof v === "number" ? v.toFixed(Math.round(v * 100) % 10 ? 2 : 1) : v);
const dash = (t) => String(t).replace(/(\d)-(\d)/g, "$1–$2");

/** ¿Reloj de otro circuito en OSC1 con un modo de cristal? Solo si el datasheet del PIC lo admite para ese modo. */
function externalIn(chip, cfg, source) {
  const ext = chip.datasheet?.external_clock;
  return !!cfg.clock.external && !!ext && ext.modes.includes(modeOf(source));
}

// la cita corta: el parámetro y la página; el nombre del documento está en el botón Datasheet
const ref = (doc, row) => `${row.param || (row.table ? `tabla ${row.table}` : `figura ${row.figure}`)}, p.${row.page}`;

/**
 * VDD del circuito contra las características DC del datasheet (`datasheet.json` del Device Pack): rango de VDD y la
 * frecuencia máxima de cada condición (en el 16F87XA, D001: 4,0-5,5 V hasta 20 MHz; D001A: con BOR, hasta 14 MHz).
 */
function checkSupply(chip, cfg, hz, setting, source) {
  const ds = chip.datasheet;
  const messages = [];
  const info = [];
  if (!ds?.supply?.length) {
    // el <edc:Power> del .atpack es el rango de las herramientas de programación (6.0 V en el 16F628A, que opera hasta
    // 5.5 V): se muestra como dato, pero no valida el VDD del circuito
    const v = chip.vdd;
    if (v?.min && v?.max) info.push({ group: "Alimentación", label: "VDD de las herramientas (EDC)", value: `${volts(v.min)}–${volts(v.max)} V`, detail: "rango de programación; el de operación está en el datasheet", source: "EDC del .atpack" });
    messages.push({ level: "info", text: `El VDD mínimo para cada frecuencia, el VBOR y los capacitores del cristal están en el datasheet de ${chip.device}, no en el .atpack: van en su datasheet.json.` });
    return { messages, info };
  }
  const vdd = Number(cfg.clock.vdd ?? 5);
  const applies = (row) => !row.when || Object.entries(row.when).every(([k, v]) => setting(k) === v);
  const kindOk = (row) => !row.clock_kinds || row.clock_kinds.includes(source?.kind);
  const vbor = vborFor(ds, applies);
  // la curva VDD-frecuencia: de las filas sin condición que cubren esta frecuencia, la que pide menos VDD
  const curve = ds.supply.filter((r) => !r.when && kindOk(r));
  const covering = curve.filter((r) => hz <= r.fmax_hz).sort((x, y) => x.vdd_min - y.vdd_min || x.fmax_hz - y.fmax_hz);
  const row = covering[0];
  if (!row) {
    const top = curve.reduce((m, r) => (r.fmax_hz > m.fmax_hz ? r : m), curve[0]);
    if (top) messages.push({ level: "error", text: `${calc.formatHz(hz)} supera lo que admite ${chip.device}: hasta ${calc.formatHz(top.fmax_hz)} (${ref(ds.document, top)}: ${top.conditions}).` });
  } else {
    if (vdd < row.vdd_min || vdd > row.vdd_max) {
      messages.push({ level: "error", text: `A ${calc.formatHz(hz)} el VDD tiene que estar entre ${volts(row.vdd_min)} y ${volts(row.vdd_max)} V (${ref(ds.document, row)}: ${row.conditions}); el circuito tiene ${volts(vdd)} V.` });
    }
    info.push({ group: "Alimentación", label: `VDD a ${calc.formatHz(hz)}`, value: `${volts(row.vdd_min)}–${volts(row.vdd_max)} V`, detail: `el circuito: ${volts(vdd)} V · ${row.conditions}`, source: ref(ds.document, row).replace(", ", " · "), emphasis: true, level: vdd < row.vdd_min || vdd > row.vdd_max ? "error" : undefined });
  }
  // condiciones que limitan la frecuencia (BOR en el 16F87XA: D001A, hasta 14 MHz; modo de memoria externa en PIC18)
  for (const r of ds.supply.filter((x) => x.when && applies(x) && hz > x.fmax_hz)) {
    const cause = Object.entries(r.when).map(([k, v]) => `${k} = ${v}`).join(", ");
    const keys = Object.keys(r.when);
    const canOff = keys.every((k) => chip.config.some((w) => w.fields.some((f) => f.name === k && f.values.some((v) => v.name === "OFF"))));
    messages.push({ level: "warning", text: `Con ${cause} el datasheet garantiza hasta ${calc.formatHz(r.fmax_hz)} y estás a ${calc.formatHz(hz)}: ${canOff ? "apaga" : "cambia"} ${keys.join(", ")} o baja la frecuencia (${ref(ds.document, r)}${!canOff && r.conditions ? `: ${r.conditions}` : ""}).` });
  }
  // el BOR se llama BOREN (gama media, PIC18 nanoWatt) o BOR (PIC18 antiguos y el 18F4550); sin ninguno se supone encendido
  const bor = setting("BOREN") ?? setting("BOR");
  if (bor !== "OFF" && vbor) {
    const at = `${vbor.param}, p.${vbor.page}`;
    if (vbor.reserved) {
      messages.push({ level: "warning", text: `Con BOR encendido y ${Object.entries(vbor.when || {}).map(([k, v]) => `${k} = ${v}`).join(", ")} el datasheet no especifica el VBOR de ${chip.device} (${at}: ${vbor.conditions}): elige otro BORV.` });
    } else {
      const value = vbor.typ !== undefined ? `${volts(vbor.typ)} V típico` : `${volts(vbor.min)}–${volts(vbor.max)} V`;
      info.push({ group: "Alimentación", label: "Reinicio por bajo voltaje (VBOR)", value, detail: vbor.typ !== undefined ? `entre ${volts(vbor.min)} y ${volts(vbor.max)} V${vbor.conditions ? ` · ${vbor.conditions}` : ""}` : vbor.conditions, source: `${vbor.param} · p.${vbor.page}` });
      if (vdd < vbor.max) messages.push({ level: "warning", text: `Con BOR encendido el PIC se reinicia por debajo de ${volts(vbor.min)}–${volts(vbor.max)} V (${at}) y el circuito tiene ${volts(vdd)} V: puede quedarse reiniciando.` });
      // PIC18F de 4,2 V con un BORV de 2 V (pensado para el PIC18LF): entre los dos funciona fuera de especificación
      const floor = Math.min(...ds.supply.filter((r) => !r.when).map((r) => r.vdd_min));
      if (vbor.max < floor) messages.push({ level: "warning", text: `El VBOR elegido (${volts(vbor.min)}–${volts(vbor.max)} V, ${at}) queda por debajo del VDD mínimo de ${chip.device} (${volts(floor)} V): entre los dos el PIC funciona fuera de especificación sin reiniciarse. Elige un BORV más alto.` });
    }
  }
  return { messages, info };
}

/** Un BORV con VBOR especificado y por encima del VDD mínimo del PIC (para "Restablecer"): el de VBOR más bajo. */
function safeBorv(chip) {
  const ds = chip.datasheet;
  if (!Array.isArray(ds?.vbor) || !ds.supply?.length) return undefined;
  const floor = Math.min(...ds.supply.filter((r) => !r.when).map((r) => r.vdd_min));
  const ok = ds.vbor.filter((v) => !v.reserved && v.max >= floor && v.when && Object.keys(v.when).length === 1 && v.when.BORV !== undefined);
  return ok.sort((a, b) => a.min - b.min)[0]?.when.BORV;
}

/** El VBOR que aplica: uno solo (16F87XA) o el de la condición de los fusibles (BOR4V en el 16F88x). */
function vborFor(ds, applies) {
  if (!ds.vbor) return undefined;
  return Array.isArray(ds.vbor) ? ds.vbor.find((v) => !v.when || applies(v)) : ds.vbor;
}

/** La curva VDD-frecuencia para el texto de ayuda del campo VDD: "2.0 V hasta 8 MHz · 3.0 V hasta 10 MHz…". */
function supplyHint(chip, source) {
  const ds = chip.datasheet;
  const rows = ds.supply.filter((r) => !r.when && (!r.clock_kinds || r.clock_kinds.includes(source?.kind))).sort((x, y) => x.fmax_hz - y.fmax_hz);
  const params = [...new Set(rows.map((r) => r.param || (r.figure ? `figura ${r.figure}` : `tabla ${r.table}`)))];
  return `${rows.map((r) => `${volts(r.vdd_min)}–${volts(r.vdd_max)} V hasta ${calc.formatHz(r.fmax_hz)}`).join(" · ")} · ${params.join(", ")}, p.${rows[0]?.page}`;
}

/** Capacitores recomendados del cristal o resonador (tablas del datasheet): la fila del modo con la frecuencia más cercana. */
function capacitorInfo(chip, cfg, source, hz) {
  const ds = chip.datasheet;
  if (source?.kind !== "crystal" || !ds) return [];
  if (externalIn(chip, cfg, source)) {
    const e = ds.external_clock;
    return [{ group: "Componentes externos", label: "Reloj externo en OSC1", value: "Sin cristal", detail: e.note, source: `Figura ${e.figure} · p.${e.page}` }];
  }
  const out = [];
  for (const [what, table] of [["cristal", ds.crystal_caps], ["resonador", ds.resonator_caps]]) {
    const rows = table?.rows.filter((r) => r.mode === source.crystal);
    if (!rows?.length) continue;
    const row = rows.reduce((best, r) => (Math.abs(Math.log(r.hz / hz)) < Math.abs(Math.log(best.hz / hz)) ? r : best));
    const caps = row.c1 === row.c2 ? `C1 = C2 = ${dash(row.c1)}` : `C1 ${dash(row.c1)} · C2 ${dash(row.c2)}`;
    out.push({ group: "Componentes externos", label: `Capacitores con ${what}`, value: caps, detail: `${source.crystal} ${calc.formatHz(row.hz)}${row.hz !== hz ? ` (la fila más cercana a ${calc.formatHz(hz)})` : ""}`, source: `Tabla ${table.table} · p.${table.page}` });
  }
  return out;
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
/** Frecuencias comerciales de cristal/resonador (un catálogo, no un dato del PIC): se ofrecen las que caben en el rango del modo. */
const COMMON_HZ = require("../variants/crystals.json").hz;

const cleanDesc = (text) => String(text || "").replace(/\s+bits?$/i, "").trim();

function form(chip, cfg) {
  const osc = chip.blocks.osc;
  const source = osc.sources.find((s) => s.value === cfg.clock.source);
  const hz = Number(cfg.clock.hz);
  const internal = source?.kind === "internal" ? internalFrequencies(osc, source) : undefined;
  const freq = internal
    ? { key: "clock.hz", label: "Internal Clock", type: "select", options: internal.map((hz) => opt(hz, calc.formatHz(hz))) }
    : (() => {
        // solo se sugieren frecuencias dentro del rango seguro del modo, y el rango se muestra con su fuente
        const range = rangeFor(chip, source, cfg.clock.grade);
        // una lista con todas las frecuencias del modo (HS del 16F876A: de 4 a 20 MHz), no solo el máximo; "Otra" deja escribir
        const options = (range ? fitting(range) : COMMON_HZ).map((h) => opt(h, calc.formatHz(h)));
        const hint = range ? `Rango seguro ${range.mode}: ${calc.formatHz(range.min)} – ${calc.formatHz(range.max)} · ${shortRef(range.source)}${range.confirmed ? "" : " (sin confirmar)"}` : undefined;
        return { key: "clock.hz", label: source?.kind === "crystal" ? "Frecuencia del cristal" : source?.kind === "rc" ? "Frecuencia de la red RC" : source?.kind === "internal" ? "Internal Clock" : "External Clock", type: "freq", value: hz, display: calc.formatHz(hz).replace(" ", ""), options, hint, min: range?.min, max: range?.max };
      })();
  const fields = [
    { section: "Oscilador" },
    // como en MCC, la fuente se elige por su descripción; el nombre del valor de FOSC queda entre paréntesis
    { key: "clock.source", label: "Oscillator Select", type: "select", options: osc.sources.map((s) => opt(s.value, `${s.desc || s.value} (${s.value})`)) },
    // grado de velocidad: está en la marca del chip (PIC16F877-20/P); por omisión el más bajo, que es el seguro
    ...(osc.limits?.grades ? [{ key: "clock.grade", label: "Grado de velocidad (sufijo de la marca)", type: "select", value: cfg.clock.grade || osc.limits.grades[0], options: osc.limits.grades.map((g) => opt(g, `${chip.device.replace(/^PIC/, "PIC")}${g} · hasta ${calc.formatHz(osc.limits.byGrade[g].max)}`)), hint: `Mira la marca del chip: ${chip.device}${osc.limits.grades.at(-1)}/P es el grado ${osc.limits.grades.at(-1)}. Si no lo sabes, deja el más bajo.` }] : []),
    freq,
    // VDD del circuito: con datasheet.json se comprueba contra las características DC (D001, D001A...)
    ...(chip.datasheet?.supply?.length ? [{ key: "clock.vdd", label: "VDD del circuito (V)", type: "number", min: 1.8, max: 6, value: Number(cfg.clock.vdd ?? 5), hint: supplyHint(chip, source) }] : []),
    // reloj de otro circuito en OSC1 con un modo de cristal (figura 14-2 en el 16F87XA): solo si el datasheet lo admite
    ...(source?.kind === "crystal" && chip.datasheet?.external_clock?.modes.includes(source.crystal) ? [{ key: "clock.external", label: `Señal de reloj externa en OSC1, sin cristal (OSC2 abierta · figura ${chip.datasheet.external_clock.figure}, p.${chip.datasheet.external_clock.page})`, type: "bool", value: !!cfg.clock.external }] : []),
  ];
  const settings = chip.config.flatMap((w) => w.fields.filter((f) => !f.hidden && f.name !== oscField(chip)).map((f) => ({ f, word: w })));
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
    "device_config.h": header("device_config.h", "Frecuencia del reloj para __delay_ms() y __delay_us()", ctx, `#define _XTAL_FREQ ${r.data.fosc ?? r.data.hz}`, []),
    "device_config.c": `${banner("device_config.c", "Bits de configuración", ctx)}${pragmas}\n`,
    oscillator: `void OSCILLATOR_Initialize(void)\n{\n${osc}\n}\n`,
  };
}

module.exports = { id: "SYSTEM", title: "System Module", group: "Sistema", fixed: true, available: () => true, defaults, resolve, form, c, configWords, fitClock, rangeFor, safeBorv };
