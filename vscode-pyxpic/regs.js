"use strict";

// Autocompletado de `pyxpic.regs` (docs/sdk-regs.md) con los registros y bits del registers.json del Device Pack.
// Sin dependencia de VS Code para poder probarlo con `node --test`.

const fs = require("node:fs");
const path = require("node:path");

/**
 * Los registros que se pueden importar: `{ nombre: [bits] }`. Se omiten los que no son físicos y los que comparten todas
 * sus direcciones con otro anterior (el compilador los rechaza, PYP2130).
 */
function load(devicesDir, device) {
  try {
    const pack = JSON.parse(fs.readFileSync(path.join(devicesDir, device.toLowerCase(), "registers.json"), "utf8"));
    const taken = new Set();
    const result = {};
    for (const register of pack.registers) {
      if (register.physical === false) continue;
      const address = register.addresses.join();
      if (taken.has(address)) continue;
      taken.add(address);
      result[register.name] = (register.bits || []).filter(Boolean);
    }
    return result;
  } catch {
    return {};
  }
}

/** Lo que se puede escribir tras `prefix` (la línea hasta el cursor), o `undefined` si no es cosa de registros. */
function completions(prefix, registers) {
  if (/^\s*from\s+pyxpic\.regs\s+import\s+\(?\s*(?:\w+\s*,\s*)*\w*$/.test(prefix)) return Object.keys(registers);
  const bit = /\b([A-Z][A-Z0-9_]*)\.([A-Z][A-Z0-9_]*)\.\w*$/.exec(prefix);
  if (bit && registers[bit[1]]?.includes(bit[2])) return ["set", "clear", "toggle", "value"];
  const register = /(?:^|[^.\w])([A-Z][A-Z0-9_]*)\.\w*$/.exec(prefix);
  if (register && registers[register[1]]) return ["read", "write", ...registers[register[1]]];
  return undefined;
}

module.exports = { load, completions };
