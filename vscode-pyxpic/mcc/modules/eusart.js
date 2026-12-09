"use strict";

// EUSART/USART asíncrono con la API de MCC Classic: EUSART_Initialize, EUSART_Read, EUSART_Write, EUSART_is_tx_ready...
// Por sondeo o por interrupción con buffers circulares; `putch`/`getch` para que printf y scanf usen el puerto serie.

const calc = require("../calc");
const { opt, header, banner, regWrite } = require("./util");

/**
 * Los nombres de la EUSART: TXSTA/RCSTA/TXREG/RCREG y BAUDCTL en gama media; BAUDCON en PIC18; TXSTA1/RCSTA1/TXREG1...
 * y las patas TX1/RX1 donde hay dos EUSART (en ese caso se usa la 1).
 */
function unit(chip) {
  const u = chip.blocks.uarts?.[0] || { n: "1", txsta: "TXSTA", rcsta: "RCSTA", spbrg: "SPBRG", spbrgh: "SPBRGH", baud: "BAUDCTL" };
  const suffix = u.txsta.replace(/^TXSTA/, "");
  const first = (...names) => names.find((x) => chip.has(x)) || names[0];
  return {
    ...u,
    txreg: first(`TXREG${suffix}`, "TXREG"),
    rcreg: first(`RCREG${suffix}`, "RCREG"),
    tx: ["TX", "TX1", "CK"].find((f) => chip.pinFor(f)) || "TX",
    rx: ["RX", "RX1", "DT"].find((f) => chip.pinFor(f)) || "RX",
    txIrq: ["TX", "TX1"].find((id) => chip.interrupts.list.some((i) => i.id === id)) || "TX",
    rcIrq: ["RC", "RC1"].find((id) => chip.interrupts.list.some((i) => i.id === id)) || "RC",
  };
}

