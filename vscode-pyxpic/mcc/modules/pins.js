"use strict";

// Pin Module: une lo que piden los demás módulos (TX, CCP1, AN0...) con lo que el usuario marca como GPIO, detecta
// conflictos y calcula TRISx, PORTx (valor inicial), las entradas analógicas (ANSEL o la tabla PCFG), comparadores,
// pull-ups e interrupción por cambio. Genera pin_manager.h con las macros de MCC (LED_SetHigh(), LED_Toggle()...).

const { header, banner, regWrite, pinIdent, bitName } = require("./util");

/** El número de canal analógico de una pata (`AN5`), o `undefined`. */
const anOf = (pin) => pin.keys.map((k) => /^AN(\d+)$/.exec(k)).find(Boolean)?.[1];

/** ¿Las referencias del ADC se eligen con VCFG, aparte de la tabla PCFG? */
const separateRefs = (chip) => ["vcfg2", "vcfg01", "vcfg"].includes(chip.blocks.adc?.vref?.kind);

function resolvePcfg(chip, required, vplus, vminus, messages) {
  const table = chip.blocks.adc?.select?.table;
  if (!table) {
    messages.push({ level: "error", text: `No hay tabla PCFG para ${chip.device}: no se pueden configurar las entradas analógicas.` });
    return undefined;
  }
  const exists = new Set(chip.blocks.adc.channels.map((c) => c.n));
  // con las referencias en VCFG (16F737, PIC18) la tabla no las trae: la pata de VREF solo tiene que quedar analógica
  const separate = separateRefs(chip);
  const candidates = table
    .filter((e) => required.every((n) => e.analog.includes(n)))
    .filter((e) => separate || ((e.vref_plus !== null) === vplus && (e.vref_minus !== null) === vminus))
    .map((e) => ({ ...e, extra: e.analog.filter((n) => exists.has(n) && !required.includes(n)) }))
    // menos patas analógicas de más; a igualdad, menos analógicas en total (las que este encapsulado no tiene también cuentan)
    .sort((a, b) => a.extra.length - b.extra.length || a.analog.length - b.analog.length);
  if (!candidates.length) {
    messages.push({ level: "error", text: `Ningún valor de PCFG deja analógicos ${required.map((n) => `AN${n}`).join(", ") || "(ninguno)"}${vplus ? " con VREF+" : ""}${vminus ? " y VREF−" : ""}. Cambia los canales o las referencias.` });
    return undefined;
  }
  return candidates[0];
}

