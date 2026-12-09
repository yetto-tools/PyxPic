"use strict";

// Comparadores, referencia de voltaje (CVREF), EEPROM de datos (DATAEE_*) e interrupción externa INT.

const { opt, header, banner, regWrite, bitName } = require("./util");

const CMP = {
  id: "CMP",
  title: "Comparadores",
  group: "Comparador",
  available: (chip) => !!chip.blocks.comparator,
  defaults: (chip) => (chip.blocks.comparator.kind === "cmcon" ? { cm: 7, cis: 0, c1inv: false, c2inv: false } : { c1: true, c1ch: 0, c1ref: "pin", c1pol: false, c1oe: false, c2: false, c2ch: 0, c2ref: "pin", c2pol: false, c2oe: false }),
  resolve(chip, cfg) {
    const b = chip.blocks.comparator;
    const writes = [];
    const claims = [];
    const messages = [];
    if (b.kind === "cmcon") {
      writes.push({ reg: b.reg, field: "CM", value: Number(cfg.cm) & 7 });
      if (chip.field(b.reg, "CIS")) writes.push({ reg: b.reg, field: "CIS", value: Number(cfg.cis) ? 1 : 0 });
      for (const [field, key] of [["C1INV", "c1inv"], ["C2INV", "c2inv"], ["CINV", "c1inv"]]) if (chip.field(b.reg, field)) writes.push({ reg: b.reg, field, value: cfg[key] ? 1 : 0 });
      messages.push({ level: "info", text: `Comparadores: qué patas usa cada modo CM depende del PIC (figura de modos del datasheet de ${chip.device}); márcalas como analógicas en el Pin Manager.` });
    } else {
      for (const n of [1, 2]) {
        const reg = `CM${n}CON0`;
        if (!chip.has(reg)) continue;
        const on = !!cfg[`c${n}`];
        writes.push({ reg, field: `C${n}ON`, value: on ? 1 : 0 }, { reg, field: `C${n}CH`, value: Number(cfg[`c${n}ch`]) & 3 }, { reg, field: `C${n}R`, value: cfg[`c${n}ref`] === "cvref" ? 1 : 0 }, { reg, field: `C${n}POL`, value: cfg[`c${n}pol`] ? 1 : 0 }, { reg, field: `C${n}OE`, value: cfg[`c${n}oe`] ? 1 : 0 });
        if (!on) continue;
        claims.push({ fn: `C12IN${Number(cfg[`c${n}ch`]) & 3}-`, dir: "in", analog: true, label: `C${n} entrada −` });
        if (cfg[`c${n}ref`] !== "cvref") claims.push({ fn: `C${n}IN+`, dir: "in", analog: true, label: `C${n} entrada +` });
        if (cfg[`c${n}oe`]) claims.push({ fn: `C${n}OUT`, dir: "out", label: `C${n} salida` });
      }
      // C1 y C2 pueden compartir la misma entrada C12INx-: no es conflicto
      const seen = new Set();
      for (let i = claims.length - 1; i >= 0; i--) {
        if (seen.has(claims[i].fn)) claims.splice(i, 1);
        else seen.add(claims[i].fn);
      }
    }
    const regs = [...new Set(writes.map((w) => w.reg))];
    return { claims, writes, init: regs, messages, info: [], data: {} };
  },
  form(chip, cfg) {
    if (chip.blocks.comparator.kind === "cmcon") {
      return [
        { key: "cm", label: "Modo (CM<2:0>)", type: "select", options: [0, 1, 2, 3, 4, 5, 6, 7].map((v) => opt(v, `CM = ${v}${v === 7 ? " (apagados)" : v === 0 ? " (reset)" : ""}`)), hint: "Ver la figura de modos de los comparadores en el datasheet." },
        { key: "cis", label: "CIS (selección de entrada)", type: "select", options: [opt(0, "0"), opt(1, "1")] },
        { key: "c1inv", label: "Invertir salida C1", type: "bool" },
        ...(chip.field(chip.blocks.comparator.reg, "C2INV") ? [{ key: "c2inv", label: "Invertir salida C2", type: "bool" }] : []),
      ];
    }
    const fields = [];
    for (const n of [1, 2]) {
      fields.push(
        { section: `Comparador C${n}` },
        { key: `c${n}`, label: `Encender C${n}`, type: "bool" },
        { key: `c${n}ch`, label: "Entrada −", type: "select", options: [0, 1, 2, 3].map((v) => opt(v, `C12IN${v}- (${chip.pinFor(`C12IN${v}-`)?.name || "?"})`)), show: (c) => c[`c${n}`] },
        { key: `c${n}ref`, label: "Entrada +", type: "select", options: [opt("pin", `C${n}IN+ (${chip.pinFor(`C${n}IN+`)?.name || "?"})`), opt("cvref", "CVREF interna")], show: (c) => c[`c${n}`] },
        { key: `c${n}pol`, label: "Invertir salida", type: "bool", show: (c) => c[`c${n}`] },
        { key: `c${n}oe`, label: `Sacar la salida a C${n}OUT (${chip.pinFor(`C${n}OUT`)?.name || "?"})`, type: "bool", show: (c) => c[`c${n}`] },
      );
    }
    return fields;
  },
  c(chip, cfg, ctx, r) {
    const b = chip.blocks.comparator;
    const outs = b.kind === "cmcon"
      ? [["C1", bitName(chip, b.reg, "C1OUT", "COUT")], ["C2", bitName(chip, b.reg, "C2OUT")]].filter(([, bit]) => bit).map(([n, bit]) => ({ n, reg: b.reg, bit }))
      : [1, 2].filter((n) => chip.has(`CM${n}CON0`)).map((n) => ({ n: `C${n}`, reg: `CM${n}CON0`, bit: `C${n}OUT` }));
    return {
      "cmp.h": header("cmp.h", "Comparadores", ctx, `void CMP_Initialize(void);\n${outs.map((o) => `bool CMP_${o.n}_GetOutputStatus(void);`).join("\n")}`),
      "cmp.c": `${banner("cmp.c", "Comparadores", ctx)}#include <xc.h>
#include "cmp.h"

void CMP_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
}
${outs.map((o) => `\nbool CMP_${o.n}_GetOutputStatus(void)\n{\n    return ${o.reg}bits.${o.bit};\n}\n`).join("")}`,
    };
  },
};

