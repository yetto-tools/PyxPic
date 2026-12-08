"use strict";

// TMR0, TMR1 y TMR2 con la API de MCC Classic (TMRx_Initialize, TMRx_ReadTimer, TMRx_WriteTimer, TMRx_Reload,
// TMRx_SetInterruptHandler...). El periodo se pide en tiempo y se calculan prescaler y valor de recarga.

const calc = require("../calc");
const { opt, header, banner, regWrite, hex } = require("./util");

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
function handlerCode(name, irq) {
  return {
    h: `void ${name}_ISR(void);\nvoid ${name}_SetInterruptHandler(void (* InterruptHandler)(void));\nextern void (*${name}_InterruptHandler)(void);\nvoid ${name}_DefaultInterruptHandler(void);`,
    c: `void (*${name}_InterruptHandler)(void);

void ${name}_ISR(void)
{
    // borra la bandera de interrupción
    ${irq.flag.reg}bits.${irq.flag.bit} = 0;
    ${name === "TMR0" ? "TMR0 = timer0ReloadVal;\n    " : name === "TMR1" ? "TMR1_WriteTimer(timer1ReloadVal);\n    " : ""}if (${name}_InterruptHandler)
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
    const ext = cfg.clock === "t0cki";
    const r = calc.tmr0(ctx.fosc, { period: calc.parseTime(cfg.period) ?? 1e-3, prescaler: cfg.prescaler, clockHz: ext ? calc.parseHz(cfg.extHz) : undefined });
    const writes = [{ reg: "OPTION_REG", field: "T0CS", value: ext ? 1 : 0 }, { reg: "OPTION_REG", field: "T0SE", value: cfg.edge === "falling" ? 1 : 0 }];
    if (!r.failed) writes.push({ reg: "OPTION_REG", field: "PSA", value: r.PSA }, { reg: "OPTION_REG", field: "PS", value: r.PS }, { reg: "TMR0", value: r.reload });
    const irq = irqOf(chip, "T0", "TMR0");
    return {
      claims: ext ? [{ fn: "T0CKI", dir: "in", label: "reloj de TMR0" }] : [],
      writes,
      init: ["OPTION_REG", "TMR0"],
      interrupts: cfg.interrupt && irq ? [{ ...irq, isr: "TMR0_ISR" }] : [],
      info: [...(r.failed ? [] : [{ label: "Prescaler", value: r.prescaler === 1 ? "sin prescaler (PSA=1)" : `1:${r.prescaler}` }, { label: "Recarga (TMR0)", value: `${r.reload} (${hex(r.reload)})` }]), ...periodInfo(r)],
      messages: r.failed ? [{ level: "error", text: `TMR0: ${r.failed}` }] : [],
      data: r,
    };
  },
  form(chip, cfg) {
    return [
      { key: "clock", label: "Fuente de reloj", type: "select", options: [opt("fosc4", "FOSC/4 (ciclo de instrucción)"), opt("t0cki", "Pata T0CKI (contador externo)")] },
      ...(cfg.clock === "t0cki" ? [{ key: "extHz", label: "Frecuencia en T0CKI", type: "hz" }, { key: "edge", label: "Flanco", type: "select", options: [opt("rising", "Subida"), opt("falling", "Bajada")] }] : []),
      { key: "prescaler", label: "Prescaler", type: "select", options: [opt("auto", "Automático"), ...calc.TMR0_PRESCALERS.map((p) => opt(p, `1:${p}`))] },
      { key: "period", label: "Periodo deseado", type: "time" },
      { key: "interrupt", label: "Habilitar interrupción de TMR0", type: "bool" },
    ];
  },
  c(chip, cfg, ctx, r) {
    const irq = r.interrupts[0];
    const handler = irq ? handlerCode("TMR0", irq) : undefined;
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
${handler ? `\n${handler.c}` : `
bool TMR0_HasOverflowOccured(void)
{
    // la bandera se borra al leerla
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

const TMR1 = {
  id: "TMR1",
  title: "TMR1",
  group: "Timer",
  available: (chip) => !!chip.blocks.tmr1,
  defaults: () => ({ clock: "fosc4", prescaler: "auto", period: "10ms", sync: true, interrupt: false, start: true }),
  resolve(chip, cfg, ctx) {
    const clockHz = cfg.clock === "t1osc" ? 32768 : cfg.clock === "t1cki" ? calc.parseHz(cfg.extHz) : undefined;
    const r = calc.tmr1(ctx.fosc, { period: calc.parseTime(cfg.period) ?? 10e-3, prescaler: cfg.prescaler, clockHz });
    const b = chip.blocks.tmr1;
    const writes = [
      { reg: "T1CON", field: "TMR1CS", value: cfg.clock === "fosc4" ? 0 : 1 },
      { reg: "T1CON", field: "T1OSCEN", value: cfg.clock === "t1osc" ? 1 : 0 },
      { reg: "T1CON", field: b.sync, value: b.sync === "nT1SYNC" ? (cfg.sync ? 0 : 1) : cfg.sync ? 1 : 0 },
      { reg: "T1CON", field: "TMR1ON", value: cfg.start ? 1 : 0 },
    ];
    if (!r.failed) writes.push({ reg: "T1CON", field: "T1CKPS", value: r.T1CKPS }, { reg: "TMR1H", value: r.reload >> 8 }, { reg: "TMR1L", value: r.reload & 0xff });
    const claims = cfg.clock === "t1cki" ? [{ fn: "T1CKI", dir: "in", label: "reloj de TMR1" }]
      : cfg.clock === "t1osc" ? [{ fn: "T1OSO", dir: "in", label: "cristal 32 kHz" }, { fn: chip.pinFor("T1OSI") ? "T1OSI" : "T1OSCI", dir: "in", label: "cristal 32 kHz" }] : [];
    const irq = irqOf(chip, "TMR1");
    return {
      claims,
      writes,
      init: ["T1CON", "TMR1H", "TMR1L"],
      interrupts: cfg.interrupt && irq ? [{ ...irq, isr: "TMR1_ISR" }] : [],
      info: [...(r.failed ? [] : [{ label: "Prescaler", value: `1:${r.prescaler}` }, { label: "Recarga (TMR1H:TMR1L)", value: `${r.reload} (${hex(r.reload, 16)})` }]), ...periodInfo(r)],
      messages: r.failed ? [{ level: "error", text: `TMR1: ${r.failed}` }] : [],
      data: r,
    };
  },
  form(chip, cfg) {
    return [
      { key: "clock", label: "Fuente de reloj", type: "select", options: [opt("fosc4", "FOSC/4"), opt("t1cki", "Pata T1CKI"), ...(chip.blocks.tmr1.osc ? [opt("t1osc", "Oscilador de Timer1 (cristal 32,768 kHz)")] : [])] },
      ...(cfg.clock === "t1cki" ? [{ key: "extHz", label: "Frecuencia en T1CKI", type: "hz" }] : []),
      ...(cfg.clock !== "fosc4" ? [{ key: "sync", label: "Sincronizar el reloj externo", type: "bool" }] : []),
      { key: "prescaler", label: "Prescaler", type: "select", options: [opt("auto", "Automático"), ...[1, 2, 4, 8].map((p) => opt(p, `1:${p}`))] },
      { key: "period", label: "Periodo deseado", type: "time" },
      { key: "start", label: "Arrancar el timer en TMR1_Initialize()", type: "bool" },
      { key: "interrupt", label: "Habilitar interrupción de TMR1", type: "bool" },
    ];
  },
  c(chip, cfg, ctx, r) {
    const irq = r.interrupts[0];
    const handler = irq ? handlerCode("TMR1", irq) : undefined;
    const ifBit = irqOf(chip, "TMR1");
    return {
      "tmr1.h": header("tmr1.h", "API de TMR1", ctx, `void TMR1_Initialize(void);
void TMR1_StartTimer(void);
void TMR1_StopTimer(void);
uint16_t TMR1_ReadTimer(void);
void TMR1_WriteTimer(uint16_t timerVal);
void TMR1_Reload(void);
${handler ? handler.h : "bool TMR1_HasOverflowOccured(void);"}`),
      "tmr1.c": `${banner("tmr1.c", "Driver de TMR1", ctx)}#include <xc.h>
#include "tmr1.h"

volatile uint16_t timer1ReloadVal;

void TMR1_Initialize(void)
{
    // periodo ${r.data.actual ? calc.formatTime(r.data.actual) : "?"}
${regWrite(ctx, "TMR1H")}
${regWrite(ctx, "TMR1L")}
    timer1ReloadVal = (uint16_t)((TMR1H << 8) | TMR1L);

    // borra la bandera de interrupción
    ${ifBit.flag.reg}bits.${ifBit.flag.bit} = 0;
${irq ? `\n    // habilita la interrupción de TMR1\n    ${irq.enable.reg}bits.${irq.enable.bit} = 1;\n    TMR1_SetInterruptHandler(TMR1_DefaultInterruptHandler);\n` : ""}
${regWrite(ctx, "T1CON")}
}

void TMR1_StartTimer(void)
{
    T1CONbits.TMR1ON = 1;
}

void TMR1_StopTimer(void)
{
    T1CONbits.TMR1ON = 0;
}

uint16_t TMR1_ReadTimer(void)
{
    uint8_t readHigh;
    uint8_t readLow;
    // lectura segura con el timer en marcha: se relee TMR1H si cambió
    do
    {
        readHigh = TMR1H;
        readLow = TMR1L;
    } while (readHigh != TMR1H);
    return (uint16_t)((readHigh << 8) | readLow);
}

void TMR1_WriteTimer(uint16_t timerVal)
{
    bool running = T1CONbits.TMR1ON;
    T1CONbits.TMR1ON = 0;
    TMR1H = (uint8_t)(timerVal >> 8);
    TMR1L = (uint8_t)timerVal;
    T1CONbits.TMR1ON = running;
}

void TMR1_Reload(void)
{
    TMR1_WriteTimer(timer1ReloadVal);
}
${handler ? `\n${handler.c}` : `
bool TMR1_HasOverflowOccured(void)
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

const TMR2 = {
  id: "TMR2",
  title: "TMR2",
  group: "Timer",
  available: (chip) => !!chip.blocks.tmr2,
  defaults: () => ({ prescaler: "auto", postscaler: "auto", period: "1ms", interrupt: false, start: true }),
  resolve(chip, cfg, ctx) {
    const r = calc.tmr2(ctx.fosc, { period: calc.parseTime(cfg.period) ?? 1e-3, prescaler: cfg.prescaler, postscaler: cfg.postscaler });
    const writes = [{ reg: "T2CON", field: "TMR2ON", value: cfg.start ? 1 : 0 }, { reg: "TMR2", value: 0 }];
    if (!r.failed) writes.push({ reg: "T2CON", field: "T2CKPS", value: r.T2CKPS }, { reg: "T2CON", field: "TOUTPS", value: r.TOUTPS }, { reg: "PR2", value: r.PR2 });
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

module.exports = { TMR0, TMR1, TMR2 };