function resolve(chip, pinsCfg, ctx) {
  const messages = [];
  const writes = [];
  const byPin = new Map();
  const claim = (pin, entry) => {
    if (!byPin.has(pin.name)) byPin.set(pin.name, []);
    byPin.get(pin.name).push(entry);
  };
  for (const [module, result] of Object.entries(ctx.results)) {
    for (const c of result.claims || []) {
      const pin = chip.pinFor(c.fn);
      if (!pin) {
        messages.push({ level: "error", text: `${module}: ${chip.device} no tiene la función ${c.fn}.` });
        continue;
      }
      claim(pin, { ...c, module });
    }
  }
  for (const [name, p] of Object.entries(pinsCfg || {})) {
    const pin = chip.pins.find((x) => x.name === name);
    if (!pin || !p.gpio) continue;
    claim(pin, { module: "Pin Module", fn: "GPIO", dir: p.gpio === "out" ? "out" : "in", analog: !!p.analog && anOf(pin) !== undefined, label: p.gpio === "out" ? "GPIO salida" : "GPIO entrada" });
  }

  // conflictos: dos módulos en la misma pata, o una salida en una pata que solo es entrada
  const conflicts = [];
  for (const [name, list] of byPin) {
    const modules = [...new Set(list.map((c) => c.module))];
    if (list.length > 1 && !(modules.length === 1 && list.every((c) => c.fn === list[0].fn))) {
      conflicts.push(name);
      messages.push({ level: "error", text: `Conflicto en ${name}: ${list.map((c) => `${c.module} (${c.fn})`).join(" y ")}.` });
    }
    const pin = chip.pins.find((x) => x.name === name);
    if (pin.inputOnly && list.some((c) => c.dir === "out")) messages.push({ level: "error", text: `${name} solo puede ser entrada.` });
  }

  // TRIS y PORT por puerto: lo no usado queda como entrada (el valor de reset)
  const portInit = [];
  for (const port of chip.blocks.gpio.ports) {
    let tris = 0xff;
    let level = 0;
    for (const p of port.pins) {
      const list = byPin.get(p.name) || [];
      if (list.some((c) => c.dir === "out")) tris &= ~(1 << p.bit);
      if (pinsCfg?.[p.name]?.gpio === "out" && Number(pinsCfg[p.name].start)) level |= 1 << p.bit;
    }
    // sin TRIS (RE3 solo entrada) no hay nada que escribir en ese puerto
    if (!port.tris) continue;
    writes.push({ reg: port.lat || port.port, value: level }, { reg: port.tris, value: tris });
    portInit.push(port.lat || port.port, port.tris);
  }

  // entradas analógicas
  const analogPins = [...byPin].filter(([, list]) => list.some((c) => c.analog)).map(([name]) => chip.pins.find((p) => p.name === name));
  const analogInit = [];
  let pcfg;
  if (chip.blocks.gpio.analog === "ansel") {
    for (const ch of chip.blocks.adc?.channels || chip.pins.filter((p) => anOf(p) !== undefined).map((p) => ({ n: Number(anOf(p)), pin: p.name }))) {
      const reg = ["ANSEL", "ANSELH"].find((r) => chip.field(r, `ANS${ch.n}`));
      if (!reg) continue;
      writes.push({ reg, field: `ANS${ch.n}`, value: analogPins.some((p) => p.name === ch.pin) ? 1 : 0 });
      if (!analogInit.includes(reg)) analogInit.push(reg);
    }
  } else if (chip.blocks.gpio.analog === "ansel-port") {
    // ANSELA/ANSELB/ANSELC (16F720/721): un bit ANSxn por pata del puerto
    for (const port of chip.blocks.gpio.ports) {
      const reg = `ANSEL${port.id}`;
      for (const p of port.pins) {
        const field = `ANS${port.id}${p.bit}`;
        if (!chip.field(reg, field)) continue;
        writes.push({ reg, field, value: analogPins.some((x) => x.name === p.name) ? 1 : 0 });
        if (!analogInit.includes(reg)) analogInit.push(reg);
      }
    }
  } else if (chip.blocks.gpio.analog === "pcfg" && chip.blocks.adc?.select?.kind === "pcfg-mask") {
    // un bit PCFGn por canal (18F1220/1230): `digital` es el valor que deja la pata digital
    const sel = chip.blocks.adc.select;
    const required = new Set(analogPins.map((p) => Number(anOf(p))));
    let value = 0;
    for (const ch of chip.blocks.adc.channels) if (!required.has(ch.n) === (sel.digital === 1)) value |= 1 << ch.n;
    writes.push({ reg: "ADCON1", field: "PCFG", value: value & ((1 << chip.field("ADCON1", "PCFG").width) - 1) });
    analogInit.push("ADCON1");
  } else if (chip.blocks.gpio.analog === "pcfg" && chip.blocks.adc) {
    const required = [...new Set(analogPins.map((p) => Number(anOf(p))).filter((n) => !Number.isNaN(n)))];
    const adc = ctx.results.ADC?.data || {};
    const separate = separateRefs(chip);
    pcfg = resolvePcfg(chip, separate ? required : required.filter((n) => !(adc.vplus && n === 3) && !(adc.vminus && n === 2)), !!adc.vplus, !!adc.vminus, messages);
    if (pcfg) {
      writes.push({ reg: "ADCON1", field: "PCFG", value: pcfg.pcfg });
      analogInit.push("ADCON1");
      for (const n of pcfg.extra) {
        const pin = chip.blocks.adc.channels.find((c) => c.n === n).pin;
        const used = (byPin.get(pin) || []).some((c) => !c.analog);
        messages.push({ level: used ? "error" : "info", text: used ? `La tabla PCFG obliga a dejar ${pin} (AN${n}) analógica, pero se usa como digital. Elige otros canales.` : `${pin} (AN${n}) queda analógica por la tabla PCFG (${pcfg.pcfg}).` });
      }
    }
  }

  // comparadores: se apagan (CM = 111) si el módulo de comparadores no se usa, para que PORTA sea digital
  const cmp = chip.blocks.comparator;
  if (cmp?.kind === "cmcon" && !ctx.results.CMP) {
    writes.push({ reg: cmp.reg, field: "CM", value: 7 });
    analogInit.push(cmp.reg);
  }

  // pull-ups
  const pu = chip.blocks.gpio.pullup;
  const wantPullup = Object.entries(pinsCfg || {}).filter(([, p]) => p.gpio === "in" && p.wpu).map(([name]) => chip.pins.find((x) => x.name === name)).filter((p) => p && p.port === pu.port);
  const pullInit = [];
  if (pu.kind === "per-pin") {
    let mask = 0;
    for (const p of wantPullup) if (!pu.bits || pu.bits.includes(`WPU${p.bit}`)) mask |= 1 << p.bit;
    writes.push({ reg: pu.reg, value: mask });
    pullInit.push(pu.reg);
    if (pu.global) writes.push({ reg: pu.globalReg || "OPTION_REG", field: pu.global, value: mask ? 0 : 1 });
  } else if (pu.kind === "port") {
    // el bit global está en OPTION_REG (gama media) o en INTCON2 (PIC18)
    writes.push({ reg: pu.globalReg || "OPTION_REG", field: pu.global, value: wantPullup.length ? 0 : 1 });
    if (wantPullup.length) messages.push({ level: "info", text: `Las pull-ups de PORT${pu.port} son de todo el puerto (${pu.global}): se activan en todas sus entradas.` });
  }
  if (pu.global) pullInit.push(pu.globalReg || "OPTION_REG");

  // interrupción por cambio
  const ioc = chip.blocks.gpio.ioc;
  const iocPins = Object.entries(pinsCfg || {}).filter(([, p]) => p.gpio === "in" && p.ioc && p.ioc !== "none").map(([name]) => chip.pins.find((x) => x.name === name)).filter(Boolean);
  const iocInit = [];
  const interrupts = [];
  if (ioc.kind === "per-pin") {
    let mask = 0;
    for (const p of iocPins) if (p.port === ioc.port) mask |= 1 << p.bit;
    writes.push({ reg: ioc.reg, value: mask });
    iocInit.push(ioc.reg);
  } else if (ioc.kind === "fixed" && iocPins.some((p) => p.port !== ioc.port || !ioc.bits.includes(p.bit))) {
    messages.push({ level: "error", text: `En ${chip.device} solo ${ioc.bits.map((b) => `R${ioc.port}${b}`).join(", ")} tienen interrupción por cambio.` });
  }
  if (iocPins.length) {
    const irq = chip.interrupts.list.find((i) => i.enable.bit === ioc.enable);
    if (irq) interrupts.push({ ...irq, isr: "PIN_MANAGER_IOC" });
  }

  const init = [...portInit, ...analogInit, ...pullInit, ...iocInit];
  const assignments = [...byPin].map(([pin, list]) => ({ pin, claims: list }));
  return {
    claims: [],
    writes,
    init: [...new Set(init)],
    interrupts,
    messages,
    info: [
      { label: "Patas usadas", value: `${byPin.size} de ${chip.pins.filter((p) => p.port).length}` },
      ...(pcfg ? [{ label: "PCFG", value: `${pcfg.pcfg} (analógicas: ${pcfg.analog.map((n) => `AN${n}`).join(", ") || "ninguna"})` }] : []),
      { label: "Bloque GPIO", value: chip.blocks.gpio.type },
    ],
    data: { assignments, conflicts, iocPins: iocPins.map((p) => p.name) },
  };
}

