"use strict";

// Capa 3: Python de PyxPic. El bloque del configurador declara el PIC y el reloj, importa lo que se usa y define la
// función `@init_device` con las llamadas al SDK; los fusibles van a pyxpic.toml ([target.mcc]).

const { BEGIN, END, plan, replaceBlock, tomlWithTarget } = require("./sdk");

const arg = ([name, value]) => (name ? `${name}=${value}` : String(value));

function block(p, { decorator = true } = {}) {
  const lines = [`# ${BEGIN} (no edites hasta la marca de fin: se regenera)`, `from pyxpic.device import ${p.device}`];
  const imports = [...p.imports].map(([module, names]) => `from ${module} import ${[...names].sort().join(", ")}`);
  const gpio = p.pins.map((x) => x.pin);
  if (gpio.length) imports.unshift(`from pyxpic.periph.gpio import ${gpio.join(", ")}`);
  if (p.regNames.length) imports.push(`from pyxpic.regs import ${p.regNames.join(", ")}`);
  lines.push(...imports, "");
  lines.push(`CLOCK: ${p.clock.kind}`);
  if (p.clock.kind !== "Internal" || p.clock.hz !== 4e6) lines.push(`FREQUENCY: ${p.clock.freq}`);
  if (p.clock.mode) lines.push(`OSC_MODE: ${p.clock.mode}`);
  if (p.clock.clkout) lines.push("CLOCK_OUTPUT: On");
  lines.push("");
  const names = p.pins.filter((x) => x.name);
  if (names.length) lines.push(...names.map((x) => `# ${x.name} = ${x.pin}`), "");
  // sin decorador si el programa ya tiene su @init_device (solo puede haber uno): esa función llama a mcc_initialize()
  lines.push("", ...(decorator ? ["@init_device"] : []), "def mcc_initialize() -> None:");
  const body = [];
  for (const x of p.pins) {
    body.push(`${x.pin}.${x.dir === "out" ? "output" : "input"}()`);
    if (x.dir === "out" && x.start) body.push(`${x.pin}.on()`);
  }
  for (const c of p.calls) body.push(`${c.obj}.${c.method}(${c.args.map(arg).join(", ")})${c.note ? `  # ${c.note}` : ""}`);
  for (const r of p.regs) body.push(r.bit ? `${r.reg}.${r.bit}.${r.op}()` : `${r.reg}.write(${r.hex})  # ${r.module}`);
  lines.push(...(body.length ? body : ["pass"]).map((l) => `    ${l}`));
  lines.push(`# ${END}`);
  return lines.join("\n");
}

function template(p) {
  const checks = [
    ...p.isrTimers.map((t) => `    if ${t}.expired():\n        ${t}.clear()`),
    ...p.flags.map((f) => `    if ${f.reg}.${f.bit}.value() == 1:  # ${f.module}\n        ${f.reg}.${f.bit}.clear()`),
  ];
  const isr = p.interrupts.length
    ? `\n\n@interrupt\ndef isr() -> None:\n    # una sola rutina en gama media: revisa aquí las banderas (${p.interrupts.join(", ")})\n${checks.join("\n") || "    pass"}\n`
    : "";
  return `${block(p)}\n${isr}\n\ndef main() -> None:\n    while True:\n        pass\n`;
}

const STRIP = [/^\s*from\s+pyxpic\.device\s+import\b/, /^\s*(CLOCK|FREQUENCY|OSC_MODE|CLOCK_OUTPUT)\s*:/];

/** El @init_device del programa fuera del bloque del configurador: `{ index, def, indent }` o `undefined`. */
function userInit(text) {
  const a = text.indexOf(`# ${BEGIN}`);
  const b = text.indexOf(`# ${END}`);
  // el bloque se tapa con espacios para que los índices sigan valiendo en `text`
  const outside = a >= 0 && b > a ? text.slice(0, a) + " ".repeat(b - a) + text.slice(b) : text;
  const m = /^@init_device[ \t]*\r?\n(def\s+(\w+)\s*\([^)]*\)[^\n]*:[ \t]*\r?\n)([ \t]+)/m.exec(outside);
  return m && m[2] !== "mcc_initialize" ? { index: m.index + m[0].length - m[3].length, def: m[2], indent: m[3] } : undefined;
}

/** Pone el bloque en un main.py existente; si el programa ya tiene @init_device, le agrega la llamada a mcc_initialize(). */
function patchMain(text, p) {
  const own = userInit(text);
  let out = replaceBlock(text, block(p, { decorator: !own }), "#", STRIP);
  const init = own && userInit(out);
  if (init && !/\bmcc_initialize\(\)/.test(out.slice(init.index, init.index + 400))) {
    out = `${out.slice(0, init.index)}${init.indent}mcc_initialize()  # PyxPic Code Configurator\n${out.slice(init.index)}`;
  }
  return out;
}

function generate(chip, state, resolved, { main = "main.py" } = {}) {
  const p = plan(chip, state, resolved);
  return {
    dir: undefined,
    files: {},
    once: {},
    main,
    patch: {
      [main]: (text) => (text === undefined ? template(p) : patchMain(text, p)),
      "pyxpic.toml": (text, folder) => tomlWithTarget(text, folder, main, p.device, p.config),
    },
  };
}

module.exports = { generate, block, patchMain };
