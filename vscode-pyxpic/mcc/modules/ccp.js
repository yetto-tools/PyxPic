"use strict";

// PWMx (CCP en modo PWM sobre TMR2) y CCPx en captura/comparación, con la API de MCC Classic.
// Como en MCC, la frecuencia del PWM la fija TMR2 (su periodo); aquí se elige el ciclo de trabajo.

/** La función de la pata del CCP: CCPn, o ECCPn / PnA en los PIC18 con ECCP (18F8722: RC2/ECCP1/P1A). */
const ccpPin = (chip, n) => [`CCP${n}`, `ECCP${n}`, `P${n}A`].find((f) => chip.pinFor(f)) || `CCP${n}`;

const calc = require("../calc");
const { opt, header, banner, regWrite, hex } = require("./util");

function pwmModule(ccp) {
  const id = `PWM${ccp.n}`;
  const con = ccp.reg;
  const ccpr = `CCPR${ccp.n}L`;
  return {
    id,
    title: id,
    group: "CCP",
    needs: ["TMR2"],
    exclusive: `CCP${ccp.n}`,
    available: (chip) => chip.blocks.ccp.some((c) => c.n === ccp.n) && !!chip.blocks.tmr2,
    defaults: () => ({ duty: 50 }),
    resolve(chip, cfg, ctx) {
      const t2 = ctx.results.TMR2?.data;
      const messages = [];
      if (!t2 || t2.failed) {
        messages.push({ level: "error", text: `${id}: necesita TMR2 configurado (su periodo es el del PWM).` });
        return { claims: [{ fn: ccpPin(chip, ccp.n), dir: "out", label: id }], writes: [], init: [], messages, info: [], data: {} };
      }
      const periodCounts = 4 * (t2.PR2 + 1);
      const dutyValue = Math.min(1023, Math.round((Math.max(0, Math.min(100, Number(cfg.duty))) / 100) * periodCounts));
      const freq = ctx.fosc / (4 * t2.prescaler * (t2.PR2 + 1));
      // los 2 bits bajos del ciclo de trabajo: DCxB (16F88x) o CCPxX:CCPxY (16F87xA, 16F62x); siempre en <5:4>
      const low = chip.field(con, `DC${ccp.n}B`)
        ? [{ reg: con, field: `DC${ccp.n}B`, value: dutyValue & 3 }]
        : [{ reg: con, field: `CCP${ccp.n}X`, value: (dutyValue >> 1) & 1 }, { reg: con, field: `CCP${ccp.n}Y`, value: dutyValue & 1 }];
      const resolved = [{ reg: con, field: `CCP${ccp.n}M`, value: 0b1100 }, ...low, { reg: ccpr, value: dutyValue >> 2 }];
      if (ccp.eccp) resolved.push({ reg: con, field: `P${ccp.n}M`, value: 0 });
      return {
        claims: [{ fn: ccpPin(chip, ccp.n), dir: "out", label: id }],
        writes: resolved,
        init: [con, ccpr],
        info: [
          { label: "Frecuencia (de TMR2)", value: calc.formatHz(freq) },
          { label: "Resolución", value: `${Math.log2(periodCounts).toFixed(1)} bits` },
          { label: "Valor del ciclo de trabajo", value: `${dutyValue} de ${periodCounts} (${hex(dutyValue, 12)})` },
        ],
        messages,
        data: { dutyValue, periodCounts, freq },
      };
    },
    form() {
      return [
        { key: "duty", label: "Ciclo de trabajo (%)", type: "number", min: 0, max: 100 },
        { section: `Salida en ${"CCP" + ccp.n}; la frecuencia se elige con el periodo de TMR2.` },
      ];
    },
    c(chip, cfg, ctx, r) {
      const name = id;
      return {
        [`pwm${ccp.n}.h`]: header(`pwm${ccp.n}.h`, `API de ${name}`, ctx, `void ${name}_Initialize(void);
void ${name}_LoadDutyValue(uint16_t dutyValue);`),
        [`pwm${ccp.n}.c`]: `${banner(`pwm${ccp.n}.c`, `${name}: PWM de CCP${ccp.n} sobre TMR2`, ctx)}#include <xc.h>
#include "pwm${ccp.n}.h"

void ${name}_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
}

void ${name}_LoadDutyValue(uint16_t dutyValue)
{
    // los 8 bits altos en CCPR${ccp.n}L y los 2 bajos en ${con}<5:4>
    ${ccpr} = (uint8_t)(dutyValue >> 2);
    ${con} = (uint8_t)((${con} & 0xCF) | ((dutyValue & 0x0003) << 4));
}
`,
      };
    },
  };
}