/** Las macros de una pata con el nombre de cada bit tal como lo define el encabezado del dispositivo. */
function pinMacros(chip, pinName, cfg) {
  const port = chip.blocks.gpio.ports.find((pt) => pt.pins.some((p) => p.name === pinName));
  if (!port) return "";
  const p = port.pins.find((x) => x.name === pinName);
  const id = pinIdent(pinName, cfg.name);
  const pin = chip.pins.find((x) => x.name === pinName);
  const out = port.lat ? `${port.lat}bits.${p.latBit}` : `${port.port}bits.${p.portBit}`;
  const lines = [`// get/set ${pinName}${cfg.name ? ` (${cfg.name})` : ""}`];
  const def = (name, value) => lines.push(`#define ${`${id}_${name}`.padEnd(28)} ${value}`);
  const readableTris = !pin.inputOnly && port.tris && !chip.reg(port.tris)?.control;
  if (readableTris) def("TRIS", `${port.tris}bits.${p.trisBit}`);
  if (port.lat && !pin.inputOnly) def("LAT", out);
  def("PORT", `${port.port}bits.${p.portBit}`);
  const an = anOf(pin);
  const ansReg = an !== undefined && chip.blocks.gpio.analog === "ansel" ? ["ANSEL", "ANSELH"].find((r) => chip.field(r, `ANS${an}`)) : undefined;
  if (ansReg) def("ANS", `${ansReg}bits.ANS${an}`);
  const pu = chip.blocks.gpio.pullup;
  const wpuBit = pu.kind === "per-pin" && pin.port === pu.port ? bitName(chip, pu.reg, `${pu.reg}${p.bit}`, `WPU${p.bit}`) : undefined;
  if (wpuBit) def("WPU", `${pu.reg}bits.${wpuBit}`);
  if (!pin.inputOnly) {
    def("SetHigh()", `do { ${out} = 1; } while(0)`);
    def("SetLow()", `do { ${out} = 0; } while(0)`);
    def("Toggle()", `do { ${out} = ~${out}; } while(0)`);
  }
  def("GetValue()", `${port.port}bits.${p.portBit}`);
  // RE3 sin TRISE (solo entrada): no hay dirección que cambiar
  if (readableTris) {
    def("SetDigitalInput()", `do { ${port.tris}bits.${p.trisBit} = 1; } while(0)`);
    def("SetDigitalOutput()", `do { ${port.tris}bits.${p.trisBit} = 0; } while(0)`);
  }
  if (wpuBit) {
    def("SetPullup()", `do { ${pu.reg}bits.${wpuBit} = 1; } while(0)`);
    def("ResetPullup()", `do { ${pu.reg}bits.${wpuBit} = 0; } while(0)`);
  }
  if (ansReg) {
    def("SetAnalogMode()", `do { ${ansReg}bits.ANS${an} = 1; } while(0)`);
    def("SetDigitalMode()", `do { ${ansReg}bits.ANS${an} = 0; } while(0)`);
  }
  return lines.join("\n");
}

