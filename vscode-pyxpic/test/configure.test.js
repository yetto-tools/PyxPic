"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const path = require("node:path");
const configure = require("../configure");

const devices = path.resolve(__dirname, "../../devices");

test("los ajustes salen del Device Pack, con su valor por defecto y sin FOSC", () => {
  const fields = configure.readFields(devices, "PIC16F887");
  const names = fields.map((f) => f.name);
  assert.ok(names.includes("WDTE") && names.includes("MCLRE") && names.includes("BOR4V"));
  assert.ok(!names.includes("FOSC"), "el oscilador lo fija el reloj");
  const lvp = fields.find((f) => f.name === "LVP");
  assert.deepEqual(lvp.options.map((o) => o.value).sort(), ["OFF", "ON"]);
  assert.ok(lvp.fallback);
  assert.equal(configure.readFields(devices, "PIC99X"), undefined);
});

test("solo se escribe lo que cambia y se quita lo que sobra", () => {
  assert.deepEqual(configure.configChanges({ WDTE: "ON", BOREN: 1, CP: "OFF" }, { WDTE: "ON", BOREN: "0" }), { set: ["config.BOREN=0"], unset: ["config.CP"] });
});

test("el pyxpic.toml de un programa suelto escapa las rutas de Windows", () => {
  const text = configure.projectText({ source: path.join("c", "mi luz.py"), device: "PIC16F628A", devicesDir: "E:\\PyPic\\devices" });
  assert.match(text, /main = "mi luz\.py"/);
  assert.match(text, /devices_dir = "E:\/PyPic\/devices"/);
  assert.match(text, /\[target\.pic16f628a\]/);
  assert.doesNotMatch(text, /clock/);
});

test("detecta que el programa fija su propio reloj", () => {
  assert.ok(configure.declaresClock("CLOCK: Crystal\nFREQUENCY: 20MHz\n"));
  assert.ok(configure.declaresClock("CLOCK_HZ = 4_000_000\n"));
  assert.ok(!configure.declaresClock("from pyxpic.device import PIC16F887\n"));
});