const VREF = {
  id: "VREF",
  title: "Referencia de voltaje (CVREF)",
  group: "Comparador",
  available: (chip) => !!chip.blocks.vref,
  defaults: () => ({ range: "low", value: 12, output: false, vdd: 5 }),
  resolve(chip, cfg) {
    const reg = chip.blocks.vref.reg;
    const pre = reg === "CVRCON" ? "CVR" : "VR";
    const v = Math.max(0, Math.min(15, Number(cfg.value) || 0));
    const low = cfg.range === "low";
    const vdd = Number(cfg.vdd) || 5;
    const volts = low ? (v / 24) * vdd : vdd / 4 + (v / 32) * vdd;
    const writes = [
      { reg, field: `${pre}EN`, value: 1 },
      { reg, field: `${pre}R`, value: low ? 1 : 0 },
      { reg, field: chip.field(reg, pre) ? pre : `${pre}`, value: v },
    ];
    if (chip.field(reg, `${pre}OE`)) writes.push({ reg, field: `${pre}OE`, value: cfg.output ? 1 : 0 });
    const outPin = chip.pinFor("CVREF") ? "CVREF" : "VREF";
    return {
      claims: cfg.output ? [{ fn: outPin, dir: "in", analog: true, label: "salida CVREF" }] : [],
      writes,
      init: [reg],
      info: [{ label: "Voltaje", value: `${volts.toFixed(3)} V (con VDD = ${vdd} V)` }],
      messages: [],
      data: { volts },
    };
  },
  form() {
    return [
      { key: "range", label: "Rango", type: "select", options: [opt("low", "Bajo: VR/24 · VDD"), opt("high", "Alto: VDD/4 + VR/32 · VDD")] },
      { key: "value", label: "VR (0-15)", type: "number", min: 0, max: 15 },
      { key: "vdd", label: "VDD del circuito (V), solo para el cálculo", type: "number", min: 2, max: 5.5 },
      { key: "output", label: "Sacar CVREF a la pata", type: "bool" },
    ];
  },
  c(chip, cfg, ctx, r) {
    return {
      "vref.h": header("vref.h", "Referencia de voltaje", ctx, "void VREF_Initialize(void);"),
      "vref.c": `${banner("vref.c", `CVREF ≈ ${r.data.volts.toFixed(3)} V`, ctx)}#include <xc.h>
#include "vref.h"

void VREF_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
}
`,
    };
  },
};

