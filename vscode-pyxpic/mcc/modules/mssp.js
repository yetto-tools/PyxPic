"use strict";

// MSSP en I2C maestro (API sencilla de MCC: I2C_Write1ByteRegister, I2C_ReadNBytes...) o en SPI maestro
// (SPI_Initialize, SPI_Exchange8bit...). Las dos usan el mismo hardware: solo una a la vez.

const calc = require("../calc");
const { opt, header, banner, regWrite, bitName } = require("./util");

const MSSP_I2C = {
  id: "I2C",
  title: "MSSP (I2C maestro)",
  group: "MSSP",
  exclusive: "MSSP",
  available: (chip) => !!chip.blocks.mssp?.i2cMaster,
  defaults: () => ({ speed: 100000 }),
  resolve(chip, cfg, ctx) {
    const con = chip.blocks.mssp.con;
    const r = calc.i2c(ctx.fosc, Number(cfg.speed));
    const messages = r.failed ? [{ level: "error", text: `I2C: ${r.failed}` }] : [];
    const writes = [
      { reg: con, field: "SSPM", value: 0b1000 },
      { reg: con, field: "SSPEN", value: 1 },
      { reg: "SSPCON2", value: 0 },
      // control de pendiente: apagado a 100 kHz (SMP = 1), encendido a 400 kHz
      { reg: "SSPSTAT", field: "SMP", value: Number(cfg.speed) <= 100000 ? 1 : 0 },
    ];
    if (!r.failed) writes.push({ reg: "SSPADD", value: r.SSPADD });
    return {
      claims: [{ fn: "SCL", dir: "in", label: "I2C SCL" }, { fn: "SDA", dir: "in", label: "I2C SDA" }],
      writes,
      init: ["SSPSTAT", "SSPADD", "SSPCON2", con],
      info: r.failed ? [] : [{ label: "SSPADD", value: String(r.SSPADD) }, { label: "Velocidad real", value: calc.formatHz(r.actual) }, { label: "Error", value: calc.formatError(r.error) }],
      messages: [...messages, { level: "info", text: "I2C: SCL y SDA necesitan resistencias de pull-up externas (4,7 kΩ típico)." }],
      data: r,
    };
  },
  form() {
    return [
      { key: "speed", label: "Velocidad", type: "select", options: [opt(100000, "100 kHz (estándar)"), opt(400000, "400 kHz (rápido)")] },
    ];
  },
  c(chip, cfg, ctx, r) {
    const con = chip.blocks.mssp.con;
    const rw = bitName(chip, "SSPSTAT", "R_nW", "R_W", "R");
    return {
      "i2c_master.h": header("i2c_master.h", "I2C maestro por sondeo (MSSP)", ctx, `void I2C_Initialize(void);
void I2C_Start(void);
void I2C_RepeatedStart(void);
void I2C_Stop(void);
bool I2C_WriteByte(uint8_t data);
uint8_t I2C_ReadByte(bool ack);
void I2C_Write1ByteRegister(uint8_t address, uint8_t reg, uint8_t data);
uint8_t I2C_Read1ByteRegister(uint8_t address, uint8_t reg);
void I2C_WriteNBytes(uint8_t address, uint8_t *data, uint8_t len);
void I2C_ReadNBytes(uint8_t address, uint8_t *data, uint8_t len);`, ["<xc.h>", "<stdint.h>", "<stdbool.h>"]),
      "i2c_master.c": `${banner("i2c_master.c", `I2C maestro a ${calc.formatHz(Number(cfg.speed))}`, ctx)}#include <xc.h>
#include "i2c_master.h"

void I2C_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
}

// espera a que el MSSP termine (START, STOP, ACK, recepción o transmisión en curso)
static void I2C_Wait(void)
{
    while ((SSPCON2 & 0x1F) || SSPSTATbits.${rw})
    {
    }
}

void I2C_Start(void)
{
    I2C_Wait();
    SSPCON2bits.SEN = 1;
}

void I2C_RepeatedStart(void)
{
    I2C_Wait();
    SSPCON2bits.RSEN = 1;
}

void I2C_Stop(void)
{
    I2C_Wait();
    SSPCON2bits.PEN = 1;
}

bool I2C_WriteByte(uint8_t data)
{
    I2C_Wait();
    SSPBUF = data;
    I2C_Wait();
    // true si el esclavo respondió ACK
    return (bool)(!SSPCON2bits.ACKSTAT);
}

uint8_t I2C_ReadByte(bool ack)
{
    uint8_t data;
    I2C_Wait();
    SSPCON2bits.RCEN = 1;
    I2C_Wait();
    data = SSPBUF;
    I2C_Wait();
    SSPCON2bits.ACKDT = ack ? 0 : 1;
    SSPCON2bits.ACKEN = 1;
    return data;
}

void I2C_Write1ByteRegister(uint8_t address, uint8_t reg, uint8_t data)
{
    I2C_Start();
    I2C_WriteByte((uint8_t)(address << 1));
    I2C_WriteByte(reg);
    I2C_WriteByte(data);
    I2C_Stop();
}

uint8_t I2C_Read1ByteRegister(uint8_t address, uint8_t reg)
{
    uint8_t data;
    I2C_Start();
    I2C_WriteByte((uint8_t)(address << 1));
    I2C_WriteByte(reg);
    I2C_RepeatedStart();
    I2C_WriteByte((uint8_t)((address << 1) | 1));
    data = I2C_ReadByte(false);
    I2C_Stop();
    return data;
}

void I2C_WriteNBytes(uint8_t address, uint8_t *data, uint8_t len)
{
    I2C_Start();
    I2C_WriteByte((uint8_t)(address << 1));
    while (len--)
    {
        I2C_WriteByte(*data++);
    }
    I2C_Stop();
}

void I2C_ReadNBytes(uint8_t address, uint8_t *data, uint8_t len)
{
    I2C_Start();
    I2C_WriteByte((uint8_t)((address << 1) | 1));
    while (len--)
    {
        *data++ = I2C_ReadByte(len != 0);
    }
    I2C_Stop();
}
`,
    };
  },
};

