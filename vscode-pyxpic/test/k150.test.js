"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const k150 = require("../k150");
const manifest = require("../package.json");

function setup({ version = "0.4.0", current, answer }) {
  const commands = new Map();
  const calls = [];
  const errors = [];
  const vscode = {
    Uri: { file: (fsPath) => ({ fsPath }), parse: (url) => url },
    env: { openExternal: async () => {} },
    extensions: { getExtension: () => version && { packageJSON: { version } } },
    window: { showErrorMessage: async (message) => { errors.push(message); }, showWarningMessage: async () => answer },
    commands: {
      registerCommand: (name, fn) => { commands.set(name, fn); return { dispose() {} }; },
      executeCommand: async (...args) => { calls.push(args); },
    },
  };
  k150.register(vscode, { subscriptions: [] }, { program: async () => current });
  return { commands, calls, errors };
}

const hex = path.join(os.tmpdir(), `pyxpic-k150-${process.pid}.hex`);
const program = (extra = {}) => ({ uri: { fsPath: "blink.py" }, device: "PIC16F628A", build: async () => hex, ...extra });

test("cada acción de la sección está en el manifiesto y registrada", () => {
  const { commands } = setup({ current: program() });
  const declared = manifest.contributes.commands.map((c) => c.command);
  for (const action of k150.actions) {
    assert.ok(commands.has(action.command), action.command);
    assert.ok(declared.includes(action.command), action.command);
  }
  assert.ok(manifest.files.includes("k150.js"));
});

test("compilar y grabar pasa el .hex recién compilado y el PIC del programa", async () => {
  const { commands, calls } = setup({ current: program() });
  await commands.get("pyxpic.buildAndFlash")();
  assert.deepEqual(calls, [["k150.programPyxPic", { fsPath: "blink.py" }, { hex, chip: "16F628A" }]]);
});

test("si la compilación falla no se graba nada", async () => {
  const { commands, calls } = setup({ current: program({ build: async () => undefined }) });
  await commands.get("pyxpic.buildAndFlash")();
  assert.deepEqual(calls, []);
});

test("las operaciones del chip llevan su nombre; sin PIC declarado no se hacen", async () => {
  const withChip = setup({ current: program() });
  await withChip.commands.get("pyxpic.k150Erase")();
  assert.deepEqual(withChip.calls, [["k150.erase", undefined, { chip: "16F628A" }]]);

  const without = setup({ current: program({ device: undefined }) });
  await without.commands.get("pyxpic.k150Erase")();
  assert.deepEqual(without.calls, []);
  assert.match(without.errors[0], /no declara el PIC/);
});

test("verificar necesita un .hex compilado", async () => {
  const missing = setup({ current: program() });
  await missing.commands.get("pyxpic.k150Verify")();
  assert.deepEqual(missing.calls, []);

  fs.writeFileSync(hex, "");
  const built = setup({ current: program({ hex }) });
  await built.commands.get("pyxpic.k150Verify")();
  fs.rmSync(hex);
  assert.deepEqual(built.calls, [["k150.verify", { fsPath: hex }, { chip: "16F628A" }]]);
});

test("el .hex de C o ensamblador se confirma aquí y se graba con su PIC", async () => {
  fs.writeFileSync(hex, "");
  const current = program({ uri: { fsPath: "main.c" }, device: "16F887", hex });
  const { commands, calls } = setup({ current, answer: "Grabar" });
  await commands.get("pyxpic.flash")();
  const refused = setup({ current });
  await refused.commands.get("pyxpic.flash")();
  fs.rmSync(hex);
  assert.deepEqual(calls, [["k150.program", { fsPath: hex }, { chip: "16F887" }]]);
  assert.deepEqual(refused.calls, []);
});

test("compilar y grabar usa el PIC elegido durante la compilación", async () => {
  fs.writeFileSync(hex, "");
  const current = program({ uri: { fsPath: "main.c" }, device: undefined });
  current.build = async () => { current.device = "16F887"; return hex; };
  const { commands, calls } = setup({ current: { ...current, get device() { return current.device; }, build: () => current.build() }, answer: "Grabar" });
  await commands.get("pyxpic.buildAndFlash")();
  fs.rmSync(hex);
  assert.deepEqual(calls, [["k150.program", { fsPath: hex }, { chip: "16F887" }]]);
});

test("sin PicBrnCraft, o con una versión antigua, solo avisa", async () => {
  for (const version of [null, "0.3.0"]) {
    const { commands, calls, errors } = setup({ version, current: program() });
    await commands.get("pyxpic.flash")();
    assert.deepEqual(calls, []);
    assert.match(errors[0], /PicBrnCraft/);
  }
  assert.ok(k150.supported("0.4.0") && k150.supported("1.0.0") && !k150.supported("0.3.9"));
});

test("el botón COM de la barra de estado muestra el puerto y el PIC", () => {
  assert.equal(k150.portText("COM8", "PIC16F887"), "$(plug) COM (COM8/16F887)");
  assert.equal(k150.portText("COM8", "16f887"), "$(plug) COM (COM8/16F887)");
  assert.equal(k150.portText("  ", "16F887"), "$(plug) COM (auto/16F887)");
  assert.equal(k150.portText("COM8", "16F887", true), "$(plug) COM (SIM/16F887)");
  assert.equal(k150.portText("COM8", undefined), "$(plug) COM (COM8)");
  assert.equal(k150.portLabel("COM8", "16F887"), "COM8/16F887");
});

test("el chip del grabador sigue al proyecto y se puede fijar a mano o volver a automático", async () => {
  const commands = new Map();
  const state = new Map();
  const picks = [];
  let chipSetting = "12F675";
  const vscode = {
    Uri: { file: (fsPath) => ({ fsPath }), parse: (url) => url },
    extensions: { getExtension: () => ({ packageJSON: { version: "0.4.1" } }) },
    workspace: { getConfiguration: () => ({ get: () => chipSetting }) },
    window: { showQuickPick: async (items) => items.find(picks.shift()) },
    commands: { registerCommand: (name, fn) => { commands.set(name, fn); return { dispose() {} }; }, executeCommand: async (name) => { if (name === "k150.selectChip") chipSetting = "12F629"; } },
  };
  const context = { subscriptions: [], workspaceState: { get: (k) => state.get(k), update: async (k, v) => { v === undefined ? state.delete(k) : state.set(k, v); } } };
  let refreshed = 0;
  k150.register(vscode, context, { program: async () => ({ autoDevice: "PIC12F675", device: "PIC12F675" }), onPort: () => { refreshed += 1; } });
  picks.push((i) => i.manual);
  await commands.get("pyxpic.k150Chip")();
  assert.equal(state.get(k150.CHIP_OVERRIDE_KEY), "12F629", "lo elegido a mano queda fijado");
  picks.push((i) => i.auto);
  await commands.get("pyxpic.k150Chip")();
  assert.equal(state.get(k150.CHIP_OVERRIDE_KEY), undefined, "Automático vuelve a seguir al proyecto");
  assert.equal(refreshed, 2);
});
