"use strict";

// Capa 1: el .pdsc de un Device Family Pack (Microchip.PIC16Fxxx_DFP.pdsc). De cada PIC trae los enlaces oficiales
// (datasheet, erratas, página del producto, manuales de referencia de la familia por periférico) y sus características
// (`ADC` con canales y bits, comparadores...). El EDC no tiene nada de esto.

const fs = require("node:fs");
const path = require("node:path");

/** El .pdsc de un DFP extraído, o `undefined`. */
function pdscFile(dfp) {
  try {
    const name = fs.readdirSync(dfp).find((f) => /\.pdsc$/i.test(f));
    return name && path.join(dfp, name);
  } catch {
    return undefined;
  }
}

const cache = new Map();

/** Lo que el .pdsc dice de un PIC: `{ datasheet, errata, product, manuals, features }`, o `undefined`. */
function pdscInfo(dfp, device) {
  const file = pdscFile(dfp);
  if (!file) return undefined;
  if (!cache.has(file)) cache.set(file, fs.readFileSync(file, "utf8"));
  return parseDevice(cache.get(file), device);
}

function parseDevice(text, device) {
  const start = text.indexOf(`Dname="${device}"`);
  if (start < 0) return undefined;
  const block = text.slice(start, text.indexOf("</device>", start));
  const books = [...block.matchAll(/<book\s+name="([^"]+)"\s+title="([^"]+)"/g)].map((m) => ({
    url: m[1],
    title: m[2].replace(/&amp;/g, "&").replace(/\((R|TM)\)/g, "").replace(/\s+/g, " ").trim(),
  }));
  const features = [...block.matchAll(/<feature\s+type="(\w+)"([^>]*)\/>/g)].map((m) => ({
    type: m[1],
    ...Object.fromEntries([...m[2].matchAll(/(\w+)="([^"]*)"/g)].map((a) => [a[1], a[2]])),
  }));
  return {
    datasheet: books.find((b) => /data ?sheet/i.test(b.title) && !/errata|migration/i.test(b.title)),
    errata: books.filter((b) => /errata/i.test(b.title)),
    product: books.find((b) => /device page/i.test(b.title)),
    manuals: books.filter((b) => /Mid-Range|I\/O Ports|A\/D Converter|Voltage Reference/i.test(b.title)),
    features,
  };
}

/** El manual de referencia de la familia para un módulo del configurador (el "?" de MCC). */
const MANUAL_FOR = {
  SYSTEM: /^Oscillator/i,
  PINS: /^I\/O Ports/i,
  INTERRUPT: /^Interrupts/i,
  TMR0: /^Timer0/i,
  TMR1: /^Timer1/i,
  TMR2: /^Timer2/i,
  ADC: /^10-bit A\/D|A\/D Converter/i,
  EUSART: /USART/i,
  I2C: /Synchronous Serial Port \(SSP\)|MSSP/i,
  SPI: /Synchronous Serial Port \(SSP\)|MSSP/i,
  CMP: /^Comparator/i,
  VREF: /^Voltage Reference/i,
  MEMORY: /^Data EEPROM/i,
  EXT_INT: /^Interrupts/i,
};

function manualFor(docs, id) {
  if (id === "ADC") {
    // el manual del ADC según su resolución (la característica ADC del .pdsc: m = bits)
    const bits = docs?.features.find((f) => f.type === "ADC")?.m;
    const exact = docs?.manuals.find((m) => new RegExp(`^${bits}-bit A/D`, "i").test(m.title));
    if (exact) return exact;
  }
  const re = MANUAL_FOR[id] || (/^(PWM|CCP)\d$/.test(id) ? /Compare\/Capture\/PWM/i : undefined);
  return re && docs?.manuals.find((m) => re.test(m.title));
}

module.exports = { pdscFile, pdscInfo, parseDevice, manualFor };
