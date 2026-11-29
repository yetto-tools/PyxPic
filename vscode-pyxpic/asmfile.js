"use strict";

// El .S que acompaña al .hex: `pyxpic disasm --pic-as` de lo recien compilado (al ensamblarlo sale el mismo .hex).
// Sin dependencia de VS Code para poder probarlo con `node --test`.

const fs = require("node:fs");
const path = require("node:path");

/** Primera linea de los .S que escribe la extension: solo esos se sobrescriben o se borran. */
const MARK = "; Generado por PyxPic al compilar";

function asmPath(hex) {
  return path.join(path.dirname(hex), `${path.parse(hex).name}.S`);
}

/** El .S no existe o lo escribio la extension (en Windows `x.S` y `x.s` son el mismo archivo). */
function generated(file) {
  try {
    return fs.readFileSync(file, "utf8").startsWith(MARK);
  } catch (error) {
    return error.code === "ENOENT";
  }
}

/** El PIC que dice el resumen de `pyxpic build` ("  Dispositivo:   PIC16F887"). */
function builtDevice(stdout) {
  const match = /^\s*Dispositivo:\s+PIC(\w+)/m.exec(String(stdout));
  return match ? match[1] : undefined;
}

/**
 * Escribe el .S de `hex`. `run(args)` ejecuta la CLI y devuelve `{ error, stdout, stderr }`.
 * Devuelve `{ file }` o `{ reason }` si no se pudo (nunca pisa un .S escrito a mano).
 */
async function write(hex, device, run, devicesDir) {
  const file = asmPath(hex);
  if (!generated(file)) return { reason: `${file} no lo generó PyxPic: no se sobrescribe` };
  if (!device) return { reason: "la compilación no dijo para qué PIC es" };
  const result = await run(["disasm", hex, "--pic-as", `-mcpu=${device}`, ...(devicesDir ? ["--devices-dir", devicesDir] : [])]);
  if (result.error) return { reason: (result.stderr || result.error.message).trim() };
  try {
    fs.writeFileSync(file, `${MARK} desde ${path.basename(hex)}: se sobrescribe en cada compilación.\n${result.stdout}`);
  } catch (error) {
    return { reason: error.message };
  }
  return { file };
}

module.exports = { MARK, asmPath, generated, builtDevice, write };
