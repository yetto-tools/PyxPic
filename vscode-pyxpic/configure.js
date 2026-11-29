"use strict";

// Asistente "Configurar PIC": elegir el chip, el reloj y la configuracion sin editar pyxpic.toml a mano.
// Los ajustes y sus valores salen del config.json del Device Pack; la CLI valida y escribe (`project retarget` y `project set`).
// Sin dependencia de VS Code: la interfaz se le pasa para poder probarlo con `node --test`.

const fs = require("node:fs");
const path = require("node:path");

/** Que es cada ajuste, en palabras llanas. Un ajuste que no este aqui se muestra solo con su nombre. */
const TITLES = Object.freeze({
  WDTE: "Watchdog (reinicia si el programa se cuelga)",
  PWRTE: "Espera al encender (power-up timer)",
  MCLRE: "Pin MCLR como reinicio",
  BOREN: "Reinicio por bajo voltaje (brown-out)",
  LVP: "Programación en bajo voltaje",
  CP: "Protección contra lectura del programa",
  CPD: "Protección contra lectura de la EEPROM",
  DEBUG: "Depurador en circuito",
  FCMEN: "Vigilancia del reloj externo",
  IESO: "Arranque con oscilador interno",
  WRT: "Protección de escritura de la memoria de programa",
  BOR4V: "Nivel del brown-out",
});

/**
 * Los ajustes configurables de un pack: `{ name, title, word, fallback, options: [{ value, detail }] }`.
 * FOSC no se ofrece: lo fija el reloj.
 */
function configFields(pack) {
  const fields = [];
  (pack.words || []).forEach((word, index) => {
    const initial = Number(word.build_default ?? word.default);
    for (const field of word.fields || []) {
      if (field.name === "FOSC") continue;
      const bits = (initial >> field.lsb) & ((1 << field.width) - 1);
      const options = Object.entries(field.names || {}).map(([value, number]) => ({ value, number: Number(number), detail: field.values?.[number] }));
      if (!options.length) continue;
      fields.push({
        name: field.name,
        title: TITLES[field.name] || field.name,
        word: index,
        fallback: options.find((o) => o.number === bits)?.value,
        options: options.map(({ value, detail }) => ({ value, detail })),
      });
    }
  });
  return fields;
}

/** El config.json del pack de `device` dentro de `devicesDir`; `undefined` si no se puede leer. */
function readFields(devicesDir, device) {
  if (!devicesDir) return undefined;
  try {
    return configFields(JSON.parse(fs.readFileSync(path.join(devicesDir, device.toLowerCase(), "config.json"), "utf8")));
  } catch {
    return undefined;
  }
}

/** El programa fija su propio reloj: el del perfil no lo cambiaria. */
function declaresClock(text) {
  return /^\s*(CLOCK|CLOCK_HZ)\s*[:=]/m.test(text);
}

/** Lo que el K150 no puede hacer con un ajuste. Solo el 16F88x tiene la segunda palabra, que el firmware P18A no graba. */
function warning(field, device) {
  return field.word > 0 && /^PIC16F88/i.test(device) ? "El grabador K150 no escribe esta palabra (CONFIG2)." : undefined;
}

/**
 * El paso de configuracion: un menu con todos los ajustes y su valor actual; elegir uno abre sus opciones.
 * `current` son los valores del perfil. Devuelve los valores elegidos o `undefined` si se cancela.
 */
async function chooseConfig(vscode, fields, device, current) {
  const chosen = {};
  for (const field of fields) if (current[field.name] !== undefined) chosen[field.name] = String(current[field.name]);
  for (;;) {
    const items = [
      { label: "$(check) Continuar", description: "revisar y aplicar", done: true },
      ...fields.map((field) => ({
        label: field.name,
        description: chosen[field.name] ?? `${field.fallback ?? "?"} (por defecto)`,
        detail: [field.title, warning(field, device)].filter(Boolean).join(" · "),
        field,
      })),
    ];
    const picked = await vscode.window.showQuickPick(items, { title: `Configurar ${device} · Paso 3 de 3: ajustes`, placeHolder: "Elige un ajuste para cambiarlo, o Continuar", ignoreFocusOut: true });
    if (!picked) return undefined;
    if (picked.done) return chosen;
    const { field } = picked;
    const option = await vscode.window.showQuickPick(
      [
        { label: "Por defecto", description: field.fallback, value: null },
        ...field.options.map((o) => ({ label: o.value, detail: o.detail, value: o.value })),
      ],
      { title: `${field.name}: ${field.title}`, placeHolder: warning(field, device) || "Elige un valor", ignoreFocusOut: true },
    );
    if (!option) continue;
    if (option.value === null) delete chosen[field.name];
    else chosen[field.name] = option.value;
  }
}

/** Que cambia en `[target.x] config`: `set` como `CLAVE=VALOR` y `unset` con las claves que sobran. */
function configChanges(before, after) {
  return {
    set: Object.entries(after).filter(([name, value]) => String(before[name]) !== value).map(([name, value]) => `config.${name}=${value}`),
    unset: Object.keys(before).filter((name) => after[name] === undefined).map((name) => `config.${name}`),
  };
}

/** El pyxpic.toml minimo para un archivo suelto. Las cadenas de JSON son cadenas basicas validas de TOML. */
function projectText({ source, device, clock, devicesDir }) {
  const name = path.parse(source).name;
  const target = device.toLowerCase();
  const text = JSON.stringify;
  return [
    "[project]",
    `name = ${text(name)}`,
    `main = ${text(path.basename(source))}`,
    ...(devicesDir ? [`devices_dir = ${text(devicesDir.replace(/\\/g, "/"))}`] : []),
    `default_target = ${text(target)}`,
    "",
    `[target.${target}]`,
    `device = ${text(device)}`,
    ...(clock ? [`clock = ${text(clock)}`] : []),
    `output = ${text(`${name}.hex`)}`,
    "",
  ].join("\n");
}

/** Guarda el contenido de los archivos y devuelve como dejarlos igual (borra los que no existian). */
function snapshot(files) {
  const saved = files.map((file) => [file, fs.existsSync(file) ? fs.readFileSync(file) : undefined]);
  return {
    saved: new Map(saved),
    restore() {
      for (const [file, content] of saved) {
        if (content === undefined) fs.rmSync(file, { force: true });
        else fs.writeFileSync(file, content);
      }
    },
  };
}

module.exports = { configFields, readFields, declaresClock, chooseConfig, configChanges, projectText, snapshot };
