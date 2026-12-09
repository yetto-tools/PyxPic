"use strict";

// Capa 2 del Code Configurator: los cálculos (puros, sin estado) que la interfaz muestra en vivo y los generadores usan:
// periodos de los timers, baudios con su error, PWM, reloj del ADC e I2C. Cada función devuelve el valor de registro y lo
// que realmente se obtiene, para mostrar el error como hace MCC. Fórmulas de los datasheets de gama media (DS39582, DS41291).

/** Ciclo de instrucción en segundos (Fosc/4). */
const tcy = (fosc) => 4 / fosc;

const rel = (actual, target) => (target ? (actual - target) / target : 0);

/** Prescalers de Timer0: 1 (PSA=1, sin prescaler) o 2..256 (PSA=0, PS = log2(p) - 1). */
const TMR0_PRESCALERS = [1, 2, 4, 8, 16, 32, 64, 128, 256];

function tmr0Bits(prescaler) {
  return prescaler === 1 ? { PSA: 1, PS: 0 } : { PSA: 0, PS: Math.log2(prescaler) - 1 };
}

/**
 * Timer0 de 8 bits: `period` en segundos. Con `prescaler: "auto"` elige el menor que alcanza el periodo.
 * Devuelve `{ prescaler, PSA, PS, count, reload, actual, error }` o `{ error: "texto" }` si no se puede.
 */
function tmr0(fosc, { period, prescaler = "auto", clockHz, bits = 8 }) {
  const tick = clockHz ? 1 / clockHz : tcy(fosc);
  const options = prescaler === "auto" ? TMR0_PRESCALERS : [Number(prescaler)];
  // 8 bits (gama media, o T08BIT = 1 en PIC18) o 16 bits (PIC18 con T08BIT = 0)
  const top = 2 ** bits;
  for (const p of options) {
    const count = Math.round(period / (tick * p));
    if (count >= 1 && count <= top) {
      const actual = count * tick * p;
      return { prescaler: p, ...tmr0Bits(p), count, reload: top - count, actual, error: rel(actual, period), bits };
    }
  }
  const max = top * tick * options.at(-1);
  return { failed: `el periodo máximo con ese reloj es ${formatTime(max)}`, max };
}

/** Timer1 de 16 bits: prescaler 1, 2, 4 u 8 (T1CKPS). */
function tmr1(fosc, { period, prescaler = "auto", clockHz }) {
  const tick = clockHz ? 1 / clockHz : tcy(fosc);
  const options = prescaler === "auto" ? [1, 2, 4, 8] : [Number(prescaler)];
  for (const p of options) {
    const count = Math.round(period / (tick * p));
    if (count >= 1 && count <= 65536) {
      const actual = count * tick * p;
      return { prescaler: p, T1CKPS: Math.log2(p), count, reload: 65536 - count, actual, error: rel(actual, period) };
    }
  }
  const max = 65536 * tick * options.at(-1);
  return { failed: `el periodo máximo con ese reloj es ${formatTime(max)}`, max };
}

const TMR2_PRESCALERS = [1, 4, 16];

/** Timer2: periodo = (PR2 + 1) · 4/Fosc · pre · post. Busca la combinación de menor error (pre/post fijos si se dan). */
function tmr2(fosc, { period, prescaler = "auto", postscaler = "auto" }) {
  const pres = prescaler === "auto" ? TMR2_PRESCALERS : [Number(prescaler)];
  const posts = postscaler === "auto" ? Array.from({ length: 16 }, (_, i) => i + 1) : [Number(postscaler)];
  let best;
  // el postscaler por fuera: a igual error gana el menor, así el periodo de TMR2 (el del PWM) es el pedido
  for (const post of posts) {
    for (const pre of pres) {
      const pr2 = Math.round(period / (tcy(fosc) * pre * post)) - 1;
      if (pr2 < 0 || pr2 > 255) continue;
      const actual = (pr2 + 1) * tcy(fosc) * pre * post;
      const error = rel(actual, period);
      if (!best || Math.abs(error) < Math.abs(best.error) - 1e-12) best = { prescaler: pre, postscaler: post, T2CKPS: TMR2_PRESCALERS.indexOf(pre), TOUTPS: post - 1, PR2: pr2, actual, error };
    }
  }
  if (best) return best;
  const max = 256 * tcy(fosc) * pres.at(-1) * posts.at(-1);
  return { failed: `el periodo máximo con ese reloj es ${formatTime(max)}`, max };
}

/**
 * Baudios del USART/EUSART: prueba BRGH = 0/1 y, si hay BRG16, los modos de 16 bits; queda el de menor error.
 * Devuelve `{ BRGH, BRG16, SPBRG, SPBRGH, actual, error }`.
 */
function baud(fosc, target, { brg16 = false } = {}) {
  const modes = [
    { BRGH: 0, BRG16: 0, div: 64, max: 255 },
    { BRGH: 1, BRG16: 0, div: 16, max: 255 },
    ...(brg16 ? [{ BRGH: 0, BRG16: 1, div: 16, max: 65535 }, { BRGH: 1, BRG16: 1, div: 4, max: 65535 }] : []),
  ];
  let best;
  for (const m of modes) {
    const n = Math.round(fosc / (m.div * target)) - 1;
    if (n < 0 || n > m.max) continue;
    const actual = fosc / (m.div * (n + 1));
    const error = rel(actual, target);
    if (!best || Math.abs(error) < Math.abs(best.error) - 1e-12) best = { BRGH: m.BRGH, BRG16: m.BRG16, SPBRG: n & 0xff, SPBRGH: n >> 8, n, actual, error };
  }
  return best || { failed: `no se alcanza ${target} baudios con Fosc = ${formatHz(fosc)}` };
}

