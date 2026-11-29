"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const path = require("node:path");
const regs = require("../regs");

const devices = path.resolve(__dirname, "../../devices");

test("los registros salen del Device Pack del PIC", () => {
  const big = regs.load(devices, "PIC16F887");
  const small = regs.load(devices, "PIC16F628A");
  assert.ok(big.TRISD && big.ANSEL && !big.INDF, "INDF no es físico");
  assert.ok(small.PORTB && !small.PORTD && !small.ANSEL, "el 628A no tiene PORTD ni ANSEL");
  assert.deepEqual(regs.load(devices, "PIC99X"), {});
});

test("completa el import, los métodos y bits del registro y las operaciones de un bit", () => {
  const registers = regs.load(devices, "PIC16F887");
  assert.ok(regs.completions("from pyxpic.regs import ", registers).includes("TRISD"));
  assert.ok(regs.completions("from pyxpic.regs import PORTD, TR", registers).includes("TRISC"));
  assert.deepEqual(regs.completions("    SSPCON.", registers).slice(0, 3), ["read", "write", "SSPM0"]);
  assert.deepEqual(regs.completions("    x = SSPCON.CKP.", registers), ["set", "clear", "toggle", "value"]);
  // lo demás sigue siendo del SDK
  assert.equal(regs.completions("    ADC.", registers), undefined);
  assert.equal(regs.completions("    RB0.", registers), undefined);
});