const MEMORY = {
  id: "MEMORY",
  title: "EEPROM de datos",
  group: "Memoria",
  available: (chip) => !!chip.blocks.eeprom,
  defaults: () => ({}),
  resolve(chip) {
    return { claims: [], writes: [], init: [], messages: [], info: [{ label: "Tamaño", value: `${chip.blocks.eeprom.bytes} bytes` }], data: {} };
  },
  form() {
    return [{ section: "DATAEE_ReadByte(dirección) y DATAEE_WriteByte(dirección, dato). Cada escritura tarda unos 4 ms." }];
  },
  c(chip, cfg, ctx) {
    const data = chip.blocks.eeprom.data;
    const eepgd = chip.field("EECON1", "EEPGD");
    // PIC18: CFGS = 0 apunta a la EEPROM de datos (con 1, a los registros de configuración)
    const cfgs = chip.blocks.eeprom.cfgs;
    const wide = chip.blocks.eeprom.bytes > 256;
    const ipen = !!chip.field("RCON", "IPEN");
    const addr = wide ? "uint16_t" : "uint8_t";
    return {
      "memory.h": header("memory.h", "EEPROM de datos", ctx, `#define DATAEE_SIZE ${chip.blocks.eeprom.bytes}\n\nvoid DATAEE_WriteByte(${addr} bAdd, uint8_t bData);\nuint8_t DATAEE_ReadByte(${addr} bAdd);`),
      "memory.c": `${banner("memory.c", "EEPROM de datos", ctx)}#include <xc.h>
#include "memory.h"

void DATAEE_WriteByte(${addr} bAdd, uint8_t bData)
{
    uint8_t GIEBitValue = INTCONbits.GIE;
${ipen ? "    uint8_t GIELBitValue = INTCONbits.GIEL;" + String.fromCharCode(10) : ""}
    // una escritura anterior tiene que terminar antes de cambiar la dirección y el dato
    while (EECON1bits.WR)
    {
    }

    EEADR = (uint8_t)bAdd;${wide ? "\n    EEADRH = (uint8_t)(bAdd >> 8);" : ""}
    ${data} = bData;
${eepgd ? "    EECON1bits.EEPGD = 0;\n" : ""}${cfgs ? "    EECON1bits.CFGS = 0;\n" : ""}    EECON1bits.WREN = 1;

    // secuencia obligatoria: sin interrupciones entre 0x55, 0xAA y WR. Se comprueba que GIE quedó en 0: una interrupción pendiente
    // en la instrucción que lo borra lo deja en 1 y rompería la secuencia${ipen ? "; con prioridades también se apagan las de baja prioridad (GIEL)" : ""}
${ipen ? "    INTCONbits.GIEL = 0;" + String.fromCharCode(10) : ""}    do
    {
        INTCONbits.GIE = 0;
    } while (INTCONbits.GIE);
    EECON2 = 0x55;
    EECON2 = 0xAA;
    EECON1bits.WR = 1;
    while (EECON1bits.WR)
    {
    }

    EECON1bits.WREN = 0;
    INTCONbits.GIE = GIEBitValue;
${ipen ? "    INTCONbits.GIEL = GIELBitValue;" + String.fromCharCode(10) : ""}}

uint8_t DATAEE_ReadByte(${addr} bAdd)
{
    EEADR = (uint8_t)bAdd;${wide ? "\n    EEADRH = (uint8_t)(bAdd >> 8);" : ""}
${eepgd ? "    EECON1bits.EEPGD = 0;\n" : ""}${cfgs ? "    EECON1bits.CFGS = 0;\n" : ""}    EECON1bits.RD = 1;
    return ${data};
}
`,
    };
  },
};

