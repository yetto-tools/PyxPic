"use strict";

// Verificación del C generado contra la cabecera del compilador: xc8/pic/include/proc/<chip>.h del .atpack es el mapa de nombres que
// XC8 acepta para ese PIC (registros, campos de PIR1bits, bits sueltos). Un nombre del EDC que la cabecera no tiene (ADRESH en un ADC
// de 8 bits que solo tiene ADRES, un campo que XC8 llama distinto) compila en el configurador y falla en XC8; aquí se avisa al generar.

/** Quita comentarios y literales de texto o de carácter, conservando los saltos de línea para dar bien el número de línea. */
function stripCode(text) {
  let out = "";
  let i = 0;
  const n = text.length;
  while (i < n) {
    const c = text[i];
    const d = text[i + 1];
    if (c === "/" && d === "/") {
      while (i < n && text[i] !== "\n") i++;
    } else if (c === "/" && d === "*") {
      i += 2;
      while (i < n && !(text[i] === "*" && text[i + 1] === "/")) {
        if (text[i] === "\n") out += "\n";
        i++;
      }
      i += 2;
    } else if (c === '"' || c === "'") {
      i++;
      while (i < n && text[i] !== c) {
        if (text[i] === "\\") i++;
        i++;
      }
      i++;
      out += '""';
    } else {
      out += c;
      i++;
    }
  }
  return out;
}

/**
 * Lo que la cabecera define: `registers` (extern volatile unsigned … NOMBRE __at), `fields` (los campos de cada NOMBREbits) y
 * `bits` (los bits sueltos `extern volatile __bit`). `macros` son los #define, para los nombres que no son registros.
 */
function parseHeader(text) {
  const registers = new Set();
  const bits = new Set();
  const fields = new Map();
  const macros = new Set();
  for (const m of text.matchAll(/^extern\s+volatile\s+unsigned\s+(?:char|short|int|long)\s+(\w+)\s+__at\(/gm)) registers.add(m[1]);
  for (const m of text.matchAll(/^extern\s+volatile\s+__bit\s+(\w+)\s+__at\(/gm)) bits.add(m[1]);
  for (const m of text.matchAll(/^#define\s+(\w+)/gm)) macros.add(m[1]);
  // typedef union { struct { unsigned int CAMPO :1; … }; struct { … }; } NOMBREbits_t;
  for (const m of text.matchAll(/typedef\s+union\s*\{([\s\S]*?)\}\s*(\w+)bits_t\s*;/g)) {
    const set = fields.get(m[2]) || new Set();
    for (const f of m[1].matchAll(/unsigned(?:\s+(?:int|char|short))?\s+(\w+)\s*:\s*\d+\s*;/g)) set.add(f[1]);
    fields.set(m[2], set);
  }
  return { registers, bits, fields, macros };
}

// palabras en mayúsculas del lenguaje y de la biblioteca estándar que no son registros
const KNOWN = new Set(["NULL", "EOF", "INT_MAX", "UINT8_MAX", "UINT16_MAX", "UINT32_MAX", "TRUE", "FALSE", "CHAR_BIT"]);

/**
 * Los problemas del C generado: `{ file, line, name, text }`. Comprueba (1) cada `REGbits.CAMPO` contra los campos de la cabecera y
 * (2) cada identificador en mayúsculas que el propio código generado no define (ni es de la biblioteca) contra los registros y bits
 * de la cabecera, para encontrar registros inexistentes en ese PIC.
 */
function findProblems(files, header) {
  const problems = [];
  if (!header?.registers?.size) return problems;
  const sources = Object.entries(files).filter(([rel]) => /\.[ch]$/i.test(rel));
  // lo que define el propio código generado: macros, enumeraciones, tipos, funciones y variables
  const own = new Set(KNOWN);
  for (const [, text] of sources) {
    const code = stripCode(text);
    for (const m of code.matchAll(/^\s*#\s*define\s+(\w+)/gm)) own.add(m[1]);
    for (const m of code.matchAll(/\b(\w+)\s*(?:=\s*[^,;{}]+)?[,}]/g)) own.add(m[1]);
    for (const m of code.matchAll(/\b(?:struct|union|enum|typedef)\b[^;{]*?(\w+)\s*[;{]/g)) own.add(m[1]);
    for (const m of code.matchAll(/\b(\w+)\s*\(/g)) own.add(m[1]);
    for (const m of code.matchAll(/\b(?:uint\d+_t|int\d+_t|char|int|long|short|bool|float|double|void|adc_result_t|adc_channel_t)\s+\**\s*(\w+)/g)) own.add(m[1]);
  }
  const known = (name) => header.registers.has(name) || header.bits.has(name) || header.macros.has(name) || own.has(name);
  for (const [file, text] of sources) {
    const code = stripCode(text);
    const lines = code.split("\n");
    lines.forEach((line, k) => {
      if (/^\s*#\s*(include|define|ifndef|ifdef|endif|if|else|pragma)\b/.test(line)) {
        // los #define y #include no usan registros que comprobar, salvo el cuerpo de un #define de pata (IO_RB0_SetHigh)
        if (!/^\s*#\s*define\b/.test(line)) return;
      }
      for (const m of line.matchAll(/\b(\w+?)bits\.(\w+)/g)) {
        const [, reg, field] = m;
        const set = header.fields.get(reg);
        if (!set) problems.push({ file, line: k + 1, name: `${reg}bits`, text: `${reg}bits no existe en la cabecera de este PIC (${reg} no tiene campos de bits)` });
        else if (!set.has(field)) problems.push({ file, line: k + 1, name: `${reg}bits.${field}`, text: `${reg}bits no tiene el campo ${field} en la cabecera de este PIC` });
      }
      // identificadores en mayúsculas (registros): SSPCON2, TRISB, ADRESH...; los que acaban en `bits` ya se comprobaron
      const noBits = line.replace(/\b\w+?bits\.\w+/g, " ");
      for (const m of noBits.matchAll(/\b([A-Z][A-Z0-9]*[A-Z0-9_]*)\b/g)) {
        const name = m[1];
        if (name.length < 3 || /^_/.test(name) || known(name)) continue;
        if (!/[A-Z]/.test(name) || /^[A-Z]{1,2}$/.test(name)) continue;
        problems.push({ file, line: k + 1, name, text: `${name} no está en la cabecera de este PIC ni lo define el código generado` });
      }
    });
  }
  // sin repetir el mismo nombre en el mismo archivo
  const seen = new Set();
  return problems.filter((p) => {
    const key = `${p.file}|${p.name}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

module.exports = { parseHeader, findProblems, stripCode };
