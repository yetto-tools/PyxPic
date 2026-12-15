"use strict";

// El Pinout de un PIC sin Device Pack propio: sale de los `.atpack`, con el mismo lector que el Code Configurator
// (si la carpeta del PIC trae pins.json, ese encapsulado del datasheet manda sobre el orden del EDC).

const fs = require("node:fs");
const path = require("node:path");
const catalog = require("./mcc/catalog");

/** Guarda en `devicesDir/<pic>/pins.json` los encapsulados leídos del .atpack, para corregirlos contra el datasheet. No pisa uno existente. */
function savePins(devicesDir, model) {
  const file = path.join(devicesDir, model.device.name.toLowerCase(), "pins.json");
  if (fs.existsSync(file)) return file;
  const packages = model.packages.map((p) => ({ name: p.name, pin_count: p.pin_count, source: p.source, pins: p.pins.map(({ no_snippet, power, input_only, ...pin }) => ({ ...pin, ...(power && { power }), ...(input_only && { input_only }) })) }));
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, `${JSON.stringify({ schema_version: 1, packages }, null, 2)}\n`);
  return file;
}

/** El chip de `catalog.loadChip` con la forma que dibuja pinout.js; `undefined` si no trae un encapsulado dibujable. */
function toModel(chip, name, supported) {
  const packages = (chip.packages || [])
    // el diagrama parte las patas en dos lados: un número impar (el EDC del 18F1220 da 21) no es un encapsulado
    .filter((p) => p.pins.length > 0 && p.pins.length % 2 === 0)
    .map((p) => ({
      name: p.name,
      pin_count: p.pins.length,
      source: p.source === "pyxpic" ? p.origin || "pins.json de la carpeta del PIC" : `EDC del .atpack (${name}.PIC): numeración en el orden del EDC; comprueba el encapsulado con el datasheet`,
      pins: p.pins.map((pin) => ({
        number: pin.pin,
        name: pin.name,
        port: pin.port === "IO" ? "GP" : pin.port,
        bit: pin.bit,
        functions: pin.functions,
        power: pin.power && pin.name !== "NC",
        input_only: pin.inputOnly,
        no_snippet: !supported,
      })),
    }));
  return packages.length ? { kind: "ready", device: { name, family: catalog.family(name) }, packages } : undefined;
}

/** Catálogo de los `.atpack`, en memoria mientras no cambien. Calla si no hay packs: el Pinout se redibuja a cada cambio de editor. */
function create(vscode, context) {
  const store = () => context.globalStorageUri.fsPath;
  let cache;
  const list = async () => {
    const config = vscode.workspace.getConfiguration("pyxpic");
    const folders = catalog.defaultFolders(config.get("dfpPath", "") || undefined);
    const signature = catalog.packSignature(folders);
    if (cache?.signature !== signature) cache = { signature, result: catalog.catalog({ folders, store: store() }) };
    const current = cache;
    const result = await current.result;
    // un pack que no se pudo extraer se reintenta la próxima vez
    if (cache === current && result.packs.some((p) => p.error)) cache = undefined;
    return catalog.applyPackUse(result, config.get("dfpDisabled", [])).devices;
  };
  const load = (entry, devicesDir) => {
    const chip = catalog.loadChip(entry, { store: store(), devicesDir });
    const model = toModel(chip, entry.name, catalog.pyxpicSupports(entry.name, devicesDir));
    // solo se ofrece generar lo que todavía sale del EDC; el pack completo (pyxpic device from-dfp) es solo de gama media
    if (model && devicesDir && chip.packages[0].source === "edc") model.generate = entry.arch === "mid-range" ? "pack" : "pins";
    return model;
  };
  return { list, load };
}

module.exports = { create, savePins, toModel };
