"use strict";

// Capa 3: lo común a Python y BASIC de PyxPic. Del modelo resuelto sale un "plan" neutro (reloj, patas, llamadas al SDK
// y escrituras de registro para lo que el SDK todavía no tiene) que cada lenguaje escribe con su sintaxis.
// El código va en un bloque entre marcas dentro del programa del usuario; lo de fuera de las marcas no se toca.

const { hex } = require("../modules/util");

const BEGIN = "PyxPic Code Configurator: inicio";
const END = "PyxPic Code Configurator: fin";

/** 8000000 -> { value: "8", unit: "MHz" }; 32768 -> 32.768 kHz. */
function freq(hz) {
  if (hz >= 1e6 && Number.isInteger(hz / 1e3)) return `${+(hz / 1e6).toPrecision(9)}MHz`;
  if (hz >= 1e3) return `${+(hz / 1e3).toPrecision(9)}kHz`;
  return `${hz}Hz`;
}

/** Módulos que el SDK maneja con llamadas propias; el resto se configura escribiendo sus registros. */
const SDK = new Set(["TMR0", "TMR1", "TMR2", "ADC", "EUSART", "PWM1", "PWM2", "I2C", "SPI", "MEMORY"]);

/**
 * Qué cubre hoy el SDK de PyxPic en cada PIC: el 16F88x tiene todos los periféricos (docs/sdk-*.md); en los demás el
 * backend PIC14 solo admite GPIO, esperas, registros y la UART, así que lo demás se escribe con pyxpic.regs.
 */
const FULL_SDK = /^PIC16L?F88[2-7]$/;
const sdkCovers = (chip, id) => (FULL_SDK.test(chip.device) ? SDK.has(id) : id === "EUSART");
/** PyxPic BASIC no tiene objetos I2C ni SPI (solo Python): en BASIC esos dos módulos se configuran escribiendo sus registros. */
const BASIC_WITHOUT_SDK = new Set(["I2C", "SPI"]);