const EXT_INT_MID = {
  id: "EXT_INT",
  title: "INT (interrupción externa)",
  group: "Interrupción",
  available: (chip) => !!chip.blocks.extInt && !!chip.interrupts.list.find((i) => i.id === "INT"),
  defaults: () => ({ edge: "rising" }),
  resolve(chip, cfg) {
    const irq = chip.interrupts.list.find((i) => i.id === "INT");
    return {
      claims: [{ fn: "INT", dir: "in", label: "INT" }],
      writes: chip.blocks.extInt.edge ? [{ reg: "OPTION_REG", field: "INTEDG", value: cfg.edge === "falling" ? 0 : 1 }] : [],
      init: chip.blocks.extInt.edge ? ["OPTION_REG"] : [],
      interrupts: [{ ...irq, isr: "INT_ISR" }],
      info: [{ label: "Pata", value: chip.pinFor("INT")?.name || "?" }],
      messages: [],
      data: {},
    };
  },
  form() {
    return [{ key: "edge", label: "Flanco", type: "select", options: [opt("rising", "Subida"), opt("falling", "Bajada")] }];
  },
  c(chip, cfg, ctx, r) {
    const irq = r.interrupts[0];
    return {
      "ext_int.h": header("ext_int.h", "Interrupción externa INT", ctx, `void EXT_INT_Initialize(void);
void INT_ISR(void);
void INT_SetInterruptHandler(void (* InterruptHandler)(void));
extern void (*INT_InterruptHandler)(void);
void INT_DefaultInterruptHandler(void);
#define EXT_INT_risingEdgeSet()   (OPTION_REGbits.INTEDG = 1)
#define EXT_INT_fallingEdgeSet()  (OPTION_REGbits.INTEDG = 0)`),
      "ext_int.c": `${banner("ext_int.c", "Interrupción externa INT", ctx)}#include <xc.h>
#include "ext_int.h"

void (*INT_InterruptHandler)(void);

void EXT_INT_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
    ${irq.flag.reg}bits.${irq.flag.bit} = 0;
    INT_SetInterruptHandler(INT_DefaultInterruptHandler);
    ${irq.enable.reg}bits.${irq.enable.bit} = 1;
}

void INT_ISR(void)
{
    ${irq.flag.reg}bits.${irq.flag.bit} = 0;
    if (INT_InterruptHandler)
    {
        INT_InterruptHandler();
    }
}

void INT_SetInterruptHandler(void (* InterruptHandler)(void))
{
    INT_InterruptHandler = InterruptHandler;
}

void INT_DefaultInterruptHandler(void)
{
    // agrega aquí el código de la interrupción o usa INT_SetInterruptHandler()
}
`,
    };
  },
};

/**
 * DAC con la API de MCC (DAC_Initialize, DAC_SetOutput, DAC_GetOutput). Todo sale de los campos del EDC: DACEN, DACOE,
 * DACPSS y el nivel DACR. Qué fuente es cada valor de DACPSS y qué hacen DACLPS/DACRNG/DACFM está en el datasheet, no en el
 * .atpack: se eligen por su valor y el nivel se muestra como fracción del rango de referencia, sin inventar voltios.
 */