const EUSART = {
  id: "EUSART",
  title: "EUSART",
  group: "EUSART",
  available: (chip) => !!chip.blocks.uart,
  defaults: () => ({ baud: 9600, tx: true, rx: true, interrupt: false, stdio: true, bufferSize: 8 }),
  resolve(chip, cfg, ctx) {
    const b = chip.blocks.uart;
    const u = unit(chip);
    const r = calc.baud(ctx.fosc, Number(cfg.baud), { brg16: b.brg16 });
    const messages = [];
    if (r.failed) messages.push({ level: "error", text: `EUSART: ${r.failed}` });
    else if (Math.abs(r.error) > 0.02) messages.push({ level: "warning", text: `EUSART: error de baudios ${calc.formatError(r.error)}; por encima de ±2 % la comunicación puede fallar. Cambia el reloj o los baudios.` });
    const writes = [
      { reg: u.txsta, field: "SYNC", value: 0 },
      { reg: u.txsta, field: "TXEN", value: cfg.tx ? 1 : 0 },
      { reg: u.rcsta, field: "SPEN", value: 1 },
      { reg: u.rcsta, field: "CREN", value: cfg.rx ? 1 : 0 },
    ];
    if (!r.failed) {
      writes.push({ reg: u.txsta, field: "BRGH", value: r.BRGH }, { reg: u.spbrg, value: r.SPBRG });
      if (b.brg16) writes.push({ reg: u.baud, field: "BRG16", value: r.BRG16 }, { reg: u.spbrgh, value: r.SPBRGH });
    }
    // TRIS de TX y RX a 1: el USART toma las patas (en los 16F87xA y 16F62x el datasheet lo exige)
    const claims = [];
    if (cfg.tx) claims.push({ fn: u.tx, dir: "in", label: "TX (salida del EUSART)", shows: "out" });
    if (cfg.rx) claims.push({ fn: u.rx, dir: "in", label: "RX" });
    const tx = chip.interrupts.list.find((i) => i.id === u.txIrq);
    const rc = chip.interrupts.list.find((i) => i.id === u.rcIrq);
    const interrupts = cfg.interrupt ? [...(cfg.tx && tx ? [{ ...tx, isr: "EUSART_Transmit_ISR", guard: true }] : []), ...(cfg.rx && rc ? [{ ...rc, isr: "EUSART_Receive_ISR" }] : [])] : [];
    return {
      claims,
      writes,
      init: [...(b.brg16 ? [u.baud] : []), u.rcsta, u.txsta, u.spbrg, ...(b.brg16 ? [u.spbrgh] : [])],
      interrupts,
      info: r.failed ? [] : [
        { label: "Modo", value: `BRGH=${r.BRGH}${b.brg16 ? `, BRG16=${r.BRG16}` : ""}` },
        { label: b.brg16 && r.BRG16 ? "SPBRGH:SPBRG" : "SPBRG", value: String(r.n) },
        { label: "Baudios reales", value: r.actual.toFixed(1) },
        { label: "Error", value: calc.formatError(r.error), level: Math.abs(r.error) > 0.02 ? "warning" : undefined },
      ],
      messages,
      data: r,
    };
  },
  form(chip) {
    const u = unit(chip);
    return [
      { key: "baud", label: "Baudios", type: "select", editable: true, options: [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200].map((b) => opt(b, String(b))) },
      { key: "tx", label: "Habilitar transmisión (TX)", type: "bool" },
      { key: "rx", label: "Habilitar recepción (RX)", type: "bool" },
      { key: "interrupt", label: "Por interrupción (con buffers)", type: "bool" },
      { key: "bufferSize", label: "Tamaño de los buffers", type: "select", show: (cfg) => cfg.interrupt, options: [4, 8, 16, 32].map((n) => opt(n, String(n))) },
      { key: "stdio", label: "Redirigir STDIO (printf/getch) al puerto serie", type: "bool" },
      { section: `${chip.blocks.uart.kind}: TX en ${chip.pinFor(u.tx)?.name}, RX en ${chip.pinFor(u.rx)?.name}` },
    ];
  },
  c(chip, cfg, ctx, r) {
    const u = unit(chip);
    const tx = chip.interrupts.list.find((i) => i.id === u.txIrq);
    const rc = chip.interrupts.list.find((i) => i.id === u.rcIrq);
    const irq = cfg.interrupt;
    const n = Number(cfg.bufferSize) || 8;
    const init = r.init.map((reg) => regWrite(ctx, reg)).join("\n");
    const poll = `
bool EUSART_is_tx_ready(void)
{
    return (bool)(${tx.flag.reg}bits.${tx.flag.bit} && ${u.txsta}bits.TXEN);
}

bool EUSART_is_rx_ready(void)
{
    return (bool)(${rc.flag.reg}bits.${rc.flag.bit});
}

bool EUSART_is_tx_done(void)
{
    return ${u.txsta}bits.TRMT;
}

uint8_t EUSART_Read(void)
{
    while (!${rc.flag.reg}bits.${rc.flag.bit})
    {
    }
    // se lee el byte antes de atender el desbordamiento: reiniciar el receptor vacía el FIFO y devolvería un byte que no llegó
    uint8_t received = ${u.rcreg};
    if (${u.rcsta}bits.OERR)
    {
        // desbordamiento: se reinicia el receptor
        ${u.rcsta}bits.CREN = 0;
        ${u.rcsta}bits.CREN = 1;
    }
    return received;
}

void EUSART_Write(uint8_t txData)
{
    while (!${tx.flag.reg}bits.${tx.flag.bit})
    {
    }
    ${u.txreg} = txData;
}
`;
    const buffered = `
#define EUSART_TX_BUFFER_SIZE ${n}
#define EUSART_RX_BUFFER_SIZE ${n}

static volatile uint8_t eusartTxHead = 0;
static volatile uint8_t eusartTxTail = 0;
static volatile uint8_t eusartTxBuffer[EUSART_TX_BUFFER_SIZE];
volatile uint8_t eusartTxBufferRemaining;

static volatile uint8_t eusartRxHead = 0;
static volatile uint8_t eusartRxTail = 0;
static volatile uint8_t eusartRxBuffer[EUSART_RX_BUFFER_SIZE];
volatile uint8_t eusartRxCount;

bool EUSART_is_tx_ready(void)
{
    return (eusartTxBufferRemaining ? true : false);
}

bool EUSART_is_rx_ready(void)
{
    return (eusartRxCount ? true : false);
}

bool EUSART_is_tx_done(void)
{
    return ${u.txsta}bits.TRMT;
}

uint8_t EUSART_Read(void)
{
    uint8_t readValue;
    while (0 == eusartRxCount)
    {
    }
    readValue = eusartRxBuffer[eusartRxTail++];
    if (sizeof(eusartRxBuffer) <= eusartRxTail)
    {
        eusartRxTail = 0;
    }
    ${rc.enable.reg}bits.${rc.enable.bit} = 0;
    eusartRxCount--;
    ${rc.enable.reg}bits.${rc.enable.bit} = 1;
    return readValue;
}

void EUSART_Write(uint8_t txData)
{
    while (0 == eusartTxBufferRemaining)
    {
    }
    if (0 == ${tx.enable.reg}bits.${tx.enable.bit})
    {
        ${u.txreg} = txData;
    }
    else
    {
        ${tx.enable.reg}bits.${tx.enable.bit} = 0;
        eusartTxBuffer[eusartTxHead++] = txData;
        if (sizeof(eusartTxBuffer) <= eusartTxHead)
        {
            eusartTxHead = 0;
        }
        eusartTxBufferRemaining--;
    }
    ${tx.enable.reg}bits.${tx.enable.bit} = 1;
}

void EUSART_Transmit_ISR(void)
{
    if (sizeof(eusartTxBuffer) > eusartTxBufferRemaining)
    {
        ${u.txreg} = eusartTxBuffer[eusartTxTail++];
        if (sizeof(eusartTxBuffer) <= eusartTxTail)
        {
            eusartTxTail = 0;
        }
        eusartTxBufferRemaining++;
    }
    else
    {
        ${tx.enable.reg}bits.${tx.enable.bit} = 0;
    }
}

void EUSART_Receive_ISR(void)
{
    uint8_t received = ${u.rcreg};
    if (${u.rcsta}bits.OERR)
    {
        ${u.rcsta}bits.CREN = 0;
        ${u.rcsta}bits.CREN = 1;
    }
    // con el buffer lleno se descarta el byte nuevo: si no, se pisarían bytes sin leer y eusartRxCount pasaría del tamaño del buffer
    if (eusartRxCount >= sizeof(eusartRxBuffer))
    {
        return;
    }
    eusartRxBuffer[eusartRxHead++] = received;
    if (sizeof(eusartRxBuffer) <= eusartRxHead)
    {
        eusartRxHead = 0;
    }
    eusartRxCount++;
}
`;
    return {
      "eusart.h": header("eusart.h", `API del ${chip.blocks.uart.kind}`, ctx, `#define EUSART_DataReady  (EUSART_is_rx_ready())

void EUSART_Initialize(void);
bool EUSART_is_tx_ready(void);
bool EUSART_is_rx_ready(void);
bool EUSART_is_tx_done(void);
uint8_t EUSART_Read(void);
void EUSART_Write(uint8_t txData);
${irq ? "void EUSART_Transmit_ISR(void);\nvoid EUSART_Receive_ISR(void);" : ""}
${cfg.stdio ? "void putch(char txData);\nint getch(void);" : ""}`),
      "eusart.c": `${banner("eusart.c", `Driver del ${chip.blocks.uart.kind}: ${cfg.baud} baudios, 8N1`, ctx)}#include <xc.h>
#include "eusart.h"
${irq ? buffered : ""}
void EUSART_Initialize(void)
{
${irq ? `    // deshabilita las interrupciones antes de cambiar los estados\n    ${rc.enable.reg}bits.${rc.enable.bit} = 0;\n    ${tx.enable.reg}bits.${tx.enable.bit} = 0;\n\n` : ""}${init}
${irq ? `
    eusartTxHead = 0;
    eusartTxTail = 0;
    eusartTxBufferRemaining = sizeof(eusartTxBuffer);
    eusartRxHead = 0;
    eusartRxTail = 0;
    eusartRxCount = 0;

    // habilita la interrupción de recepción
    ${rc.enable.reg}bits.${rc.enable.bit} = ${cfg.rx ? 1 : 0};` : ""}
}
${irq ? "" : poll}${cfg.stdio ? `
void putch(char txData)
{
    EUSART_Write((uint8_t)txData);
}

int getch(void)
{
    return (int)EUSART_Read();
}
` : ""}`,
    };
  },
};

module.exports = { EUSART };
