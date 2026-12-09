"use strict";

// Capa 3: PyxPic BASIC (estilo PICAXE). El bloque declara DEVICE y CLOCK, los SYMBOL de las patas con nombre y las
// llamadas de inicio (OUTPUT/INPUT/HIGH, TMR0.start..., UART.start...); los fusibles van a pyxpic.toml ([target.mcc]).

const { BEGIN, END, plan, replaceBlock, tomlWithTarget } = require("./sdk");

const arg = ([name, value]) => (name ? `${name} = ${value}` : String(value));

function block(p) {
  const kind = p.clock.kind.toUpperCase();
  const clock = `CLOCK ${kind}${p.clock.kind === "Internal" && p.clock.hz === 4e6 ? "" : ` ${p.clock.freq.toUpperCase()}`}${p.clock.mode ? ` MODE ${p.clock.mode}` : ""}`;
  const lines = [`' ${BEGIN} (no edites hasta la marca de fin: se regenera)`, `DEVICE ${p.device}`, clock];
  if (p.clock.clkout) lines.push("CLOCKOUTPUT ON");
  if (p.regNames.length) lines.push(`FROM pyxpic.regs IMPORT ${p.regNames.join(", ")}`);
  for (const x of p.pins.filter((x) => x.name)) lines.push(`SYMBOL ${x.name.replace(/\W/g, "_")} = ${x.pin.replace(/^R([A-Z])(\d)$/, "$1.$2")}`);
  for (const x of p.pins) {
    if (x.dir === "out") lines.push(x.start ? `HIGH ${x.pin}` : `LOW ${x.pin}`);
    else lines.push(`INPUT ${x.pin}`);
  }
  for (const c of p.calls) lines.push(`${c.obj}.${c.method}${c.args.length ? ` ${c.args.map(arg).join(", ")}` : ""}${c.note ? `   ' ${c.note}` : ""}`);
  for (const r of p.regs) lines.push(r.bit ? `${r.reg}.${r.bit}.${r.op}` : `${r.reg}.write ${r.hex.replace(/^0x/, "$")}   ' ${r.module}`);
  lines.push(`' ${END}`);
  return lines.join("\n");
}

function template(p) {
  const isr = p.interrupts.length ? `\nON INTERRUPT aviso\nENABLE INTERRUPTS\n` : "";
  return `${block(p)}
${isr}
main:
  ' agrega aquí el programa
  GOTO main
${p.interrupts.length ? `\naviso:\n  ' una sola rutina en gama media: revisa aquí las banderas (${p.interrupts.join(", ")})\n${[...p.isrTimers.map((t) => `  IF ${t}.expired THEN\n    ${t}.clear\n  ENDIF`), ...p.flags.map((f) => `  IF ${f.reg}.${f.bit}.value = 1 THEN   ' ${f.module}\n    ${f.reg}.${f.bit}.clear\n  ENDIF`)].join("\n")}\n  RETURN\n` : ""}`;
}

const STRIP = [/^\s*DEVICE\s+/i, /^\s*CLOCK\s+/i, /^\s*CLOCKOUTPUT\s+/i];

function generate(chip, state, resolved, { main = "main.bas" } = {}) {
  const p = plan(chip, state, resolved);
  return {
    dir: undefined,
    files: {},
    once: {},
    main,
    patch: {
      [main]: (text) => (text === undefined ? template(p) : replaceBlock(text, block(p), "'", STRIP)),
      "pyxpic.toml": (text, folder) => tomlWithTarget(text, folder, main, p.device, p.config),
    },
  };
}

module.exports = { generate, block };
