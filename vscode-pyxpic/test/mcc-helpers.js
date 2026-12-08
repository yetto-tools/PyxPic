"use strict";

// El chip de las pruebas del Code Configurator, cargado como lo hace catalog.loadChip: el JSON normalizado del EDC
// (test/fixtures/mcc) y, si el PIC tiene Device Pack en devices/, su encapsulado DIP y los datos del oscilador.

const fs = require("node:fs");
const path = require("node:path");
const { buildChip } = require("../mcc/chip");

const fixture = (name) => JSON.parse(fs.readFileSync(path.join(__dirname, "fixtures", "mcc", `${name}.json`), "utf8"));

function pack(name, file) {
  const full = path.join(__dirname, "..", "..", "devices", name, file);
  return fs.existsSync(full) ? JSON.parse(fs.readFileSync(full, "utf8")) : undefined;
}

/** `withPack: false` carga solo lo del .atpack (como un PIC sin Device Pack de PyxPic). */
function chip(name, { withPack = true } = {}) {
  const opts = withPack ? { pyxpicPins: pack(name, "pins.json"), pyxpicPackages: pack(name, "packages.json"), pyxpicOsc: pack(name, "oscillator.json"), pyxpicDevice: pack(name, "device.json"), pyxpicDatasheet: pack(name, "datasheet.json") } : {};
  return buildChip(fixture(name), opts);
}

module.exports = { chip, fixture, pack };