const DAC = {
  id: "DAC",
  title: "DAC",
  group: "Comparador",
  available: (chip) => !!chip.blocks.dac?.supported,
  defaults: (chip) => ({ enable: true, level: 2 ** (chip.blocks.dac.bits - 1), output: false, source: 0, extras: {} }),
  resolve(chip, cfg) {
    const b = chip.blocks.dac;
    const max = 2 ** b.bits - 1;
    const level = Math.max(0, Math.min(max, Math.round(Number(cfg.level) || 0)));
    const writes = [
      { reg: b.con, field: "DACEN", value: cfg.enable ? 1 : 0 },
      { reg: b.con, field: "DACOE", value: cfg.output ? 1 : 0 },
      { reg: b.level, field: "DACR", value: level },
    ];
    if (b.source) writes.push({ reg: b.con, field: b.source, value: Number(cfg.source) & ((1 << b.sourceWidth) - 1) });
    for (const f of b.extras) writes.push({ reg: b.con, field: f, value: cfg.extras?.[f] ? 1 : 0 });
    const pin = chip.pinFor("DACOUT");
    return {
      claims: cfg.output && pin ? [{ fn: "DACOUT", dir: "out", analog: true, label: "salida del DAC" }] : [],
      writes,
      init: [b.con, b.level],
      info: [
        { group: "DAC", label: "Nivel", value: `${level} de ${max}`, detail: `${b.bits} bits · ${(100 * level / 2 ** b.bits).toFixed(1)} % del rango de referencia`, emphasis: true },
        { group: "DAC", label: "Salida", value: cfg.output ? `en ${pin?.name || "DACOUT"}` : "solo interna", detail: cfg.output ? "DACOE = 1: la pata queda como salida analógica" : "para el comparador o el ADC" },
      ],
      messages: [{ level: "info", text: "El voltaje del DAC depende de la fuente elegida (DACPSS): qué fuente es cada valor está en el datasheet del PIC (no viene en el .atpack)." }],
      data: { level, max },
    };
  },
  form(chip, cfg) {
    const b = chip.blocks.dac;
    const pin = chip.pinFor("DACOUT");
    return [
      { key: "enable", label: "Encender el DAC (DACEN)", type: "bool" },
      { key: "level", label: `Nivel (DACR, 0 a ${2 ** b.bits - 1})`, type: "number", min: 0, max: 2 ** b.bits - 1 },
      ...(b.source ? [{ key: "source", label: `Fuente de referencia (${b.source})`, type: "select", options: Array.from({ length: 1 << b.sourceWidth }, (_, i) => opt(i, `${b.source} = ${i}`)), hint: "Qué fuente es cada valor (VDD, VREF+, FVR…) está en el datasheet." }] : []),
      ...b.extras.map((f) => ({ key: `extras.${f}`, label: `${f} (ver datasheet)`, type: "bool" })),
      { key: "output", label: `Sacar la salida a la pata${pin ? ` ${pin.name} (DACOUT)` : ""} (DACOE)`, type: "bool" },
    ];
  },
  c(chip, cfg, ctx, r) {
    const b = chip.blocks.dac;
    return {
      "dac.h": header("dac.h", "Convertidor digital-analógico (DAC)", ctx, `#define DAC_MAX ${2 ** b.bits - 1}

void DAC_Initialize(void);
void DAC_SetOutput(uint8_t inputData);
uint8_t DAC_GetOutput(void);`),
      "dac.c": `${banner("dac.c", `DAC de ${b.bits} bits`, ctx)}#include <xc.h>
#include "dac.h"

void DAC_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
}

void DAC_SetOutput(uint8_t inputData)
{
    ${b.level} = (uint8_t)(inputData & DAC_MAX);
}

uint8_t DAC_GetOutput(void)
{
    return (uint8_t)(${b.level} & DAC_MAX);
}
`,
    };
  },
};