function plan(chip, state, resolved) {
  const covers = (id) => sdkCovers(chip, id) && !(state.language === "basic" && BASIC_WITHOUT_SDK.has(id));
  const r = resolved.results;
  const sys = r.SYSTEM.data;
  const source = sys.source || { kind: "internal" };
  const clock = {
    kind: { internal: "Internal", crystal: "Crystal", external: "External", rc: "RC" }[source.kind] || "Internal",
    hz: sys.hz,
    freq: freq(sys.hz),
    mode: source.kind === "crystal" ? source.crystal : undefined,
    clkout: !!source.clkout,
  };
  const pins = Object.entries(state.pins || {})
    .filter(([, p]) => p.gpio)
    .map(([pin, p]) => ({ pin, dir: p.gpio, start: !!Number(p.start), name: p.name }))
    .sort((a, b) => a.pin.localeCompare(b.pin));
  const calls = [];
  const imports = new Map();
  const use = (module, name) => {
    if (!imports.has(module)) imports.set(module, new Set());
    imports.get(module).add(name);
  };
  const pwm = Object.keys(state.modules).filter((id) => /^PWM\d$/.test(id));
  const interrupts = [];
  const isrTimers = [];
  const flags = [];
  for (const id of Object.keys(state.modules)) {
    const cfg = state.modules[id];
    const d = r[id]?.data || {};
    if (!covers(id)) continue;
    if (id === "TMR0" && !d.failed) {
      use("pyxpic.periph.timer", "TMR0");
      const ext = cfg.clock === "t0cki";
      use("pyxpic.periph.timer", ext ? "T0CKI" : "INTERNAL");
      if (ext) use("pyxpic.periph.timer", cfg.edge === "falling" ? "FALLING" : "RISING");
      calls.push({ obj: "TMR0", method: "start", args: [["prescaler", d.prescaler], ["source", ext ? "T0CKI" : "INTERNAL"], ...(ext ? [["edge", cfg.edge === "falling" ? "FALLING" : "RISING"]] : [])] });
      calls.push({ obj: "TMR0", method: "set", args: [[null, d.reload]], note: `periodo ${(d.actual * 1e3).toFixed(3)} ms` });
    } else if (id === "TMR1" && !d.failed) {
      use("pyxpic.periph.timer", "TMR1");
      const src = { fosc4: "INTERNAL", t1cki: "T1CKI", t1osc: "T1OSC" }[cfg.clock] || "INTERNAL";
      use("pyxpic.periph.timer", src);
      calls.push({ obj: "TMR1", method: "start", args: [["prescaler", d.prescaler], ["source", src], ...(src !== "INTERNAL" ? [["sync", cfg.sync ? "True" : "False"]] : [])] });
      calls.push({ obj: "TMR1", method: "set", args: [[null, d.reload]], note: `periodo ${(d.actual * 1e3).toFixed(3)} ms` });
      if (!cfg.start) calls.push({ obj: "TMR1", method: "stop", args: [] });
    } else if (id === "TMR2" && !d.failed && !pwm.length) {
      // con PWM, el SDK configura Timer2 desde PWMx.start (no se pueden usar los dos: PYP2206)
      use("pyxpic.periph.timer", "TMR2");
      calls.push({ obj: "TMR2", method: "start", args: [["prescaler", d.prescaler], ["period", d.PR2], ["postscaler", d.postscaler]] });
    } else if (/^PWM\d$/.test(id)) {
      const t2 = r.TMR2?.data;
      use("pyxpic.periph.pwm", id);
      if (t2 && !t2.failed) calls.push({ obj: id, method: "start", args: [["prescaler", t2.prescaler], ["period", t2.PR2], ["duty", d.dutyValue ?? 0]] });
    } else if (id === "ADC") {
      use("pyxpic.periph.adc", "ADC");
      for (const n of resolved.results.ADC?.data.channels || []) use("pyxpic.periph.adc", `AN${n}`);
      calls.push({ obj: "ADC", method: "start", args: [] });
    } else if (id === "EUSART") {
      use("pyxpic.periph.uart", "UART");
      calls.push({ obj: "UART", method: "start", args: [["baud", Number(cfg.baud)]] });
    } else if (id === "I2C") {
      use("pyxpic.periph.i2c", "I2C");
      calls.push({ obj: "I2C", method: "start", args: [["freq", Number(cfg.speed)]] });
    } else if (id === "SPI") {
      use("pyxpic.periph.spi", "SPI");
      const clock = r.SPI.data.clock;
      calls.push({ obj: "SPI", method: "start", args: [["freq", Math.round(clock.hz || resolved.fosc / 16)], ["mode", Number(cfg.mode) || 0]] });
    } else if (id === "MEMORY") {
      use("pyxpic.periph.eeprom", "EEPROM");
    }
    if (["TMR0", "TMR1", "TMR2"].includes(id) && cfg.interrupt && !(id === "TMR2" && pwm.length)) {
      calls.push({ obj: id, method: "interrupt_on", args: [] });
      interrupts.push(id);
      isrTimers.push(id);
    }
  }
  // lo que el SDK no cubre: los registros que el configurador ya calculó, tal cual
  const regs = [];
  const regModule = (id) => {
    for (const reg of r[id]?.init || []) {
      const v = resolved.registers[reg];
      if (v && !regs.some((x) => x.reg === reg)) regs.push({ reg, value: v.value, hex: hex(v.value, v.width), module: id });
    }
  };
  const full = FULL_SDK.test(chip.device);
  // sin el SDK completo, las patas de los periféricos (TRIS, analógicas, comparadores) también van por registros
  // (en BASIC, I2C y SPI van por registros aunque el PIC tenga el SDK completo: sus patas, p. ej. SCK y SDO, también)
  const viaRegisters = Object.keys(state.modules).some((id) => !covers(id));
  if (viaRegisters && (!full || Object.keys(state.modules).some((id) => state.language === "basic" && BASIC_WITHOUT_SDK.has(id)))) regModule("PINS");
  for (const id of Object.keys(state.modules)) if (!covers(id)) regModule(id);
  // las interrupciones de lo que va por registros se habilitan con su bit
  for (const id of Object.keys(state.modules)) {
    if (covers(id)) continue;
    for (const i of r[id]?.interrupts || []) {
      regs.push({ reg: i.enable.reg, bit: i.enable.bit, op: "set", module: id });
      if (i.peripheral) regs.push({ reg: "INTCON", bit: "PEIE", op: "set", module: id });
      interrupts.push(id);
      flags.push({ reg: i.flag.reg, bit: i.flag.bit, module: id });
    }
  }
  // pull-ups e interrupción por cambio (el SDK de GPIO no los tiene)
  const pu = chip.blocks.gpio.pullup;
  const anyPullup = Object.values(state.pins || {}).some((p) => p.gpio === "in" && p.wpu);
  if (anyPullup && !regs.some((x) => x.module === "PINS")) {
    if (pu.kind === "per-pin") regs.push({ reg: pu.reg, value: resolved.registers[pu.reg].value, hex: resolved.registers[pu.reg].hex, module: "PINS" });
    if (pu.global) regs.push({ reg: "OPTION_REG", bit: pu.global.replace(/^n/, ""), op: "clear", module: "PINS" });
  }
  const ioc = chip.blocks.gpio.ioc;
  if (Object.values(state.pins || {}).some((p) => p.gpio === "in" && p.ioc && p.ioc !== "none") && ioc.kind === "per-pin") {
    regs.push({ reg: ioc.reg, value: resolved.registers[ioc.reg].value, hex: resolved.registers[ioc.reg].hex, module: "PINS" });
    regs.push({ reg: "INTCON", bit: ioc.enable, op: "set", module: "PINS" });
    interrupts.push("IOC");
  }
  if (r.EXT_INT) interrupts.push("INT");
  if (state.modules.EUSART?.interrupt || state.modules.ADC?.interrupt) interrupts.push("PERIFERICO");
  const config = (r.SYSTEM.data.words || []).flatMap((w) => w.settings).filter((s) => s.field !== chip.blocks.osc.field?.name);
  // los registros que se nombran (escrituras, bits y banderas de la rutina de interrupción), sin repetir
  const regNames = [...new Set([...regs.map((x) => x.reg), ...flags.map((f) => f.reg)])];
  return { device: chip.device, clock, pins, calls, imports, regs, regNames, interrupts, isrTimers, flags, config, pwm };
}

