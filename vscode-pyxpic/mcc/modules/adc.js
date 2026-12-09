"use strict";

// ADC con la API de MCC Classic (ADC_Initialize, ADC_SelectChannel, ADC_GetConversion...). Los canales se eligen en el
// Pin Manager; las entradas analógicas (ANSEL o la tabla PCFG) las resuelve el Pin Module con lo que pide el ADC.

const calc = require("../calc");
const { opt, header, banner, regWrite, bitName, pinIdent } = require("./util");

/** Reparte un valor de ADCS entre los registros donde vive (ADCON0.ADCS + ADCON1.ADCS2, o ANSEL.ADCS). */
function adcsWrites(adcs, value) {
  const writes = [];
  let shift = 0;
  for (const part of adcs) {
    writes.push({ reg: part.reg, field: part.field, value: (value >> shift) & ((1 << part.width) - 1) });
    shift += part.width;
  }
  return writes;
}

const ADC = {
  id: "ADC",
  title: "ADC",
  group: "ADC",
  available: (chip) => !!chip.blocks.adc?.supported,
  defaults: (chip) => ({ channels: [chip.blocks.adc.channels[0]?.n].filter((n) => n !== undefined), clock: "auto", vref: "vdd", format: "right", acquisition: 5, interrupt: false }),
  resolve(chip, cfg, ctx) {
    const b = chip.blocks.adc;
    const clocks = calc.adcClocks(ctx.fosc, b.adcsWidth);
    const clock = cfg.clock === "auto" ? clocks.recommended : clocks.options.find((o) => o.value === Number(cfg.clock)) || clocks.recommended;
    const messages = [];
    if (!clock.ok) messages.push({ level: "warning", text: `ADC: con ${clock.label} el TAD es ${calc.formatTime(clock.tad)}, menor que el mínimo de 1,6 µs; la conversión puede salir mal.` });
    const channels = (cfg.channels || []).map(Number).filter((n) => b.channels.some((c) => c.n === n));
    if (b.select.confirmed === false) messages.push({ level: "warning", text: `ADC: la tabla PCFG de ${chip.device} no está revisada contra el datasheet (${b.select.source}). Comprueba qué patas quedan analógicas.` });
    if (!channels.length) messages.push({ level: "warning", text: "ADC: no hay canales elegidos; márcalos en el Pin Manager (fila ADC)." });
    const writes = [...adcsWrites(b.adcs, clock.value), { reg: "ADCON0", field: "CHS", value: channels[0] ?? 0 }, { reg: "ADCON0", field: "ADON", value: 1 }];
    if (b.adfm) writes.push({ reg: b.adfm, field: "ADFM", value: cfg.format === "left" ? 0 : 1 });
    // PIC18: adquisición automática (ADCON2.ACQT): el menor número de TAD que cubre el tiempo pedido
    let acqt;
    if (b.acqt) {
      const TADS = [0, 2, 4, 6, 8, 12, 16, 20];
      const need = (Number(cfg.acquisition) || 5) * 1e-6;
      const index = TADS.findIndex((n) => n * clock.tad >= need);
      acqt = { index: index < 0 ? 7 : index, tads: TADS[index < 0 ? 7 : index] };
      writes.push({ reg: b.acqt.reg, field: "ACQT", value: acqt.index });
      if (index < 0) messages.push({ level: "warning", text: `ADC: ni con 20 TAD (${calc.formatTime(20 * clock.tad)}) se cubre la adquisición pedida; el programa debe esperar el resto antes de GO.` });
    }
    const vplus = cfg.vref === "ext+" || cfg.vref === "ext+-";
    const vminus = cfg.vref === "ext+-";
    if (b.vref.kind === "vcfg01") writes.push({ reg: "ADCON1", field: "VCFG0", value: vplus ? 1 : 0 }, { reg: "ADCON1", field: "VCFG1", value: vminus ? 1 : 0 });
    if (b.vref.kind === "vcfg") writes.push({ reg: b.vref.reg, field: chip.field(b.vref.reg, "VCFG") ? "VCFG" : "VCFG0", value: vplus ? 1 : 0 });
    // VCFG de 2 bits (16F737, PIC18): bit 0 = VREF+ en su pata, bit 1 = VREF− en su pata
    if (b.vref.kind === "vcfg2") writes.push({ reg: b.vref.reg, field: "VCFG", value: (vplus ? 1 : 0) | (vminus ? 2 : 0) });
    const claims = channels.map((n) => ({ fn: `AN${n}`, dir: "in", analog: true, label: `canal AN${n}` }));
    if (vplus) claims.push({ fn: "VREF+", dir: "in", analog: true, label: "referencia +" });
    if (vminus) claims.push({ fn: "VREF-", dir: "in", analog: true, label: "referencia −" });
    const irq = chip.interrupts.list.find((i) => i.id === "AD");
    const regs = [...new Set(writes.map((w) => w.reg))].filter((r) => r !== "ADCON0");
    return {
      claims,
      writes,
      init: [...regs, "ADCON0"],
      interrupts: cfg.interrupt && irq ? [{ ...irq, isr: "ADC_ISR" }] : [],
      info: [
        { label: "Reloj de conversión", value: clock.label },
        { label: "TAD", value: calc.formatTime(clock.tad), level: clock.ok ? undefined : "warning" },
        { label: "Tiempo de conversión (~12 TAD)", value: calc.formatTime(clock.tad * 12) },
        { label: "Resolución", value: `${b.bits} bits` },
        ...(acqt ? [{ label: "Adquisición automática (ACQT)", value: `${acqt.tads} TAD = ${calc.formatTime(acqt.tads * clock.tad)}` }] : []),
      ],
      messages,
      data: { channels, vplus, vminus, clock },
    };
  },
  form(chip, cfg, ctx) {
    const b = chip.blocks.adc;
    const clocks = calc.adcClocks(ctx.fosc, b.adcsWidth);
    const vrefs = [opt("vdd", "VDD / VSS")];
    if (b.vref.kind !== "vdd") vrefs.push(opt("ext+", "VREF+ externa / VSS"));
    if (b.vref.kind === "vcfg01" || b.vref.kind === "vcfg2" || b.vref.kind === "pcfg") vrefs.push(opt("ext+-", "VREF+ y VREF− externas"));
    return [
      { key: "channels", label: "Canales", type: "channels", options: b.channels.map((c) => opt(c.n, `AN${c.n} (${c.pin})`)), hint: "También se eligen en el Pin Manager." },
      { key: "clock", label: "Reloj de conversión", type: "select", options: [opt("auto", `Automático (${clocks.recommended.label})`), ...clocks.options.map((o) => opt(o.value, `${o.label} — TAD ${calc.formatTime(o.tad)}${o.ok ? "" : " (muy corto)"}`))] },
      { key: "vref", label: "Referencias", type: "select", options: vrefs },
      ...(b.adfm ? [{ key: "format", label: "Formato del resultado", type: "select", options: [opt("right", "Justificado a la derecha (10 bits)"), opt("left", "Justificado a la izquierda (8 bits en ADRESH)")] }] : []),
      { key: "acquisition", label: "Tiempo de adquisición (µs)", type: "number", min: 2, max: 1000 },
      { key: "interrupt", label: "Habilitar interrupción del ADC", type: "bool" },
    ];
  },
  c(chip, cfg, ctx, r) {
    const b = chip.blocks.adc;
    const go = bitName(chip, "ADCON0", "GO_nDONE", "GO_DONE", "GO", "nDONE");
    const irq = r.interrupts[0];
    const flag = chip.interrupts.list.find((i) => i.id === "AD");
    const names = r.data.channels.map((n) => {
      const pin = b.channels.find((c) => c.n === n).pin;
      const custom = ctx.state.pins?.[pin]?.name;
      return { n, name: custom ? pinIdent(pin, custom) : `channel_AN${n}` };
    });
    // ADC de 8 bits: el resultado está en ADRESH (16F72, 16F818...) o en ADRES (16F707, 16F720...), sin ADRESL
    const result = !chip.has("ADRESL") ? `return ${chip.has("ADRESH") ? "ADRESH" : "ADRES"};` : cfg.format === "left" ? "return (adc_result_t)((ADRESH << 2) + (ADRESL >> 6));" : "return (adc_result_t)((ADRESH << 8) + ADRESL);";
    return {
      "adc.h": header("adc.h", "API del ADC", ctx, `#define ACQ_US_DELAY ${Number(cfg.acquisition) || 5}

typedef uint16_t adc_result_t;

typedef enum
{
${names.length ? names.map((c) => `    ${c.name} = ${c.n}`).join(",\n") : "    channel_AN0 = 0"}
} adc_channel_t;

void ADC_Initialize(void);
void ADC_SelectChannel(adc_channel_t channel);
void ADC_StartConversion(void);
bool ADC_IsConversionDone(void);
adc_result_t ADC_GetConversionResult(void);
adc_result_t ADC_GetConversion(adc_channel_t channel);
${irq ? "void ADC_ISR(void);\nvoid ADC_SetInterruptHandler(void (* InterruptHandler)(void));\nextern void (*ADC_InterruptHandler)(void);\nvoid ADC_DefaultInterruptHandler(void);" : ""}`),
      "adc.c": `${banner("adc.c", "Driver del ADC", ctx)}#include <xc.h>
#include "adc.h"
#include "device_config.h"

${irq ? "void (*ADC_InterruptHandler)(void);\n\n" : ""}void ADC_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
${flag ? `\n    // borra la bandera de interrupción\n    ${flag.flag.reg}bits.${flag.flag.bit} = 0;` : ""}
${irq ? `    ${irq.enable.reg}bits.${irq.enable.bit} = 1;\n    ADC_SetInterruptHandler(ADC_DefaultInterruptHandler);` : ""}
}

void ADC_SelectChannel(adc_channel_t channel)
{
    ADCON0bits.CHS = (uint8_t)channel;
    ADCON0bits.ADON = 1;
}

void ADC_StartConversion(void)
{
    ADCON0bits.${go} = 1;
}

bool ADC_IsConversionDone(void)
{
    return ((bool)(!ADCON0bits.${go}));
}

adc_result_t ADC_GetConversionResult(void)
{
    ${result}
}

adc_result_t ADC_GetConversion(adc_channel_t channel)
{
    ADCON0bits.CHS = (uint8_t)channel;
    ADCON0bits.ADON = 1;

    // tiempo de adquisición: el condensador de muestreo se carga
    __delay_us(ACQ_US_DELAY);

    ADCON0bits.${go} = 1;
    while (ADCON0bits.${go})
    {
    }
    ${result}
}
${irq ? `
void ADC_ISR(void)
{
    ${irq.flag.reg}bits.${irq.flag.bit} = 0;
    if (ADC_InterruptHandler)
    {
        ADC_InterruptHandler();
    }
}

void ADC_SetInterruptHandler(void (* InterruptHandler)(void))
{
    ADC_InterruptHandler = InterruptHandler;
}

void ADC_DefaultInterruptHandler(void)
{
    // el resultado está listo: ADC_GetConversionResult()
}
` : ""}`,
    };
  },
};

module.exports = { ADC, adcsWrites };
