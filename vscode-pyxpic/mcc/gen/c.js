"use strict";

// Genera la inicialización del sistema y los archivos de cada controlador.

const { SYSTEM, PINS, moduleById } = require("../state");
const { header, banner } = require("../modules/util");

const path = require("node:path");
const DRIVER_LAYOUT = { dir: "drivers", header: "system_init.h", source: "system_init.c", descriptiveNames: true };
const CLASSIC_DRIVER_LAYOUT = { dir: "drivers", header: "system_init.h", source: "system_init.c" };
const LEGACY_LAYOUT = { dir: "mcc_generated_files", header: "mcc.h", source: "mcc.c" };
const DIR = DRIVER_LAYOUT.dir;
const DRIVER_NAMES = { pin_manager: "gpio", eusart: "uart", tmr0: "timer0", tmr1: "timer1", tmr2: "timer2", tmr3: "timer3" };

function driverName(name) {
  return name.replace(/^(\w+)(\.[ch])$/, (_, base, ext) => (DRIVER_NAMES[base] || base) + ext);
}

function macroAliases(text) {
  const definitions = [...text.matchAll(/^#define[ \t]+([A-Za-z_]\w*)(\([^\n)]*\))?/gm)];
  const names = new Set(definitions.map((match) => match[1]));
  const aliases = [];
  for (const [, name, parameters] of definitions) {
    const canonical = name.replace(/([A-Z]+)([A-Z][a-z])/g, "$1_$2").replace(/([a-z0-9])([A-Z])/g, "$1_$2").toUpperCase();
    if (canonical === name || names.has(canonical) || name.startsWith("_")) continue;
    names.add(canonical);
    aliases.push(`#define ${canonical}${parameters || ""} ${name}${parameters || ""}`);
  }
  if (!aliases.length) return text;
  const marker = text.lastIndexOf("#endif //");
  const addition = `// Nombres de macros en UPPER_SNAKE_CASE\n${aliases.join("\n")}\n\n`;
  return marker < 0 ? text + "\n" + addition : text.slice(0, marker) + addition + text.slice(marker);
}

const includePath = (main, layout) => path.posix.relative(path.posix.dirname(main.replace(/\\/g, "/")), `${layout.dir}/${layout.header}`);

/** Nombre de la función de inicio de cada módulo (como en MCC). */
const INIT = { TMR0: "TMR0_Initialize", TMR1: "TMR1_Initialize", TMR2: "TMR2_Initialize", TMR3: "TMR3_Initialize", ADC: "ADC_Initialize", EUSART: "EUSART_Initialize", I2C: "I2C_Initialize", SPI: "SPI_Initialize", CMP: "CMP_Initialize", VREF: "VREF_Initialize", DAC: "DAC_Initialize", EXT_INT: "EXT_INT_Initialize" };
const initName = (id) => INIT[id] || (/^(PWM|CCP)\d$/.test(id) ? `${id}_Initialize` : undefined);

function interruptManager(chip, resolved, ctx) {
  const list = resolved.interrupts;
  if (resolved.priority) return priorityManager(chip, resolved, ctx);
  if (!list.length) {
    return {
      "interrupt_manager.h": header("interrupt_manager.h", "Macros de interrupciones globales", ctx, macros(chip)),
    };
  }
  const core = list.filter((i) => !i.peripheral);
  const periph = list.filter((i) => i.peripheral);
  const check = (i) => `${i.enable.reg}bits.${i.enable.bit} == 1 && ${i.flag.reg}bits.${i.flag.bit} == 1`;
  const branches = (items, indent) => items.map((i, n) => `${indent}${n ? "else if" : "if"} (${check(i)})\n${indent}{\n${indent}    ${i.isr}();\n${indent}}`).join("\n");
  const body = [
    core.length ? branches(core, "    ") : "",
    periph.length ? `    ${core.length ? "else if" : "if"} (INTCONbits.PEIE == 1)\n    {\n${branches(periph, "        ")}\n    }` : "",
  ].filter(Boolean).join("\n");
  const includes = [...new Set(list.map((i) => i.module))].map((m) => `#include "${includeOf(chip, m)}"`).filter((l) => !l.includes("undefined"));
  return {
    "interrupt_manager.h": header("interrupt_manager.h", "Gestor de interrupciones", ctx, `${macros(chip)}\n\nvoid __interrupt() INTERRUPT_InterruptManager(void);`),
    "interrupt_manager.c": `${banner("interrupt_manager.c", chip.arch === "pic18" ? "Despacho de interrupciones: un solo vector (0x0008, sin prioridades: IPEN = 0)" : "Despacho de interrupciones: un solo vector (0x0004) en gama media", ctx)}#include <xc.h>
#include "interrupt_manager.h"
${[...new Set(includes)].join("\n")}

void __interrupt() INTERRUPT_InterruptManager(void)
{
    // las interrupciones se atienden en este orden
${body}
}
`,
  };
}

function macros(chip, priority = false) {
  const peie = chip.interrupts.peie;
  // con prioridades GIE pasa a ser GIEH (vector alto) y PEIE a GIEL (vector bajo), como en MCC para PIC18
  if (priority) {
    return [
      "#define INTERRUPT_GlobalInterruptHighEnable()  (INTCONbits.GIEH = 1)",
      "#define INTERRUPT_GlobalInterruptHighDisable() (INTCONbits.GIEH = 0)",
      "#define INTERRUPT_GlobalInterruptLowEnable()   (INTCONbits.GIEL = 1)",
      "#define INTERRUPT_GlobalInterruptLowDisable()  (INTCONbits.GIEL = 0)",
    ].join("\n");
  }
  return [
    "#define INTERRUPT_GlobalInterruptEnable()      (INTCONbits.GIE = 1)",
    "#define INTERRUPT_GlobalInterruptDisable()     (INTCONbits.GIE = 0)",
    ...(peie ? ["#define INTERRUPT_PeripheralInterruptEnable()  (INTCONbits.PEIE = 1)", "#define INTERRUPT_PeripheralInterruptDisable() (INTCONbits.PEIE = 0)"] : []),
  ].join("\n");
}

/**
 * PIC18 con prioridades: INTERRUPT_Initialize() pone IPEN y el bit IP de cada fuente; dos gestores, uno por vector
 * (__interrupt(high_priority) en 0x0008 y __interrupt(low_priority) en 0x0018). Sin PEIE: lo reemplaza GIEL.
 */
function priorityManager(chip, resolved, ctx) {
  const list = resolved.interrupts;
  const high = list.filter((i) => i.level !== "low");
  const low = list.filter((i) => i.level === "low");
  const check = (i) => `${i.enable.reg}bits.${i.enable.bit} == 1 && ${i.flag.reg}bits.${i.flag.bit} == 1`;
  const branches = (items) => items.map((i, n) => `    ${n ? "else if" : "if"} (${check(i)})\n    {\n        ${i.isr}();\n    }`).join("\n");
  const prio = chip.interrupts.priority.enable;
  const ip = list.filter((i) => i.priority).map((i) => `    ${i.priority.reg}bits.${i.priority.bit} = ${i.level === "low" ? 0 : 1};   // ${i.module}: ${i.level === "low" ? "baja" : "alta"}`);
  const includes = [...new Set(list.map((i) => includeOf(chip, i.module)).filter(Boolean))].map((h) => `#include "${h}"`);
  const manager = (kind, items) => items.length
    ? `void __interrupt(${kind}_priority) INTERRUPT_InterruptManager${kind === "high" ? "High" : "Low"}(void)\n{\n${branches(items)}\n}\n`
    : "";
  return {
    "interrupt_manager.h": header("interrupt_manager.h", "Gestor de interrupciones con prioridades", ctx, `${macros(chip, true)}

void INTERRUPT_Initialize(void);
${high.length ? "void __interrupt(high_priority) INTERRUPT_InterruptManagerHigh(void);\n" : ""}${low.length ? "void __interrupt(low_priority) INTERRUPT_InterruptManagerLow(void);" : ""}`),
    "interrupt_manager.c": `${banner("interrupt_manager.c", "Despacho de interrupciones con prioridades: vector alto (0x0008) y bajo (0x0018)", ctx)}#include <xc.h>
#include "interrupt_manager.h"
${includes.join("\n")}

void INTERRUPT_Initialize(void)
{
    // activa las prioridades: cada fuente va al vector alto o al bajo según su bit IP
    ${prio.reg}bits.${prio.bit} = 1;
${ip.join("\n")}
}

${manager("high", high)}
${manager("low", low)}`,
  };
}

/** El .h que declara el ISR de un módulo. */
function includeOf(chip, module) {
  if (module === "PINS") return "pin_manager.h";
  const files = { TMR0: "tmr0.h", TMR1: "tmr1.h", TMR2: "tmr2.h", TMR3: "tmr3.h", ADC: "adc.h", EUSART: "eusart.h", EXT_INT: "ext_int.h" };
  if (files[module]) return files[module];
  const m = /^(PWM|CCP)(\d)$/.exec(module);
  return m ? `${m[1].toLowerCase()}${m[2]}.h` : undefined;
}

function generate(chip, state, resolved, layout = DRIVER_LAYOUT) {
  const ctx = resolved.ctx;
  const files = {};
  const sys = SYSTEM.c(chip, state.system, ctx, resolved.results.SYSTEM);
  files["device_config.h"] = sys["device_config.h"];
  files["device_config.c"] = sys["device_config.c"];
  Object.assign(files, PINS.c(chip, state.pins, ctx, resolved.results.PINS));
  const modules = Object.keys(resolved.results).filter((id) => id !== "SYSTEM" && id !== "PINS");
  const headers = [];
  for (const id of modules) {
    const out = moduleById(chip, id).c(chip, state.modules[id], ctx, resolved.results[id]);
    for (const [name, text] of Object.entries(out)) {
      files[name] = text;
      if (name.endsWith(".h")) headers.push(name);
    }
  }
  Object.assign(files, interruptManager(chip, resolved, ctx));
  const inits = modules.map(initName).filter(Boolean);
  files[layout.header] = header(layout.header, "SYSTEM_Initialize() y los encabezados de todos los módulos", ctx, `#include "device_config.h"
#include "pin_manager.h"
#include "interrupt_manager.h"
${headers.map((h) => `#include "${h}"`).join("\n")}

void SYSTEM_Initialize(void);
void OSCILLATOR_Initialize(void);`);
  files[layout.source] = `${banner(layout.source, "Inicialización del sistema", ctx)}#include "${layout.header}"

void SYSTEM_Initialize(void)
{
${resolved.priority ? "    INTERRUPT_Initialize();\n" : ""}    OSCILLATOR_Initialize();
    PIN_MANAGER_Initialize();
${inits.map((f) => `    ${f}();`).join("\n")}
}

${sys.oscillator}`;
  const out = {};
  for (const [name, text] of Object.entries(files)) {
    const { descriptiveNames } = layout;
    const filename = descriptiveNames ? driverName(name) : name;
    const source = descriptiveNames
      ? text.replace(/^(  |#include ")(\w+\.[ch])(?="$|$)/gm, (_, prefix, file) => prefix + driverName(file))
      : text;
    const formatted = source.replace(/\n{3,}/g, "\n\n");
    out[`${layout.dir}/${filename}`] = descriptiveNames && filename.endsWith(".h") ? macroAliases(formatted) : formatted;
  }
  return out;
}

/** El main.c de partida (solo se escribe si no existe). */
function mainTemplate(chip, resolved, include = includePath("main.c", DRIVER_LAYOUT)) {
  const irq = resolved.interrupts.length > 0;
  const peie = resolved.interrupts.some((i) => i.peripheral);
  return `// PIC: ${chip.device.replace(/^PIC/, "")}
/**
  main.c generado por PyxPic Code Configurator. Este archivo es tuyo: el configurador no lo vuelve a escribir.
*/
#include "${include}"

void main(void)
{
    // inicializa el dispositivo
    SYSTEM_Initialize();

${resolved.priority ? `    // prioridades: GIEH enciende el vector alto y GIEL el bajo
    INTERRUPT_GlobalInterruptHighEnable();
    ${resolved.interrupts.some((i) => i.level === "low") ? "" : "// "}INTERRUPT_GlobalInterruptLowEnable();
` : `    // con interrupciones hay que encender GIE${chip.interrupts.peie ? " y PEIE (periféricos)" : ""}
    ${irq ? "" : "// "}INTERRUPT_GlobalInterruptEnable();
${chip.interrupts.peie ? `    ${peie ? "" : "// "}INTERRUPT_PeripheralInterruptEnable();\n` : ""}`}
    while (1)
    {
        // agrega aquí el código de la aplicación
    }
}
`;
}

module.exports = { DIR, DRIVER_LAYOUT, CLASSIC_DRIVER_LAYOUT, LEGACY_LAYOUT, includePath, generate, mainTemplate };
