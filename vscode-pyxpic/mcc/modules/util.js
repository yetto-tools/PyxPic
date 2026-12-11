"use strict";

// Ayudantes de los módulos del Code Configurator: formato de valores y nombres de bits tal como los usa el encabezado
// del dispositivo (que XC8 y PyxPic generan del mismo EDC).

const hex = (value, width = 8) => `0x${(value >>> 0).toString(16).toUpperCase().padStart(Math.ceil(width / 4), "0")}`;
const bin = (value, width = 8) => `0b${(value >>> 0).toString(2).padStart(width, "0")}`;

/** El primer nombre de campo que tiene el registro (en el modo principal o como alias): `GO_nDONE`, `GO_DONE`, `GO`... */
function bitName(chip, reg, ...names) {
  return names.find((n) => chip.field(reg, n));
}

/** Una opción de un `<select>` del formulario. */
const opt = (value, label = String(value)) => ({ value, label });

/** El identificador C de una pata: el nombre propio que le dio el usuario o `IO_RA0`. */
function pinIdent(pinName, custom) {
  const clean = String(custom || "").trim().replace(/[^A-Za-z0-9_]/g, "_");
  return clean && /^[A-Za-z_]/.test(clean) ? clean : `IO_${pinName}`;
}

/** Bloque de comentario de cabecera de un archivo generado (como los de MCC). */
function banner(file, summary, ctx) {
  return [
    // PyxPic lee el PIC de esta línea en cada archivo; XC8 la ignora (usa -mcpu)
    `// PIC: ${ctx.chip.device.replace(/^PIC/, "")}`,
    "/**",
    `  ${file}`,
    "",
    `  @Summary  ${summary}`,
    `  Generado por PyxPic Code Configurator para ${ctx.chip.device}. No edites este archivo: vuelve a generarlo desde el configurador.`,
    "*/",
    "",
  ].join("\n");
}

const guard = (file) => file.toUpperCase().replace(/[^A-Z0-9]/g, "_");

/** Un encabezado .h con guarda de inclusión. */
function header(file, summary, ctx, body, includes = ["<xc.h>", "<stdint.h>", "<stdbool.h>"]) {
  return `${banner(file, summary, ctx)}#ifndef ${guard(file)}\n#define ${guard(file)}\n\n${includes.map((i) => `#include ${i}`).join("\n")}\n\n${body.trim()}\n\n#endif // ${guard(file)}\n`;
}

/** La asignación de un registro con el valor ya combinado y un comentario con cada campo. */
function regWrite(ctx, reg) {
  const r = ctx.registers[reg];
  if (!r) return `    // ${reg}: no existe en ${ctx.chip.device}`;
  const fields = Object.entries(r.fieldValues || {}).map(([f, v]) => `${f} ${v}`).join("; ");
  const symbol = ctx.chip.reg(reg)?.control && reg === "TRISIO" ? "TRISGPIO" : reg;
  return `    // ${fields || "valor completo"}\n    ${symbol} = ${hex(r.value, r.width)};`;
}

module.exports = { hex, bin, bitName, opt, pinIdent, banner, header, regWrite, guard };