/**
 * PWM de un CCP sobre Timer2: elige el prescaler que da más resolución con PR2 <= 255.
 * `duty` en % (0-100). Devuelve `{ prescaler, T2CKPS, PR2, actual, error, resolution, dutyValue, dutyMax }`.
 */
function pwm(fosc, { frequency, duty = 50, prescaler = "auto" }) {
  const pres = prescaler === "auto" ? TMR2_PRESCALERS : [Number(prescaler)];
  for (const pre of pres) {
    const pr2 = Math.round(fosc / (4 * pre * frequency)) - 1;
    if (pr2 < 0 || pr2 > 255) continue;
    const actual = fosc / (4 * pre * (pr2 + 1));
    const dutyMax = 4 * (pr2 + 1);
    const dutyValue = Math.min(1023, Math.round((Math.max(0, Math.min(100, duty)) / 100) * dutyMax));
    return { prescaler: pre, T2CKPS: TMR2_PRESCALERS.indexOf(pre), PR2: pr2, actual, error: rel(actual, frequency), resolution: Math.log2(dutyMax), dutyValue, dutyMax };
  }
  const min = fosc / (4 * pres.at(-1) * 256);
  return { failed: `la frecuencia mínima con ese reloj es ${formatHz(min)}`, min };
}

/**
 * Las opciones de reloj del ADC según el ancho total de ADCS (2 o 3 bits): los 2 bits bajos dan Fosc/2, /8, /32 o FRC
 * y el tercero duplica el divisor (/4, /16, /64). `tadMin` en segundos (1,6 µs en gama media).
 */
function adcClocks(fosc, width, tadMin = 1.6e-6) {
  const list = [];
  for (let value = 0; value < 1 << width; value++) {
    const low = value & 3;
    if (low === 3) {
      if (value === 3) list.push({ value, label: "FRC (oscilador RC interno del ADC)", frc: true, tad: 4e-6, ok: true });
      continue;
    }
    const div = [2, 8, 32][low] * (value & 4 ? 2 : 1);
    const tad = div / fosc;
    list.push({ value, label: `Fosc/${div}`, div, tad, ok: tad >= tadMin });
  }
  list.sort((a, b) => (a.frc ? 1e9 : a.div) - (b.frc ? 1e9 : b.div));
  const recommended = list.find((o) => o.ok && !o.frc) || list.find((o) => o.frc);
  return { options: list, recommended };
}

/** I2C maestro: SSPADD = Fosc / (4 · velocidad) - 1. */
function i2c(fosc, speed) {
  const sspadd = Math.round(fosc / (4 * speed)) - 1;
  if (sspadd < 1 || sspadd > 255) return { failed: `no se alcanzan ${formatHz(speed)} con Fosc = ${formatHz(fosc)}` };
  const actual = fosc / (4 * (sspadd + 1));
  return { SSPADD: sspadd, actual, error: rel(actual, speed) };
}

/** Reloj SPI maestro: SSPM 0000 Fosc/4, 0001 Fosc/16, 0010 Fosc/64, 0011 TMR2/2. */
function spiClocks(fosc) {
  return [
    { SSPM: 0, label: "Fosc/4", hz: fosc / 4 },
    { SSPM: 1, label: "Fosc/16", hz: fosc / 16 },
    { SSPM: 2, label: "Fosc/64", hz: fosc / 64 },
    { SSPM: 3, label: "TMR2/2", hz: undefined },
  ];
}

function formatHz(hz) {
  if (hz === undefined || !Number.isFinite(hz)) return "—";
  if (hz >= 1e6) return `${+(hz / 1e6).toPrecision(6)} MHz`;
  if (hz >= 1e3) return `${+(hz / 1e3).toPrecision(6)} kHz`;
  return `${+hz.toPrecision(6)} Hz`;
}

function formatTime(s) {
  if (s === undefined || !Number.isFinite(s)) return "—";
  if (s >= 1) return `${+s.toPrecision(6)} s`;
  if (s >= 1e-3) return `${+(s * 1e3).toPrecision(6)} ms`;
  if (s >= 1e-6) return `${+(s * 1e6).toPrecision(6)} µs`;
  return `${+(s * 1e9).toPrecision(6)} ns`;
}

const formatError = (e) => `${e >= 0 ? "+" : ""}${(e * 100).toFixed(2)} %`;

/** "1ms", "250 us", "2.5 s", "1000" (segundos) -> segundos. */
function parseTime(text) {
  const m = /^\s*([\d.]+)\s*(s|ms|us|µs|ns)?\s*$/i.exec(String(text));
  if (!m) return undefined;
  const unit = { s: 1, ms: 1e-3, us: 1e-6, "µs": 1e-6, ns: 1e-9 }[(m[2] || "s").toLowerCase()];
  return Number(m[1]) * unit;
}

/** "20MHz", "32.768 kHz", "9600" -> Hz. */
function parseHz(text) {
  const m = /^\s*([\d.]+)\s*(hz|khz|mhz)?\s*$/i.exec(String(text));
  if (!m) return undefined;
  return Number(m[1]) * { hz: 1, khz: 1e3, mhz: 1e6 }[(m[2] || "hz").toLowerCase()];
}

module.exports = { tcy, tmr0, tmr1, tmr2, baud, pwm, adcClocks, i2c, spiClocks, TMR0_PRESCALERS, TMR2_PRESCALERS, formatHz, formatTime, formatError, parseTime, parseHz };