function c(chip, pinsCfg, ctx, r) {
  const named = chip.pins.filter((p) => p.port && (pinsCfg?.[p.name]?.gpio || pinsCfg?.[p.name]?.name));
  const macros = named.map((p) => pinMacros(chip, p.name, pinsCfg[p.name] || {})).filter(Boolean).join("\n\n");
  const ioc = r.interrupts[0];
  const iocBody = ioc ? `
void (*IOC_InterruptHandler)(void);

void PIN_MANAGER_IOC(void)
{
    // leer el puerto termina la condición de cambio; después se borra la bandera
    volatile uint8_t ${chip.blocks.gpio.ioc.port === "IO" ? "gpioValue = GPIO" : `portValue = PORT${chip.blocks.gpio.ioc.port}`};
    ${ioc.flag.reg}bits.${ioc.flag.bit} = 0;
    if (IOC_InterruptHandler)
    {
        IOC_InterruptHandler();
    }
}

void IOC_SetInterruptHandler(void (* InterruptHandler)(void))
{
    IOC_InterruptHandler = InterruptHandler;
}
` : "";
  return {
    "pin_manager.h": header("pin_manager.h", "Macros de las patas y PIN_MANAGER_Initialize()", ctx, `#define INPUT   1
#define OUTPUT  0

#define HIGH    1
#define LOW     0

#define ANALOG      1
#define DIGITAL     0

${macros || "// No hay patas GPIO: agrégalas en el Pin Manager."}

void PIN_MANAGER_Initialize(void);
${ioc ? "void PIN_MANAGER_IOC(void);\nvoid IOC_SetInterruptHandler(void (* InterruptHandler)(void));" : ""}`),
    "pin_manager.c": `${banner("pin_manager.c", "Configuración inicial de las patas", ctx)}#include <xc.h>
#include "pin_manager.h"

void PIN_MANAGER_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
${ioc ? `\n    // interrupción por cambio\n    ${ioc.flag.reg}bits.${ioc.flag.bit} = 0;\n    ${ioc.enable.reg}bits.${ioc.enable.bit} = 1;` : ""}
}
${iocBody}`,
  };
}

module.exports = { id: "PINS", title: "Pin Module", group: "Sistema", fixed: true, available: () => true, defaults: () => ({}), resolve, c, pinMacros, anOf };