/** Reemplaza el bloque entre marcas de `text` (o lo pone al principio, quitando las declaraciones que lo repetirían). */
function replaceBlock(text, block, comment, strip) {
  const begin = `${comment} ${BEGIN}`;
  const end = `${comment} ${END}`;
  if (text === undefined) return undefined;
  const a = text.indexOf(begin);
  const b = text.indexOf(end);
  if (a >= 0 && b > a) {
    const lineEnd = text.indexOf("\n", b);
    return `${text.slice(0, a)}${block}\n${lineEnd >= 0 ? text.slice(lineEnd + 1) : ""}`;
  }
  // sin marcas: se quitan las líneas que el bloque ya declara (dispositivo, reloj) y el bloque va arriba, después del
  // docstring de Python (que tiene que ser lo primero) y de los comentarios iniciales
  const body = text.split(/\r?\n/).filter((line) => !strip.some((re) => re.test(line))).join("\n").replace(/^\s*\n/, "");
  const head = /^(?:\s*(?:"""[\s\S]*?"""|'''[\s\S]*?''')[^\n]*\n)?(?:[ \t]*(?:#|')[^\n]*\n)*/.exec(body)[0];
  return `${head}${head ? "\n" : ""}${block}\n${body.slice(head.length).replace(/^\s*\n/, "")}`;
}

/**
 * Agrega o reemplaza `[target.mcc]` con los fusibles y lo hace el perfil por defecto si no hay otro. Sin `device`: el
 * programa ya declara el PIC (el fuente manda y repetirlo en el perfil es un error de la CLI).
 */
function tomlWithTarget(text, folderName, main, device, config) {
  const table = `[target.mcc]\nconfig = { ${config.map((s) => `${s.field} = "${s.value}"`).join(", ")} }\n`;
  if (text === undefined) return `[project]\nname = "${folderName}"\nmain = "${main}"\ndefault_target = "mcc"\n\n${table}`;
  let out = text;
  const section = /^\[target\.mcc\][^\[]*/m.exec(out);
  out = section ? out.replace(section[0], `${table}\n`) : `${out.replace(/\s*$/, "\n")}\n${table}`;
  if (!/^\s*default_target\s*=/m.test(out)) out = out.replace(/^\[project\]\s*$/m, '[project]\ndefault_target = "mcc"');
  return out === text ? undefined : out;
}

module.exports = { BEGIN, END, freq, plan, replaceBlock, tomlWithTarget, SDK, FULL_SDK, sdkCovers };
