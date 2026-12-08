"use strict";

// TMR0, TMR1, TMR2 y TMR3 (PIC18) con la API de MCC Classic (TMRx_Initialize, TMRx_ReadTimer, TMRx_WriteTimer, TMRx_Reload,
// TMRx_SetInterruptHandler...). El periodo se pide en tiempo y se calculan prescaler y valor de recarga.

const calc = require("../calc");
const { opt, header, banner, regWrite, hex, bitName } = require("./util");

const irqOf = (chip, ...ids) => chip.interrupts.list.find((i) => ids.includes(i.id));

function periodInfo(r) {
  if (r.failed) return [{ label: "Periodo", value: r.failed, level: "error" }];
  return [
    { label: "Periodo real", value: calc.formatTime(r.actual) },
    { label: "Error", value: calc.formatError(r.error) },
    { label: "Frecuencia de desborde", value: calc.formatHz(1 / r.actual) },
  ];
}

/** El manejador de interrupción y su puntero, comunes a los tres timers. */
function handlerCode(name, irq, reload) {
  return {
    h: `void ${name}_ISR(void);\nvoid ${name}_SetInterruptHandler(void (* InterruptHandler)(void));\nextern void (*${name}_InterruptHandler)(void);\nvoid ${name}_DefaultInterruptHandler(void);`,
    c: `void (*${name}_InterruptHandler)(void);

void ${name}_ISR(void)
{
    // borra la bandera de interrupción
    ${irq.flag.reg}bits.${irq.flag.bit} = 0;
    ${reload ? `${reload}\n    ` : ""}if (${name}_InterruptHandler)
    {
        ${name}_InterruptHandler();
    }
}

void ${name}_SetInterruptHandler(void (* InterruptHandler)(void))
{
    ${name}_InterruptHandler = InterruptHandler;
}

void ${name}_DefaultInterruptHandler(void)
{
    // agrega aquí el código de la interrupción o usa ${name}_SetInterruptHandler()
}
`,
  };
}

