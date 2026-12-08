"use strict";

// Capa 3 del Code Configurator: el código C (estilo XC8, API de MCC Classic) en mcc_generated_files/.
// Cada módulo escribe sus propios archivos; aquí se juntan mcc.h/mcc.c (SYSTEM_Initialize), interrupt_manager y main.c.

const { SYSTEM, PINS, moduleById } = require("../state");
const { header, banner } = require("../modules/util");

const DIR = "mcc_generated_files";

/** Nombre de la función de inicio de cada módulo (como en MCC). */
const INIT = { TMR0: "TMR0_Initialize", TMR1: "TMR1_Initialize", TMR2: "TMR2_Initialize", ADC: "ADC_Initialize", EUSART: "EUSART_Initialize", I2C: "I2C_Initialize", SPI: "SPI_Initialize", CMP: "CMP_Initialize", VREF: "VREF_Initialize", DAC: "DAC_Initialize", EXT_INT: "EXT_INT_Initialize" };
const initName = (id) => INIT[id] || (/^(PWM|CCP)\d$/.test(id) ? `${id}_Initialize` : undefined);

function interruptManager(chip, resolved, ctx) {
  const list = resolved.interrupts;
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
    "interrupt_manager.c": `${banner("interrupt_manager.c", "Despacho de interrupciones: un solo vector (0x0004) en gama media", ctx)}#include <xc.h>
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

function macros(chip) {
  const peie = chip.interrupts.peie;
  return [
    "#define INTERRUPT_GlobalInterruptEnable()      (INTCONbits.GIE = 1)",
    "#define INTERRUPT_GlobalInterruptDisable()     (INTCONbits.GIE = 0)",
    ...(peie ? ["#define INTERRUPT_PeripheralInterruptEnable()  (INTCONbits.PEIE = 1)", "#define INTERRUPT_PeripheralInterruptDisable() (INTCONbits.PEIE = 0)"] : []),
  ].join("\n");
}

/** El .h que declara el ISR de un módulo. */
function includeOf(chip, module) {
  if (module === "PINS") return "pin_manager.h";
  const files = { TMR0: "tmr0.h", TMR1: "tmr1.h", TMR2: "tmr2.h", ADC: "adc.h", EUSART: "eusart.h", EXT_INT: "ext_int.h" };
  if (files[module]) return files[module];
  const m = /^(PWM|CCP)(\d)$/.exec(module);
  return m ? `${m[1].toLowerCase()}${m[2]}.h` : undefined;
}

/** `{ "mcc_generated_files/mcc.c": "...", ... }` con todo el código C del modelo ya resuelto. */
function generate(chip, state, resolved) {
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
  files["mcc.h"] = header("mcc.h", "SYSTEM_Initialize() y los encabezados de todos los módulos", ctx, `#include "device_config.h"
#include "pin_manager.h"
#include "interrupt_manager.h"
${headers.map((h) => `#include "${h}"`).join("\n")}

void SYSTEM_Initialize(void);
void OSCILLATOR_Initialize(void);`);
  files["mcc.c"] = `${banner("mcc.c", "Inicialización del sistema", ctx)}#include "mcc.h"

void SYSTEM_Initialize(void)
{
    OSCILLATOR_Initialize();
    PIN_MANAGER_Initialize();
${inits.map((f) => `    ${f}();`).join("\n")}
}

${sys.oscillator}`;
  const out = {};
  for (const [name, text] of Object.entries(files)) out[`${DIR}/${name}`] = text.replace(/\n{3,}/g, "\n\n");
  return out;
}

/** El main.c de partida (solo se escribe si no existe). */
function mainTemplate(chip, resolved) {
  const irq = resolved.interrupts.length > 0;
  const peie = resolved.interrupts.some((i) => i.peripheral);
  return `// PIC: ${chip.device.replace(/^PIC/, "")}
/**
  main.c generado por PyxPic Code Configurator. Este archivo es tuyo: el configurador no lo vuelve a escribir.
*/
#include "${DIR}/mcc.h"

void main(void)
{
    // inicializa el dispositivo
    SYSTEM_Initialize();

    // con interrupciones hay que encender GIE${chip.interrupts.peie ? " y PEIE (periféricos)" : ""}
    ${irq ? "" : "// "}INTERRUPT_GlobalInterruptEnable();
${chip.interrupts.peie ? `    ${peie ? "" : "// "}INTERRUPT_PeripheralInterruptEnable();\n` : ""}
    while (1)
    {
        // agrega aquí el código de la aplicación
    }
}
`;
}

module.exports = { DIR, generate, mainTemplate };