/** CCPx en captura o comparación (sin PWM). */
function ccpModule(ccp) {
  const id = `CCP${ccp.n}`;
  const con = ccp.reg;
  const MODES = [
    opt(0b0100, "Captura: cada flanco de bajada"),
    opt(0b0101, "Captura: cada flanco de subida"),
    opt(0b0110, "Captura: cada 4 flancos de subida"),
    opt(0b0111, "Captura: cada 16 flancos de subida"),
    opt(0b1000, "Comparación: pone la pata en 1"),
    opt(0b1001, "Comparación: pone la pata en 0"),
    opt(0b1010, "Comparación: solo interrupción"),
    opt(0b1011, "Comparación: evento especial (reinicia TMR1)"),
  ];
  return {
    id,
    title: `${id} (captura/comparación)`,
    group: "CCP",
    needs: ["TMR1"],
    exclusive: `CCP${ccp.n}`,
    available: (chip) => chip.blocks.ccp.some((c) => c.n === ccp.n) && !!chip.blocks.tmr1,
    defaults: () => ({ mode: 0b0101, compare: 1000, interrupt: false }),
    resolve(chip, cfg) {
      const mode = Number(cfg.mode);
      const capture = mode < 0b1000;
      const writes = [{ reg: con, field: `CCP${ccp.n}M`, value: mode }];
      if (!capture) writes.push({ reg: `CCPR${ccp.n}H`, value: (Number(cfg.compare) >> 8) & 0xff }, { reg: `CCPR${ccp.n}L`, value: Number(cfg.compare) & 0xff });
      const irq = chip.interrupts.list.find((i) => i.id === id);
      const pinUsed = capture || mode <= 0b1001;
      return {
        claims: pinUsed ? [{ fn: ccpPin(chip, ccp.n), dir: capture ? "in" : "out", label: id }] : [],
        writes,
        init: capture ? [con] : [`CCPR${ccp.n}H`, `CCPR${ccp.n}L`, con],
        interrupts: cfg.interrupt && irq ? [{ ...irq, isr: `${id}_ISR` }] : [],
        info: [{ label: "Modo", value: MODES.find((m) => m.value === mode)?.label || "?" }],
        messages: [],
        data: { capture },
      };
    },
    form(chip, cfg) {
      return [
        { key: "mode", label: "Modo", type: "select", options: MODES },
        ...(Number(cfg.mode) >= 0b1000 ? [{ key: "compare", label: "Valor de comparación (TMR1)", type: "number", min: 0, max: 65535 }] : []),
        { key: "interrupt", label: `Habilitar interrupción de ${id}`, type: "bool" },
      ];
    },
    c(chip, cfg, ctx, r) {
      const irq = r.interrupts[0];
      const flag = chip.interrupts.list.find((i) => i.id === id);
      return {
        [`ccp${ccp.n}.h`]: header(`ccp${ccp.n}.h`, `API de ${id}`, ctx, `void ${id}_Initialize(void);
${r.data.capture ? `uint16_t ${id}_CaptureRead(void);\nbool ${id}_IsCapturedDataReady(void);` : `void ${id}_SetCompareCount(uint16_t compareCount);\nbool ${id}_IsCompareComplete(void);`}
${irq ? `void ${id}_ISR(void);\nvoid ${id}_SetInterruptHandler(void (* InterruptHandler)(void));\nextern void (*${id}_InterruptHandler)(void);` : ""}`),
        [`ccp${ccp.n}.c`]: `${banner(`ccp${ccp.n}.c`, `Driver de ${id}`, ctx)}#include <xc.h>
#include "ccp${ccp.n}.h"
${irq ? `\nvoid (*${id}_InterruptHandler)(void);\n` : ""}
void ${id}_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
    ${flag.flag.reg}bits.${flag.flag.bit} = 0;
${irq ? `    ${irq.enable.reg}bits.${irq.enable.bit} = 1;\n` : ""}}
${r.data.capture ? `
uint16_t ${id}_CaptureRead(void)
{
    return (uint16_t)((CCPR${ccp.n}H << 8) | CCPR${ccp.n}L);
}

bool ${id}_IsCapturedDataReady(void)
{
    bool status = ${flag.flag.reg}bits.${flag.flag.bit};
    if (status)
    {
        ${flag.flag.reg}bits.${flag.flag.bit} = 0;
    }
    return status;
}
` : `
void ${id}_SetCompareCount(uint16_t compareCount)
{
    CCPR${ccp.n}H = (uint8_t)(compareCount >> 8);
    CCPR${ccp.n}L = (uint8_t)compareCount;
}

bool ${id}_IsCompareComplete(void)
{
    bool status = ${flag.flag.reg}bits.${flag.flag.bit};
    if (status)
    {
        ${flag.flag.reg}bits.${flag.flag.bit} = 0;
    }
    return status;
}
`}${irq ? `
void ${id}_ISR(void)
{
    ${irq.flag.reg}bits.${irq.flag.bit} = 0;
    if (${id}_InterruptHandler)
    {
        ${id}_InterruptHandler();
    }
}

void ${id}_SetInterruptHandler(void (* InterruptHandler)(void))
{
    ${id}_InterruptHandler = InterruptHandler;
}
` : ""}`,
      };
    },
  };
}

module.exports = { pwmModule, ccpModule };