const MSSP_SPI = {
  id: "SPI",
  title: "MSSP (SPI maestro)",
  group: "MSSP",
  exclusive: "MSSP",
  available: (chip) => !!chip.blocks.mssp,
  defaults: () => ({ clock: 1, mode: 0, sample: "middle" }),
  resolve(chip, cfg, ctx) {
    const con = chip.blocks.mssp.con;
    const clocks = calc.spiClocks(ctx.fosc);
    const clock = clocks.find((c) => c.SSPM === Number(cfg.clock)) || clocks[1];
    const mode = Number(cfg.mode) || 0;
    // modo SPI: CKP = polaridad del reloj (bit 1 del modo), CKE = 1 si el dato cambia del activo al reposo (modos 0 y 2)
    const ckp = mode >> 1;
    const cke = mode & 1 ? 0 : 1;
    const writes = [
      { reg: con, field: "SSPM", value: clock.SSPM },
      { reg: con, field: "CKP", value: ckp },
      { reg: con, field: "SSPEN", value: 1 },
      { reg: "SSPSTAT", field: "CKE", value: cke },
      { reg: "SSPSTAT", field: "SMP", value: cfg.sample === "end" ? 1 : 0 },
    ];
    const messages = clock.SSPM === 3 && !ctx.results.TMR2 ? [{ level: "error", text: "SPI: el reloj TMR2/2 necesita TMR2 agregado." }] : [];
    return {
      claims: [{ fn: "SCK", dir: "out", label: "SPI SCK" }, { fn: "SDO", dir: "out", label: "SPI SDO" }, { fn: "SDI", dir: "in", label: "SPI SDI" }],
      writes,
      init: ["SSPSTAT", con],
      info: [{ label: "Reloj SPI", value: clock.hz ? calc.formatHz(clock.hz) : "TMR2/2" }, { label: "Modo", value: `${mode} (CKP=${ckp}, CKE=${cke})` }],
      messages,
      data: { clock },
    };
  },
  form(chip, cfg, ctx) {
    return [
      { key: "clock", label: "Reloj", type: "select", options: calc.spiClocks(ctx.fosc).map((c) => opt(c.SSPM, `${c.label}${c.hz ? ` (${calc.formatHz(c.hz)})` : ""}`)) },
      { key: "mode", label: "Modo SPI", type: "select", options: [0, 1, 2, 3].map((m) => opt(m, `Modo ${m}`)) },
      { key: "sample", label: "Muestreo de la entrada", type: "select", options: [opt("middle", "A mitad del bit"), opt("end", "Al final del bit")] },
      { section: "SS (selección de esclavo) se maneja como GPIO: agrega una pata de salida en el Pin Manager." },
    ];
  },
  c(chip, cfg, ctx, r) {
    const con = chip.blocks.mssp.con;
    return {
      "spi.h": header("spi.h", "SPI maestro (MSSP)", ctx, `void SPI_Initialize(void);
uint8_t SPI_Exchange8bit(uint8_t data);
uint8_t SPI_Exchange8bitBuffer(uint8_t *dataIn, uint8_t bufLen, uint8_t *dataOut);
bool SPI_IsBufferFull(void);
bool SPI_HasWriteCollisionOccured(void);
void SPI_ClearWriteCollisionStatus(void);`),
      "spi.c": `${banner("spi.c", "SPI maestro", ctx)}#include <xc.h>
#include "spi.h"

void SPI_Initialize(void)
{
${r.init.map((reg) => regWrite(ctx, reg)).join("\n")}
}

uint8_t SPI_Exchange8bit(uint8_t data)
{
    // borra una colisión anterior
    ${con}bits.WCOL = 0;
    SSPBUF = data;
    while (SSPSTATbits.BF == 0)
    {
    }
    return SSPBUF;
}

uint8_t SPI_Exchange8bitBuffer(uint8_t *dataIn, uint8_t bufLen, uint8_t *dataOut)
{
    uint8_t bytesWritten = 0;
    while (bytesWritten < bufLen)
    {
        uint8_t received = SPI_Exchange8bit(dataIn ? dataIn[bytesWritten] : 0xFF);
        if (dataOut)
        {
            dataOut[bytesWritten] = received;
        }
        bytesWritten++;
    }
    return bytesWritten;
}

bool SPI_IsBufferFull(void)
{
    return SSPSTATbits.BF;
}

bool SPI_HasWriteCollisionOccured(void)
{
    return ${con}bits.WCOL;
}

void SPI_ClearWriteCollisionStatus(void)
{
    ${con}bits.WCOL = 0;
}
`,
    };
  },
};

module.exports = { MSSP_I2C, MSSP_SPI };
