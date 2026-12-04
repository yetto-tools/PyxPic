"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const path = require("node:path");
const fuses = require("../fuses");

const devices = path.resolve(__dirname, "../../devices");

test("carga solo los fusibles del PIC pedido", () => {
  const a = fuses.load(devices, "16F628A");
  const b = fuses.load(devices, "PIC16F887");
  assert.ok(a.PWRTE && !a.IESO);
  assert.ok(b.IESO && b.FCMEN);
  assert.equal(fuses.load(devices, "18F4550"), undefined);
});

test("completa nombres y valores según el PIC", () => {
  const s = fuses.load(devices, "16F628A");
  assert.ok(fuses.completions("c", "#pragma config ", s).names.includes("LVP"));
  assert.ok(!fuses.completions("c", "#pragma config ", s).names.includes("IESO"));
  assert.ok(!fuses.completions("asm", "CONFIG WDTE = OFF, ", s).names.includes("WDTE"));
  assert.ok(fuses.completions("asm", "CONFIG FOSC = ", s).values.some((v) => v.name === "XT"));
  assert.equal(fuses.completions("c", "int x = 1;", s), undefined);
});

test("marca fusibles y valores que el PIC no tiene", () => {
  const s = fuses.load(devices, "16F628A");
  const items = fuses.check("c", "#pragma config FOSC = XT\n#pragma config IESO = OFF, WDTE = BOGUS", s);
  assert.equal(items.length, 2);
  assert.match(items[0].message, /IESO/);
  assert.match(items[1].message, /WDTE/);
  assert.deepEqual(fuses.check("asm", "CONFIG FOSC = XT, WDTE = OFF, CONFIG = 0x3F18 ; ok", s), []);
});