const TMR0 = {
  id: "TMR0",
  title: "TMR0",
  group: "Timer",
  available: (chip) => !!chip.blocks.tmr0,
  defaults: () => ({ clock: "fosc4", edge: "rising", prescaler: "auto", period: "1ms", interrupt: false }),
  resolve(chip, cfg, ctx) {
    const b = chip.blocks.tmr0;
    const ext = cfg.clock === "t0cki";
    const opts = { period: calc.parseTime(cfg.period) ?? 1e-3, prescaler: cfg.prescaler, clockHz: ext ? calc.parseHz(cfg.extHz) : undefined };
    const irq = irqOf(chip, "T0", "TMR0");
    const common = {
      claims: ext ? [{ fn: "T0CKI", dir: "in", label: "reloj de TMR0" }] : [],
      interrupts: cfg.interrupt && irq ? [{ ...irq, isr: "TMR0_ISR" }] : [],
    };
    if (b.kind === "t0con") {
      // PIC18: T0CON con TMR0ON; 8 bits (T08BIT = 1) o 16 bits (T08BIT = 0, recarga en TMR0H:TMR0L)
      const mode = b.bits16 ? cfg.mode || "auto" : "8";
      let r = calc.tmr0(ctx.fosc, { ...opts, bits: mode === "16" ? 16 : 8 });
      if (mode === "auto" && r.failed) r = calc.tmr0(ctx.fosc, { ...opts, bits: 16 });
      const bits = r.bits || (mode === "16" ? 16 : 8);
      const writes = [
        { reg: "T0CON", field: "T0CS", value: ext ? 1 : 0 },
        { reg: "T0CON", field: "T0SE", value: cfg.edge === "falling" ? 1 : 0 },
        { reg: "T0CON", field: "TMR0ON", value: 1 },
      ];
      if (b.bits16) writes.push({ reg: "T0CON", field: "T08BIT", value: bits === 16 ? 0 : 1 });
      if (!r.failed) {
        writes.push({ reg: "T0CON", field: "PSA", value: r.PSA }, { reg: "T0CON", field: "T0PS", value: r.PS });
        if (bits === 16) writes.push({ reg: "TMR0H", value: r.reload >> 8 });
        writes.push({ reg: "TMR0L", value: r.reload & 0xff });
      }
      return {
        ...common,
        writes,
        init: [...(bits === 16 ? ["TMR0H"] : []), "TMR0L", "T0CON"],
        info: [...(r.failed ? [] : [{ label: "Modo", value: `${bits} bits` }, { label: "Prescaler", value: r.prescaler === 1 ? "sin prescaler (PSA=1)" : `1:${r.prescaler}` }, { label: bits === 16 ? "Recarga (TMR0H:TMR0L)" : "Recarga (TMR0L)", value: `${r.reload} (${hex(r.reload, bits)})` }]), ...periodInfo(r)],
        messages: r.failed ? [{ level: "error", text: `TMR0: ${r.failed}${b.bits16 && mode !== "16" ? "" : ""}` }] : [],
        data: { ...r, bits },
      };
    }
    const r = calc.tmr0(ctx.fosc, opts);
    const writes = [{ reg: "OPTION_REG", field: "T0CS", value: ext ? 1 : 0 }, { reg: "OPTION_REG", field: "T0SE", value: cfg.edge === "falling" ? 1 : 0 }];
    if (!r.failed) writes.push({ reg: "OPTION_REG", field: "PSA", value: r.PSA }, { reg: "OPTION_REG", field: "PS", value: r.PS }, { reg: "TMR0", value: r.reload });
    return {
      ...common,
      writes,
      init: ["OPTION_REG", "TMR0"],
      info: [...(r.failed ? [] : [{ label: "Prescaler", value: r.prescaler === 1 ? "sin prescaler (PSA=1)" : `1:${r.prescaler}` }, { label: "Recarga (TMR0)", value: `${r.reload} (${hex(r.reload)})` }]), ...periodInfo(r)],
      messages: r.failed ? [{ level: "error", text: `TMR0: ${r.failed}` }] : [],
      data: r,
    };
  },
  form(chip, cfg) {
    const b = chip.blocks.tmr0;
    return [
      { key: "clock", label: "Fuente de reloj", type: "select", options: [opt("fosc4", "FOSC/4 (ciclo de instrucción)"), opt("t0cki", "Pata T0CKI (contador externo)")] },
      ...(cfg.clock === "t0cki" ? [{ key: "extHz", label: "Frecuencia en T0CKI", type: "hz" }, { key: "edge", label: "Flanco", type: "select", options: [opt("rising", "Subida"), opt("falling", "Bajada")] }] : []),
      ...(b.bits16 ? [{ key: "mode", label: "Modo", type: "select", options: [opt("auto", "Automático (8 bits si alcanza)"), opt("8", "8 bits"), opt("16", "16 bits")] }] : []),
      { key: "prescaler", label: "Prescaler", type: "select", options: [opt("auto", "Automático"), ...calc.TMR0_PRESCALERS.map((p) => opt(p, `1:${p}`))] },
      { key: "period", label: "Periodo deseado", type: "time" },
      { key: "interrupt", label: "Habilitar interrupción de TMR0", type: "bool" },
    ];
  },
  c(chip, cfg, ctx, r) {
    return chip.blocks.tmr0.kind === "t0con" ? tmr0Pic18(chip, ctx, r) : tmr0Mid(chip, ctx, r);
  },
};

