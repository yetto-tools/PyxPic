"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const Module = require("node:module");
const original = Module._load;
Module._load = function(request, parent, main) {
  if (request === "vscode") return { Uri: { joinPath: (...parts) => parts.join("/") } };
  return original.call(this, request, parent, main);
};
const pinout = require("../pinout");
Module._load = original;
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { savePins, toModel } = require("../pinout-dfp");

const pin = (number, name, extra = {}) => ({ pin: number, name, functions: [], ...extra });

test("un PIC que solo está en los .atpack se dibuja sin aviso de Device Pack ausente", async () => {
  const chip = { packages: [{ name: "PDIP4", source: "edc", pins: [pin(1, "VDD", { power: true }), pin(2, "GP0", { port: "IO", bit: 0 }), pin(3, "NC", { power: true }), pin(4, "VSS", { power: true })] }] };
  const view = { webview: { cspSource: "x", asWebviewUri: (v) => v, onDidReceiveMessage() {} } };
  let provider;
  const vscode = {
    Uri: { joinPath: (...p) => p.join("/") },
    window: { registerWebviewViewProvider: (_id, value) => { provider = value; }, onDidChangeActiveTextEditor() {} },
    commands: { registerCommand() {} },
  };
  const context = { subscriptions: [], extensionUri: "ext", workspaceState: { get: () => undefined } };
  const dfp = { list: async () => [{ name: "PIC12F999" }, { name: "PIC18F999" }], load: (entry) => toModel(chip, entry.name, false) };
  pinout.register(vscode, context, async () => ({ detected: { name: "PIC12F999", source: "x" } }), dfp);
  provider.resolveWebviewView(view);
  await new Promise((r) => setTimeout(r, 50));
  const output = view.webview.html;
  assert.doesNotMatch(output, /No hay un Device Pack/);
  assert.match(output, /Pin 2: GPIO, GP0/);
  assert.doesNotMatch(output, /PORTIO|from pyxpic/);
  assert.match(output, /<optgroup label="Desde los \.atpack"><option value="PIC18F999">/);
  assert.match(output, /EDC del \.atpack \(PIC12F999\.PIC\)/);
});

test("un encapsulado con patas impares no se dibuja", () => {
  assert.equal(toModel({ packages: [{ name: "EDC1", source: "edc", pins: [pin(1, "VDD")] }] }, "PIC18F1220", false), undefined);
});

test("guarda el pins.json leído del .atpack sin pisar uno existente", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic-pins-"));
  const model = toModel({ packages: [{ name: "PDIP2", source: "edc", pins: [pin(1, "VDD", { power: true }), pin(2, "RA0", { port: "A", bit: 0 })] }] }, "PIC18F999", false);
  const file = savePins(dir, model);
  const saved = JSON.parse(fs.readFileSync(file, "utf8")).packages[0];
  assert.deepEqual(saved.pins, [{ number: 1, name: "VDD", functions: [], power: true }, { number: 2, name: "RA0", port: "A", bit: 0, functions: [] }]);
  fs.writeFileSync(file, "a mano");
  savePins(dir, model);
  assert.equal(fs.readFileSync(file, "utf8"), "a mano");
});
