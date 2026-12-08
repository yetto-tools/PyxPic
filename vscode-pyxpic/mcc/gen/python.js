"use strict";

// Capa 3: Python de PyxPic. El bloque del configurador declara el PIC y el reloj, importa lo que se usa y define la
// función `@init_device` con las llamadas al SDK; los fusibles van a pyxpic.toml ([target.mcc]).

const { BEGIN, END, plan, replaceBlock, tomlWithTarget } = require("./sdk");

const arg = ([name, value]) => (name ? `${name}=${value}` : String(value));

function block(p) {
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
  lines.push("", "@init_device", "def mcc_initialize() -> None:");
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
  const isr = p.interrupts.length
    ? `

@interrupt
def isr() -> None:
    # una sola rutina en gama media: revisa aquí las banderas (${p.interrupts.join(", ")})
${[...p.isrTimers.map((t) => `    if ${t}.expired():\n        ${t}.clear()`), ...p.flags.map((f) => `    if ${f.reg}.${f.bit}.value() == 1:  # ${f.module}\n        ${f.reg}.${f.bit}.clear()`)].join("\n") || "    pass"}
`
    : "";
  return `${block(p)}
${isr}

def main() -> None:
    while True:
        pass
`;
}

const STRIP = [/^\s*from\s+pyxpic\.device\s+import\b/, /^\s*(CLOCK|FREQUENCY|OSC_MODE|CLOCK_OUTPUT)\s*:/];

function generate(chip, state, resolved, { main = "main.py" } = {}) {
  const p = plan(chip, state, resolved);
  return {
    dir: undefined,
    files: {},
    once: {},
    main,
    patch: {
      [main]: (text) => (text === undefined ? template(p) : replaceBlock(text, block(p), "#", STRIP)),
      "pyxpic.toml": (text, folder) => tomlWithTarget(text, folder, main, p.device, p.config),
    },
  };
}

module.exports = { generate, block };
