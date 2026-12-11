"use strict";

// Capa 3: ensamblador PIC-AS. El bloque del configurador lleva los fusibles (CONFIG) y la subrutina `mcc_initialize`
// con las mismas escrituras de registro que SYSTEM_Initialize() en C; el programa la llama con `call mcc_initialize`.
// Va después de `#include <xc.inc>`; los CONFIG que el programa ya tenía se comentan.

const { BEGIN, END } = require("./sdk");
const { hex } = require("../modules/util");
const S = require("../state");

const codeAlignment = (chip) => chip.arch === "pic18" ? "reloc=2" : "delta=2";

function block(chip, state, resolved) {
  const words = S.SYSTEM.configWords(chip, state.system);
  const pic18 = chip.arch === "pic18";
  const banked = pic18 ? ", b" : "";
  const codeClass = chip.arch === "baseline" ? "ENTRY" : "CODE";
  const lines = [`; ${BEGIN} (no edites hasta la marca de fin: se regenera)`];
  for (const { settings } of words) {
    const values = settings.map(({ field, value }) => `${field} = ${value}`);
    if (pic18) lines.push(...values.map((setting) => `CONFIG "${setting}"`));
    else if (values.length) lines.push(`CONFIG ${values.join(", ")}`);
  }
  lines.push("", `PSECT mcc_code, class=${codeClass}, ${codeAlignment(chip)}`, "GLOBAL mcc_initialize", "; SYSTEM_Initialize(): oscilador, patas y periféricos", "mcc_initialize:");
  const order = ["SYSTEM", "PINS", ...Object.keys(resolved.results).filter((id) => id !== "SYSTEM" && id !== "PINS")];
  const done = new Set();
  for (const id of order) {
    for (const reg of resolved.results[id]?.init || []) {
      const r = resolved.registers[reg];
      // un registro compartido (OPTION_REG: pull-ups y TMR0) ya tiene el valor combinado: se escribe una vez
      if (!r || done.has(reg)) continue;
      done.add(reg);
      const fields = Object.entries(r.fieldValues).map(([f, v]) => `${f}=${v}`).join(" ");
      const load = `    movlw   ${hex(r.value, 8)}          ; ${id}${fields ? `: ${fields}` : ""}`;
      if (chip.reg(reg)?.control) {
        lines.push(load, `    tris    ${r.address}`);
      } else lines.push(`    BANKSEL ${reg}`, load, `    movwf   BANKMASK(${reg})${banked}`);
    }
  }
  const enables = [];
  for (const i of resolved.interrupts) {
    enables.push([i.enable.reg, i.enable.bit]);
    if (i.peripheral) enables.push(["INTCON", "PEIE"]);
  }
  for (const [reg, bit] of [...new Map(enables.map((e) => [e.join("."), e])).values()]) {
    const f = chip.field(reg, bit);
    if (f) lines.push(`    BANKSEL ${reg}`, `    bsf     BANKMASK(${reg}), ${f.pos}${banked}   ; ${bit}`);
  }
  const bank0 = chip.blocks.gpio.ports[0]?.port || "STATUS";
  lines.push(`    BANKSEL ${bank0}                ; vuelve al banco 0`, chip.arch === "baseline" ? "    retlw   0" : "    return", `; ${END}`);
  return lines.join("\n");
}

const MOVED = "; [PyxPic Code Configurator] ahora en el bloque del configurador:";

/** Pone o reemplaza el bloque después de `#include <xc.inc>` (o de PROCESSOR) y comenta los CONFIG que ya había. */
function place(text, blk) {
  const begin = `; ${BEGIN}`;
  const end = `; ${END}`;
  const a = text.indexOf(begin);
  const b = text.indexOf(end);
  if (a >= 0 && b > a) {
    const lineEnd = text.indexOf("\n", b);
    return text.slice(0, a) + blk + (lineEnd >= 0 ? text.slice(lineEnd) : "\n");
  }
  const body = text.replace(/^([ \t]*CONFIG\b.*)$/gim, (line) => `${MOVED} ${line.trim()}`);
  const anchor = /^[ \t]*#\s*include\s*<xc\.inc>.*$/im.exec(body) || /^[ \t]*PROCESSOR\b.*$/im.exec(body);
  if (!anchor) return `${blk}\n\n${body}`;
  const at = anchor.index + anchor[0].length;
  return `${body.slice(0, at)}\n\n${blk}\n${body.slice(at)}`;
}

function template(chip, blk) {
  const align = codeAlignment(chip);
  const page = (target) => chip.arch === "pic18" ? "" : `    PAGESEL ${target}\n`;
  return `; ${chip.device} · ensamblador PIC-AS (MPLAB XC8)
PROCESSOR ${chip.device.replace(/^PIC/, "")}
#include <xc.inc>

${blk}

; absoluto (dirección 0): sin esto el psect no tiene posición y el programa no arranca sin la opción -presetVec=0h del enlazador
PSECT resetVec, class=CODE, ${align}, abs
resetVec:
${page("main")}    goto    main

PSECT code, class=CODE, ${align}
main:
${page("mcc_initialize")}    call    mcc_initialize
${page("$")}loop:
    ; agrega aquí el programa
    goto    loop

END resetVec
`;
}

function generate(chip, state, resolved, { main = "main.s" } = {}) {
  const blk = block(chip, state, resolved);
  return {
    dir: undefined,
    files: {},
    once: {},
    main,
    patch: {
      [main]: (text) => (text === undefined ? template(chip, blk) : place(text, blk)),
      "pyxpic.toml": (text, folder) => (text === undefined ? `[project]\nname = "${folder}"\nmain = "${main}"\n` : undefined),
    },
  };
}

module.exports = { generate, block, place };
