"use strict";

// Directivas de fusibles (palabras de configuración) de C y ensamblador PIC-AS: autocompletado y comprobación
// con los ajustes del Device Pack del PIC que el propio archivo declara, de modo que no se ofrece ni se acepta
// un fusible que ese PIC no tiene. Sin dependencia de VS Code para poder probarlo con `node --test`.

const fs = require("node:fs");
const path = require("node:path");

/** Los ajustes de un pack: `{ NOMBRE: { word, values: { OPCION: detalle }, aliases } }` o `undefined` si no se lee. */
function load(devicesDir, device) {
  if (!devicesDir || !device) return undefined;
  try {
    const dir = `pic${String(device).toLowerCase().replace(/^pic/, "")}`;
    const pack = JSON.parse(fs.readFileSync(path.join(devicesDir, dir, "config.json"), "utf8"));
    const settings = {};
    for (const word of pack.words || []) {
      for (const field of word.fields || []) {
        const values = {};
        for (const [name, number] of Object.entries(field.names || {})) values[name] = field.values?.[number] || "";
        for (const alias of Object.keys(field.aliases || {})) values[alias] = values[alias] ?? "";
        settings[field.name] = { word: word.name, width: field.width, values };
      }
    }
    for (const word of pack.words || []) settings[word.name] = settings[word.name] || { word: word.name, width: 14, values: {}, whole: true };
    return settings;
  } catch {
    return undefined;
  }
}

/** Una directiva de fusibles en una línea: `#pragma config A = B, C = D` (C) o `CONFIG A = B, C = D` (ensamblador). */
const DIRECTIVE = {
  c: /^(\s*#\s*pragma\s+config\s+)(.*)$/i,
  asm: /^(\s*CONFIG\s+)(.*)$/i,
};

const stripComment = (text) => text.replace(/\/\/.*$|\/\*.*?\*\/|;.*$/g, "");

/** Lo que se puede escribir tras `prefix` (la línea hasta el cursor): `{ names }`, `{ values, setting }` o `undefined`. */
function completions(kind, prefix, settings) {
  const match = DIRECTIVE[kind]?.exec(prefix);
  if (!match || !settings) return undefined;
  const rest = match[2];
  const value = /([A-Za-z_]\w*)\s*=\s*(\w*)$/.exec(rest);
  if (value) {
    const setting = settings[value[1].toUpperCase()];
    return setting ? { setting: value[1].toUpperCase(), values: Object.entries(setting.values).map(([name, detail]) => ({ name, detail })) } : undefined;
  }
  if (/(^|,)\s*\w*$/.test(rest)) {
    const used = new Set([...rest.matchAll(/([A-Za-z_]\w*)\s*=/g)].map((m) => m[1].toUpperCase()));
    return { names: Object.keys(settings).filter((name) => !used.has(name)) };
  }
  return undefined;
}

/**
 * Las directivas del texto que el PIC no admite: un ajuste que no existe o un valor que no es suyo.
 * Devuelve `{ line, column, length, message }`; las líneas y columnas empiezan en 0.
 */
function check(kind, text, settings) {
  const items = [];
  if (!settings) return items;
  text.split(/\r?\n/).forEach((raw, line) => {
    const match = DIRECTIVE[kind]?.exec(raw);
    if (!match) return;
    const body = stripComment(match[2]);
    let offset = match[1].length;
    for (const part of body.split(",")) {
      const pair = /^(\s*)([A-Za-z_]\w*)\s*=\s*(\S+?)\s*$/.exec(part);
      if (pair) {
        const name = pair[2].toUpperCase();
        const setting = settings[name];
        if (!setting) {
          items.push({ line, column: offset + pair[1].length, length: pair[2].length, message: `'${pair[2]}' no es un fusible de este PIC (los que tiene: ${Object.keys(settings).filter((n) => !settings[n].whole).join(", ")})` });
        } else if (!/^(0x[0-9a-f]+|\d+)$/i.test(pair[3]) && !setting.whole && !Object.hasOwn(setting.values, pair[3].toUpperCase())) {
          const at = offset + part.indexOf(pair[3], part.indexOf("="));
          items.push({ line, column: at, length: pair[3].length, message: `'${pair[3]}' no es un valor de ${name} en este PIC (admite: ${Object.keys(setting.values).join(", ")})` });
        }
      }
      offset += part.length + 1;
    }
  });
  return items;
}

module.exports = { load, completions, check };