/** INT0/INT1/INT2 de PIC18: cada una con su flanco (INTCON2.INTEDGn); INT0 siempre es de prioridad alta. */
const EXT_INT_PIC18 = {
  defaults: (chip) => Object.fromEntries(chip.blocks.extInt.list.flatMap((x) => [[`int${x.n}`, x.n === 0], [`edge${x.n}`, "rising"]])),
  resolve(chip, cfg) {
    const on = chip.blocks.extInt.list.filter((x) => cfg[`int${x.n}`]);
    const messages = on.length ? [] : [{ level: "warning", text: "INT: ninguna entrada (INT0/INT1/INT2) está habilitada." }];
    const interrupts = [];
    for (const x of on) {
      const irq = chip.interrupts.list.find((i) => i.id === `INT${x.n}`);
      if (irq) interrupts.push({ ...irq, isr: `INT${x.n}_ISR` });
      else messages.push({ level: "error", text: `INT${x.n}: no se encontró su bandera en el EDC.` });
    }
    const edged = on.filter((x) => x.edge);
    return {
      claims: on.map((x) => ({ fn: `INT${x.n}`, dir: "in", label: `INT${x.n}` })),
      writes: edged.map((x) => ({ reg: x.edge.reg, field: x.edge.bit, value: cfg[`edge${x.n}`] === "falling" ? 0 : 1 })),
      init: edged.length ? [...new Set(edged.map((x) => x.edge.reg))] : [],
      interrupts,
      info: on.map((x) => ({ label: `INT${x.n}`, value: `${x.pin || "?"}, flanco de ${cfg[`edge${x.n}`] === "falling" ? "bajada" : "subida"}` })),
      messages,
      data: {},
    };
  },
  form(chip, cfg) {
    return chip.blocks.extInt.list.flatMap((x) => [
      { key: `int${x.n}`, label: `Habilitar INT${x.n} (${x.pin || "?"})${x.n === 0 ? " · siempre de prioridad alta" : ""}`, type: "bool" },
      ...(cfg[`int${x.n}`] ? [{ key: `edge${x.n}`, label: `Flanco de INT${x.n}`, type: "select", options: [opt("rising", "Subida"), opt("falling", "Bajada")] }] : []),
    ]);
  },
  c(chip, cfg, ctx, r) {
    const list = r.interrupts;
    const names = list.map((i) => i.isr.replace(/_ISR$/, ""));
    const n = (name) => name.replace(/^INT/, "");
    return {
      "ext_int.h": header("ext_int.h", "Interrupciones externas INT0/INT1/INT2", ctx, `void EXT_INT_Initialize(void);
${names.map((x) => `void ${x}_ISR(void);
void ${x}_SetInterruptHandler(void (* InterruptHandler)(void));
extern void (*${x}_InterruptHandler)(void);
void ${x}_DefaultInterruptHandler(void);
#define EXT_${x}_risingEdgeSet()   (INTCON2bits.INTEDG${n(x)} = 1)
#define EXT_${x}_fallingEdgeSet()  (INTCON2bits.INTEDG${n(x)} = 0)`).join("\n\n")}`),
      "ext_int.c": `${banner("ext_int.c", "Interrupciones externas INT0/INT1/INT2", ctx)}#include <xc.h>
#include "ext_int.h"

${names.map((x) => `void (*${x}_InterruptHandler)(void);`).join("\n")}

void EXT_INT_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
${list.map((i, k) => `    ${i.flag.reg}bits.${i.flag.bit} = 0;
    ${names[k]}_SetInterruptHandler(${names[k]}_DefaultInterruptHandler);
    ${i.enable.reg}bits.${i.enable.bit} = 1;`).join("\n")}
}
${list.map((i, k) => `
void ${names[k]}_ISR(void)
{
    ${i.flag.reg}bits.${i.flag.bit} = 0;
    if (${names[k]}_InterruptHandler)
    {
        ${names[k]}_InterruptHandler();
    }
}

void ${names[k]}_SetInterruptHandler(void (* InterruptHandler)(void))
{
    ${names[k]}_InterruptHandler = InterruptHandler;
}

void ${names[k]}_DefaultInterruptHandler(void)
{
    // agrega aquí el código de la interrupción o usa ${names[k]}_SetInterruptHandler()
}
`).join("")}`,
    };
  },
};

/** INT: una pata en gama media (INTE, OPTION_REG.INTEDG) o INT0/INT1/INT2 en PIC18. */
const isPic18Int = (chip) => chip.blocks.extInt?.kind === "pic18";
const EXT_INT = {
  id: "EXT_INT",
  title: "INT (interrupción externa)",
  group: "Interrupción",
  available: (chip) => (isPic18Int(chip) ? chip.blocks.extInt.list.length > 0 : EXT_INT_MID.available(chip)),
  defaults: (chip, state) => (isPic18Int(chip) ? EXT_INT_PIC18 : EXT_INT_MID).defaults(chip, state),
  resolve: (chip, cfg, ctx) => (isPic18Int(chip) ? EXT_INT_PIC18 : EXT_INT_MID).resolve(chip, cfg, ctx),
  form: (chip, cfg, ctx) => (isPic18Int(chip) ? EXT_INT_PIC18 : EXT_INT_MID).form(chip, cfg, ctx),
  c: (chip, cfg, ctx, r) => (isPic18Int(chip) ? EXT_INT_PIC18 : EXT_INT_MID).c(chip, cfg, ctx, r),
};

module.exports = { CMP, VREF, MEMORY, EXT_INT, DAC };