function tmr0Mid(chip, ctx, r) {
  const irq = r.interrupts[0];
  const handler = irq ? handlerCode("TMR0", irq, "TMR0 = timer0ReloadVal;") : undefined;
  const ifBit = irqOf(chip, "T0", "TMR0");
  return {
    "tmr0.h": header("tmr0.h", "API de TMR0", ctx, `void TMR0_Initialize(void);
uint8_t TMR0_ReadTimer(void);
void TMR0_WriteTimer(uint8_t timerVal);
void TMR0_Reload(void);
${handler ? handler.h : "bool TMR0_HasOverflowOccured(void);"}`),
    "tmr0.c": `${banner("tmr0.c", "Driver de TMR0", ctx)}#include <xc.h>
#include "tmr0.h"

volatile uint8_t timer0ReloadVal;

void TMR0_Initialize(void)
{
${regWrite(ctx, "OPTION_REG")}

    // periodo ${r.data.actual ? calc.formatTime(r.data.actual) : "?"}
${regWrite(ctx, "TMR0")}
    timer0ReloadVal = TMR0;

    // borra la bandera de interrupción
    ${ifBit.flag.reg}bits.${ifBit.flag.bit} = 0;
${irq ? `\n    // habilita la interrupción de TMR0\n    ${irq.enable.reg}bits.${irq.enable.bit} = 1;\n\n    TMR0_SetInterruptHandler(TMR0_DefaultInterruptHandler);\n` : ""}}

uint8_t TMR0_ReadTimer(void)
{
    return TMR0;
}

void TMR0_WriteTimer(uint8_t timerVal)
{
    TMR0 = timerVal;
}

void TMR0_Reload(void)
{
    TMR0 = timer0ReloadVal;
}
${handler ? `\n${handler.c}` : overflowCode("TMR0", ifBit)}`,
  };
}

/** TMR0 de PIC18 (T0CON): de 8 o 16 bits; en 16 bits TMR0H se escribe antes que TMR0L y se lee después. */
function tmr0Pic18(chip, ctx, r) {
  const irq = r.interrupts[0];
  const wide = r.data.bits === 16;
  const type = wide ? "uint16_t" : "uint8_t";
  const handler = irq ? handlerCode("TMR0", irq, "TMR0_WriteTimer(timer0ReloadVal);") : undefined;
  const ifBit = irqOf(chip, "T0", "TMR0");
  return {
    "tmr0.h": header("tmr0.h", "API de TMR0", ctx, `void TMR0_Initialize(void);
void TMR0_StartTimer(void);
void TMR0_StopTimer(void);
${type} TMR0_ReadTimer(void);
void TMR0_WriteTimer(${type} timerVal);
void TMR0_Reload(void);
${handler ? handler.h : "bool TMR0_HasOverflowOccured(void);"}`),
    "tmr0.c": `${banner("tmr0.c", `Driver de TMR0 (${wide ? "16" : "8"} bits)`, ctx)}#include <xc.h>
#include "tmr0.h"

volatile ${type} timer0ReloadVal;

void TMR0_Initialize(void)
{
    // periodo ${r.data.actual ? calc.formatTime(r.data.actual) : "?"}
${wide ? `${regWrite(ctx, "TMR0H")}\n` : ""}${regWrite(ctx, "TMR0L")}
    timer0ReloadVal = ${wide ? "(uint16_t)((TMR0H << 8) | TMR0L)" : "TMR0L"};

    // borra la bandera de interrupción
    ${ifBit.flag.reg}bits.${ifBit.flag.bit} = 0;
${irq ? `\n    // habilita la interrupción de TMR0\n    ${irq.enable.reg}bits.${irq.enable.bit} = 1;\n    TMR0_SetInterruptHandler(TMR0_DefaultInterruptHandler);\n` : ""}
    // configuración y arranque (TMR0ON)
${regWrite(ctx, "T0CON")}
}

void TMR0_StartTimer(void)
{
    T0CONbits.TMR0ON = 1;
}

void TMR0_StopTimer(void)
{
    T0CONbits.TMR0ON = 0;
}

${type} TMR0_ReadTimer(void)
{
${wide ? `    // leer TMR0L copia TMR0H en su buffer: primero el byte bajo
    uint8_t readLow = TMR0L;
    uint8_t readHigh = TMR0H;
    return (uint16_t)((readHigh << 8) | readLow);` : "    return TMR0L;"}
}

void TMR0_WriteTimer(${type} timerVal)
{
${wide ? `    // TMR0H se carga al escribir TMR0L: primero el byte alto
    TMR0H = (uint8_t)(timerVal >> 8);
    TMR0L = (uint8_t)timerVal;` : "    TMR0L = timerVal;"}
}

void TMR0_Reload(void)
{
    TMR0_WriteTimer(timer0ReloadVal);
}
${handler ? `\n${handler.c}` : overflowCode("TMR0", ifBit)}`,
  };
}

/** TMRx_HasOverflowOccured(): para usar el timer por sondeo. */
function overflowCode(name, ifBit) {
  return `
bool ${name}_HasOverflowOccured(void)
{
    // la bandera se borra al leerla
    bool status = ${ifBit.flag.reg}bits.${ifBit.flag.bit};
    if (status)
    {
        ${ifBit.flag.reg}bits.${ifBit.flag.bit} = 0;
    }
    return status;
}
`;
}

/** TMR1 o TMR3 (PIC18): 16 bits con prescaler 1:1-1:8. TMR3 usa el reloj de la pata T13CKI (o T1CKI) y no tiene oscilador propio. */
function timer16(n) {
  const T = `TMR${n}`;
  const CON = `T${n}CON`;
  const block = (chip) => chip.blocks[`tmr${n}`];
  const pinFn = (chip) => [n === 1 ? "T1CKI" : "T13CKI", n === 1 ? "T13CKI" : "T1CKI", "T3CKI"].find((f) => chip.pinFor(f)) || "T1CKI";
  return {
    id: T,
    title: T,
    group: "Timer",
    available: (chip) => !!block(chip),
    defaults: () => ({ clock: "fosc4", prescaler: "auto", period: "10ms", sync: true, interrupt: false, start: true }),
    resolve(chip, cfg, ctx) {
      const b = block(chip);
      const clockHz = cfg.clock === "t1osc" ? 32768 : cfg.clock === "t1cki" ? calc.parseHz(cfg.extHz) : undefined;
      const r = calc.tmr1(ctx.fosc, { period: calc.parseTime(cfg.period) ?? 10e-3, prescaler: cfg.prescaler, clockHz });
      const writes = [
        { reg: CON, field: `${T}CS`, value: cfg.clock === "fosc4" ? 0 : 1 },
        ...(b.osc ? [{ reg: CON, field: "T1OSCEN", value: cfg.clock === "t1osc" ? 1 : 0 }] : []),
        { reg: CON, field: b.sync, value: b.sync === `nT${n}SYNC` ? (cfg.sync ? 0 : 1) : cfg.sync ? 1 : 0 },
        { reg: CON, field: `${T}ON`, value: cfg.start ? 1 : 0 },
      ];
      if (!r.failed) writes.push({ reg: CON, field: `T${n}CKPS`, value: r.T1CKPS }, { reg: `${T}H`, value: r.reload >> 8 }, { reg: `${T}L`, value: r.reload & 0xff });
      const claims = cfg.clock === "t1cki" ? [{ fn: pinFn(chip), dir: "in", label: `reloj de ${T}` }]
        : cfg.clock === "t1osc" ? [{ fn: "T1OSO", dir: "in", label: "cristal 32 kHz" }, { fn: chip.pinFor("T1OSI") ? "T1OSI" : "T1OSCI", dir: "in", label: "cristal 32 kHz" }] : [];
      const irq = irqOf(chip, T);
      return {
        claims,
        writes,
        init: [CON, `${T}H`, `${T}L`],
        interrupts: cfg.interrupt && irq ? [{ ...irq, isr: `${T}_ISR` }] : [],
        info: [...(r.failed ? [] : [{ label: "Prescaler", value: `1:${r.prescaler}` }, { label: `Recarga (${T}H:${T}L)`, value: `${r.reload} (${hex(r.reload, 16)})` }]), ...periodInfo(r)],
        messages: r.failed ? [{ level: "error", text: `${T}: ${r.failed}` }] : [],
        data: r,
      };
    },
    form(chip, cfg) {
      return [
        { key: "clock", label: "Fuente de reloj", type: "select", options: [opt("fosc4", "FOSC/4"), opt("t1cki", `Pata ${pinFn(chip)}`), ...(block(chip).osc ? [opt("t1osc", "Oscilador de Timer1 (cristal 32,768 kHz)")] : [])] },
        ...(cfg.clock === "t1cki" ? [{ key: "extHz", label: `Frecuencia en ${pinFn(chip)}`, type: "hz" }] : []),
        ...(cfg.clock !== "fosc4" ? [{ key: "sync", label: "Sincronizar el reloj externo", type: "bool" }] : []),
        { key: "prescaler", label: "Prescaler", type: "select", options: [opt("auto", "Automático"), ...[1, 2, 4, 8].map((p) => opt(p, `1:${p}`))] },
        { key: "period", label: "Periodo deseado", type: "time" },
        { key: "start", label: `Arrancar el timer en ${T}_Initialize()`, type: "bool" },
        { key: "interrupt", label: `Habilitar interrupción de ${T}`, type: "bool" },
      ];
    },
    c(chip, cfg, ctx, r) {
      const irq = r.interrupts[0];
      const v = `timer${n}ReloadVal`;
      const handler = irq ? handlerCode(T, irq, `${T}_WriteTimer(${v});`) : undefined;
      const ifBit = irqOf(chip, T);
      const lower = T.toLowerCase();
      return {
        [`${lower}.h`]: header(`${lower}.h`, `API de ${T}`, ctx, `void ${T}_Initialize(void);
void ${T}_StartTimer(void);
void ${T}_StopTimer(void);
uint16_t ${T}_ReadTimer(void);
void ${T}_WriteTimer(uint16_t timerVal);
void ${T}_Reload(void);
${handler ? handler.h : `bool ${T}_HasOverflowOccured(void);`}`),
        [`${lower}.c`]: `${banner(`${lower}.c`, `Driver de ${T}`, ctx)}#include <xc.h>
#include "${lower}.h"

volatile uint16_t ${v};

void ${T}_Initialize(void)
{
    // periodo ${r.data.actual ? calc.formatTime(r.data.actual) : "?"}
${regWrite(ctx, `${T}H`)}
${regWrite(ctx, `${T}L`)}
    ${v} = (uint16_t)((${T}H << 8) | ${T}L);

    // borra la bandera de interrupción
    ${ifBit.flag.reg}bits.${ifBit.flag.bit} = 0;
${irq ? `\n    // habilita la interrupción de ${T}\n    ${irq.enable.reg}bits.${irq.enable.bit} = 1;\n    ${T}_SetInterruptHandler(${T}_DefaultInterruptHandler);\n` : ""}
${regWrite(ctx, CON)}
}

void ${T}_StartTimer(void)
{
    ${CON}bits.${T}ON = 1;
}

void ${T}_StopTimer(void)
{
    ${CON}bits.${T}ON = 0;
}

uint16_t ${T}_ReadTimer(void)
{
    uint8_t readHigh;
    uint8_t readLow;
    // lectura segura con el timer en marcha: se relee ${T}H si cambió
    do
    {
        readHigh = ${T}H;
        readLow = ${T}L;
    } while (readHigh != ${T}H);
    return (uint16_t)((readHigh << 8) | readLow);
}

void ${T}_WriteTimer(uint16_t timerVal)
{
    bool running = ${CON}bits.${T}ON;
    ${CON}bits.${T}ON = 0;
    ${T}H = (uint8_t)(timerVal >> 8);
    ${T}L = (uint8_t)timerVal;
    ${CON}bits.${T}ON = running;
}

void ${T}_Reload(void)
{
    ${T}_WriteTimer(${v});
}
${handler ? `\n${handler.c}` : `
bool ${T}_HasOverflowOccured(void)
{
    bool status = ${ifBit.flag.reg}bits.${ifBit.flag.bit};
    if (status)
    {
        ${ifBit.flag.reg}bits.${ifBit.flag.bit} = 0;
    }
    return status;
}
`}`,
      };
    },
  };
}

const TMR1 = timer16(1);
const TMR3 = timer16(3);

const TMR2 = {
  id: "TMR2",
  title: "TMR2",
  group: "Timer",
  available: (chip) => !!chip.blocks.tmr2,
  defaults: () => ({ prescaler: "auto", postscaler: "auto", period: "1ms", interrupt: false, start: true }),
  resolve(chip, cfg, ctx) {
    const r = calc.tmr2(ctx.fosc, { period: calc.parseTime(cfg.period) ?? 1e-3, prescaler: cfg.prescaler, postscaler: cfg.postscaler });
    const writes = [{ reg: "T2CON", field: "TMR2ON", value: cfg.start ? 1 : 0 }, { reg: "TMR2", value: 0 }];
    if (!r.failed) writes.push({ reg: "T2CON", field: "T2CKPS", value: r.T2CKPS }, { reg: "T2CON", field: bitName(chip, "T2CON", "TOUTPS", "T2OUTPS") || "TOUTPS", value: r.TOUTPS }, { reg: "PR2", value: r.PR2 });
    const irq = irqOf(chip, "TMR2");
    return {
      claims: [],
      writes,
      init: ["PR2", "TMR2", "T2CON"],
      interrupts: cfg.interrupt && irq ? [{ ...irq, isr: "TMR2_ISR" }] : [],
      info: [...(r.failed ? [] : [{ label: "Prescaler / postscaler", value: `1:${r.prescaler} / 1:${r.postscaler}` }, { label: "PR2", value: `${r.PR2} (${hex(r.PR2)})` }, { label: "Periodo de TMR2 (base del PWM)", value: calc.formatTime((r.PR2 + 1) * calc.tcy(ctx.fosc) * r.prescaler) }]), ...periodInfo(r)],
      messages: r.failed ? [{ level: "error", text: `TMR2: ${r.failed}` }] : [],
      data: r,
    };
  },
  form() {
    return [
      { key: "prescaler", label: "Prescaler", type: "select", options: [opt("auto", "Automático"), ...calc.TMR2_PRESCALERS.map((p) => opt(p, `1:${p}`))] },
      { key: "postscaler", label: "Postscaler (solo la interrupción)", type: "select", options: [opt("auto", "Automático"), ...Array.from({ length: 16 }, (_, i) => opt(i + 1, `1:${i + 1}`))] },
      { key: "period", label: "Periodo deseado (con el postscaler)", type: "time" },
      { key: "start", label: "Arrancar el timer en TMR2_Initialize()", type: "bool" },
      { key: "interrupt", label: "Habilitar interrupción de TMR2", type: "bool" },
    ];
  },
  c(chip, cfg, ctx, r) {
    const irq = r.interrupts[0];
    const handler = irq ? handlerCode("TMR2", irq) : undefined;
    const ifBit = irqOf(chip, "TMR2");
    return {
      "tmr2.h": header("tmr2.h", "API de TMR2", ctx, `void TMR2_Initialize(void);
void TMR2_StartTimer(void);
void TMR2_StopTimer(void);
uint8_t TMR2_ReadTimer(void);
void TMR2_WriteTimer(uint8_t timerVal);
void TMR2_LoadPeriodRegister(uint8_t periodVal);
${handler ? handler.h : "bool TMR2_HasOverflowOccured(void);"}`),
      "tmr2.c": `${banner("tmr2.c", "Driver de TMR2", ctx)}#include <xc.h>
#include "tmr2.h"

void TMR2_Initialize(void)
{
${regWrite(ctx, "PR2")}
${regWrite(ctx, "TMR2")}

    // borra la bandera de interrupción
    ${ifBit.flag.reg}bits.${ifBit.flag.bit} = 0;
${irq ? `\n    // habilita la interrupción de TMR2\n    ${irq.enable.reg}bits.${irq.enable.bit} = 1;\n    TMR2_SetInterruptHandler(TMR2_DefaultInterruptHandler);\n` : ""}
${regWrite(ctx, "T2CON")}
}

void TMR2_StartTimer(void)
{
    T2CONbits.TMR2ON = 1;
}

void TMR2_StopTimer(void)
{
    T2CONbits.TMR2ON = 0;
}

uint8_t TMR2_ReadTimer(void)
{
    return TMR2;
}

void TMR2_WriteTimer(uint8_t timerVal)
{
    TMR2 = timerVal;
}

void TMR2_LoadPeriodRegister(uint8_t periodVal)
{
    PR2 = periodVal;
}
${handler ? `\n${handler.c}` : `
bool TMR2_HasOverflowOccured(void)
{
    bool status = ${ifBit.flag.reg}bits.${ifBit.flag.bit};
    if (status)
    {
        ${ifBit.flag.reg}bits.${ifBit.flag.bit} = 0;
    }
    return status;
}
`}`,
    };
  },
};

module.exports = { TMR0, TMR1, TMR2, TMR3 };
