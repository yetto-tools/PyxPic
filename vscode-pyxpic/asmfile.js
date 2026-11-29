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

/** Los nombres del Device Pack que XC8 llama de otra forma (pic/dat/cfgdata/*.cfgdata del DFP). */
const XC8_NAMES = Object.freeze({
  "16F628A.FOSC": { EC: "ECIO", INTRC_NOCLKOUT: "INTOSCIO", INTRC_CLKOUT: "INTOSCCLK", EXTRC_NOCLKOUT: "EXTRCIO", EXTRC_CLKOUT: "EXTRCCLK" },
});

/**
 * Deja el desensamblado como se escribe para XC8 PIC-AS: `#include <xc.inc>`, cada ajuste de configuración por su nombre
 * (con el config.json del Device Pack) y `END`. Una palabra con un valor sin nombre se deja en número.
 */
function xc8Style(text, pack) {
  let out = text.replace(/^(PROCESSOR .*)$/m, "$1\n#include <xc.inc>");
  for (const word of pack?.words || []) {
    out = out.replace(new RegExp(`^CONFIG ${word.name} = (0x[0-9a-fA-F]+)$`, "m"), (line, number) => {
      const settings = (word.fields || []).map((field) => {
        // `extra_bits` son los bits altos de un campo partido (FOSC del 16F628A: bit 4 y bits 1:0)
        const bits = (field.extra_bits || []).reduce(
          (value, bit, i) => value | (((Number(number) >> bit) & 1) << (field.width + i)),
          (Number(number) >> field.lsb) & ((1 << field.width) - 1),
        );
        const name = Object.entries(field.names || {}).find(([, value]) => Number(value) === bits)?.[0];
        const xc8Name = XC8_NAMES[`${pack.device || ""}.${field.name}`]?.[name] || name;
        return name === undefined ? undefined : `CONFIG ${field.name} = ${xc8Name}`;
      });
      return settings.length && settings.every(Boolean) ? settings.join("\n") : line;
    });
  }
  // el desensamblado ya cierra con END: se le pone la entrada para que PIC-AS no avise de que falta
  const entry = /^pyxpic_reset:/m.test(out) ? " pyxpic_reset" : "";
  out = out.replace(/^[ \t]*END[ \t]*\r?$/m, "").trimEnd();
  return `${out}\n    END${entry}\n`;
}

function readPack(devicesDir, device) {
  try {
    return { ...JSON.parse(fs.readFileSync(path.join(devicesDir, `pic${device.toLowerCase()}`, "config.json"), "utf8")), device: device.toUpperCase() };
  } catch {
    return undefined;
  }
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
    fs.writeFileSync(file, `${MARK} desde ${path.basename(hex)}: se sobrescribe en cada compilación.\n${xc8Style(result.stdout, devicesDir && readPack(devicesDir, device))}`);
  } catch (error) {
    return { reason: error.message };
  }
  return { file };
}

module.exports = { MARK, asmPath, generated, builtDevice, xc8Style, write };
