"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const Module = require("node:module");
const { EventEmitter } = require("node:events");
const original = Module._load;
Module._load = function(request, parent, main) {
  if (request === "vscode") return { Uri: { joinPath: (...parts) => parts.join("/") } };
  return original.call(this, request, parent, main);
};
const serial = require("../serial");
const viewLogic = require("../media/serial-view");
Module._load = original;

const webview = { cspSource: "vscode-webview:", asWebviewUri: (value) => value };
const tick = () => new Promise((resolve) => setImmediate(resolve));

test("la lista de puertos se lee del JSON versionado de la CLI", () => {
  const ok = serial.parsePorts(JSON.stringify({ version: 1, ports: [{ name: "COM3", product: "CP210x" }, { name: "COM4" }] }));
  assert.deepEqual(ok.ports.map((p) => p.label), ["COM3 · CP210x", "COM4"]);
  assert.match(serial.parsePorts(JSON.stringify({ version: 9, ports: [] })).error, /versión 9/);
  assert.match(serial.parsePorts("basura").error, /no devolvió/);
});

test("los eventos de la CLI se interpretan y lo ilegible se muestra tal cual", () => {
  assert.deepEqual(serial.parseEvent(JSON.stringify({ version: 1, type: "data", t_ms: 1125, hex: "48 69", text: "Hi\\x0A" })), { kind: "data", text: "Hi\\x0A", hex: "48 69", t_ms: 1125 });
  assert.equal(serial.parseEvent(JSON.stringify({ version: 1, type: "closed", message: "se desconectó" })).kind, "error");
  assert.equal(serial.parseEvent(JSON.stringify({ version: 1, type: "open", message: "COM3" })).kind, "info");
  assert.match(serial.parseEvent(JSON.stringify({ version: 2, type: "data" })).text, /versión 2/);
  assert.deepEqual(serial.parseEvent("no es json"), { kind: "info", text: "no es json" });
});

test("las lineas se arman aunque lleguen a pedazos", () => {
  const got = [];
  const feed = serial.lineSplitter((l) => got.push(l));
  feed("uno\ndo");
  feed("s\r\ntres");
  assert.deepEqual(got, ["uno", "dos"]);
  feed("\n");
  assert.deepEqual(got, ["uno", "dos", "tres"]);
});

test("el formato muestra marcas de tiempo, hexadecimal y quita el fin de linea", () => {
  const item = { kind: "data", text: "ADC0 = 5\\x0D\\x0A", hex: "41 44", t_ms: 61_005 };
  assert.equal(serial.formatLine(item, { timestamps: true }), "[01:01.005] ADC0 = 5");
  assert.equal(serial.formatLine(item, { encoding: "hex" }), "41 44");
});

test("los argumentos de la CLI salen de las opciones de la vista", () => {
  assert.deepEqual(serial.buildArgs({ port: "COM3", baud: 115200, filter: "ADC", eol: "crlf", sendHex: true }), ["monitor", "--port", "COM3", "--baud", "115200", "--format", "jsonl", "--filter", "ADC", "--eol", "crlf", "--send-encoding", "hex"]);
  assert.deepEqual(serial.buildArgs({ sim: "a.bas", seconds: 3 }), ["monitor", "--sim", "a.bas", "--seconds", "3", "--format", "jsonl"]);
  assert.ok(serial.buildArgs({ port: "COM3", baud: 115200, reconnect: true }).includes("--reconnect"));
  assert.ok(!serial.buildArgs({ sim: "a.bas", reconnect: true }).includes("--reconnect"));
});

test("el HTML permite solo el script con nonce y escapa los nombres de puerto", () => {
  const out = serial.html(webview, "ext", { ports: [{ name: "COM\"<3", label: "<b>x</b>" }], baud: 9600 });
  const nonce = /script-src 'nonce-([^']+)'/.exec(out)[1];
  assert.match(nonce, /^[A-Za-z0-9+/=]+$/);
  assert.ok(out.includes(`<script nonce="${nonce}">`));
  assert.ok(!out.includes("<b>x</b>") && out.includes("&lt;b&gt;"));
  for (const id of ["dot", "status", "port", "refresh", "baud", "connect", "connect-label", "sim", "follow", "toggle-options", "options", "encoding", "timestamps", "filter", "eol", "send-hex", "data-bits", "parity", "stop-bits", "flow", "join-lines", "show-wave", "wave", "wave-zoom", "wave-svg", "restart-hint", "log", "jump", "count", "port-warning", "send-form", "send"]) assert.ok(out.includes(`id="${id}"`), id);
  assert.ok(out.includes(`src="ext/media/serial-view.js"`));
  for (const value of ["115200", "custom", "utf8", "hex", "none"]) assert.ok(out.includes(`value="${value}"`));
  assert.ok(out.includes('id="reconnect"'));
});

test("el filtro, historial y velocidad de la vista se validan", () => {
  assert.equal(viewLogic.compileFilter("").test("todo"), true);
  assert.equal(viewLogic.compileFilter("adc").test("ADC 3"), true);
  assert.equal(viewLogic.compileFilter("[").ok, false);
  let history = viewLogic.remember([], "");
  for (let i = 0; i < 55; i++) history = viewLogic.remember(history, String(i));
  assert.equal(history.length, viewLogic.HISTORY_MAX);
  assert.equal(viewLogic.remember(history, "54"), history);
  assert.equal(viewLogic.recall(history, 0, -1), 0);
  assert.equal(viewLogic.recall(history, history.length, 1), history.length);
  assert.equal(viewLogic.parseBaud("115200"), 115200);
  assert.equal(viewLogic.parseBaud("0"), undefined);
  assert.equal(viewLogic.parseBaud("4000001"), undefined);
  assert.equal(viewLogic.countText(2, 3, true), "2 de 3 líneas");
  const decoder = new TextDecoder();
  assert.equal(viewLogic.decodeUtf8("C3", decoder), "");
  assert.equal(viewLogic.decodeUtf8("B1", decoder), "ñ");
  assert.equal(viewLogic.formatLine({ kind: "data", text: "\\xC3\\xB1", hex: "C3 B1" }, { encoding: "utf8" }), "ñ");
});

function harness(deps) {
  const messages = [];
  let received;
  const view = { webview: { options: {}, html: "", postMessage: (m) => { messages.push(m); return Promise.resolve(true); }, onDidReceiveMessage: (f) => { received = f; }, cspSource: "x", asWebviewUri: (v) => v }, onDidDispose: () => {} };
  const vscode = { Uri: { joinPath: (...p) => p.join("/") }, window: { registerWebviewViewProvider: (_id, provider) => provider.resolveWebviewView(view) }, env: { clipboard: { writeText: () => {} } } };
  const api = serial.register(vscode, { extensionUri: "ext", subscriptions: [] }, deps);
  return { api, view, messages, send: (m) => received(m) };
}

function fakeProcess() {
  const p = new EventEmitter();
  p.stdout = new EventEmitter();
  p.stderr = new EventEmitter();
  p.stdin = { written: [], write(t) { this.written.push(t); } };
  p.killed = false;
  p.kill = () => { p.killed = true; };
  return p;
}

test("una sesion muestra los datos, envia por la entrada de la CLI y se puede detener", async () => {
  const proc = fakeProcess();
  const spawned = [];
  const h = harness({ listPorts: async () => ({ stdout: JSON.stringify({ version: 1, ports: [{ name: "COM3" }] }) }), spawn: (a) => { spawned.push(a); return proc; }, activeSource: () => undefined });
  await tick();
  h.send({ command: "start", options: { port: "COM3", baud: 9600, timestamps: false, filter: "OK" } });
  assert.deepEqual(spawned[0].slice(0, 5), ["monitor", "--port", "COM3", "--baud", "9600"]);
  assert.ok(!spawned[0].includes("--filter"));
  assert.ok(h.messages.some((m) => m.state === "running" && m.portOpen));
  proc.stdout.emit("data", `${JSON.stringify({ version: 1, type: "data", t_ms: 0, hex: "4F 4B", text: "OK" })}\n`);
  assert.ok(h.messages.some((m) => m.type === "line" && m.text === "OK"));
  assert.ok(h.messages.some((m) => m.raw?.hex === "4F 4B" && m.raw.t_ms === 0));
  h.send({ command: "send", text: "hola" });
  assert.deepEqual(proc.stdin.written, ["hola\n"]);
  h.send({ command: "stop" });
  assert.ok(proc.killed);
  assert.ok(h.messages.some((m) => m.type === "status" && m.running === false));
  assert.ok(h.messages.some((m) => m.state === "idle"));
});

test("un puerto ocupado o un fallo de la CLI se muestra y deja la vista lista para reintentar", async () => {
  const proc = fakeProcess();
  const h = harness({ listPorts: async () => ({ stdout: JSON.stringify({ version: 1, ports: [] }) }), spawn: () => proc, activeSource: () => "a.bas" });
  await tick();
  h.send({ command: "start", options: { port: "COM3", baud: 9600 } });
  proc.stderr.emit("data", "el puerto 'COM3' esta ocupado\n");
  proc.emit("close", 2);
  assert.ok(h.messages.some((m) => m.kind === "error" && /ocupado/.test(m.text)));
  assert.ok(h.messages.some((m) => m.kind === "error" && /código 2/.test(m.text)));
  assert.ok(h.messages.some((m) => m.state === "error"));
  assert.equal(h.api.isRunning(), false);
  h.send({ command: "send", text: "x" });
  assert.ok(h.messages.some((m) => /pulsa Iniciar/.test(m.text || "")));
  h.send({ command: "start", options: { baud: 9600 } });
  assert.ok(h.messages.some((m) => /Elige un puerto/.test(m.text || "")));
});

test("la reconexión refleja cuando el puerto se pierde y vuelve", async () => {
  const proc = fakeProcess();
  const h = harness({ listPorts: async () => ({ stdout: JSON.stringify({ version: 1, ports: [{ name: "COM3" }] }) }), spawn: () => proc, activeSource: () => undefined });
  await tick();
  h.send({ command: "start", options: { port: "COM3", baud: 115200, reconnect: true } });
  assert.equal(h.messages.at(-1).state, "waiting");
  proc.stdout.emit("data", `${JSON.stringify({ version: 1, type: "open", message: "COM3" })}\n`);
  assert.equal(h.messages.at(-1).state, "running");
  proc.stdout.emit("data", `${JSON.stringify({ version: 1, type: "closed", message: "desconectado" })}\n`);
  assert.equal(h.messages.at(-1).state, "waiting");
});

test("la CLI ausente se explica al listar los puertos", async () => {
  const h = harness({ listPorts: async () => ({ error: new Error("spawn pyxpic ENOENT"), stdout: "" }), spawn: () => fakeProcess(), activeSource: () => undefined });
  await tick();
  assert.match(h.view.webview.html, /No se encontró la CLI de PyxPic/);
});

test("createAssembler arma líneas con los trozos que llegan byte a byte y entiende CR, LF y CRLF", () => {
  const { createAssembler } = require("../media/serial-view");
  const hex = (text) => [...Buffer.from(text, "latin1")].map((b) => b.toString(16).padStart(2, "0")).join(" ");
  const a = createAssembler();
  // «Cancion 2\r\n» llegando de a un byte: nada se completa hasta el LF y la línea en curso se ve mientras tanto
  const lines = [];
  [..."Cancion 2\r\n"].forEach((ch, i) => {
    lines.push(...a.push(hex(ch), 10));
    if (i === 6) assert.equal(a.pending().text, "Cancion");
  });
  assert.deepEqual(lines.map((l) => l.text), ["Cancion 2"]);
  assert.equal(lines[0].hex.endsWith("0D 0A"), true);
  assert.equal(a.pending(), undefined);
  // varias líneas en un trozo, y un CR solo termina la línea cuando llega otro byte
  assert.deepEqual(a.push(hex("uno\ndos\r"), 20).map((l) => l.text), ["uno"]);
  assert.equal(a.pending().text, "dos");
  assert.deepEqual(a.push(hex("tres\n"), 30).map((l) => l.text), ["dos", "tres"]);
  // lo que no se imprime sale como \xHH; flush entrega lo pendiente
  assert.deepEqual(a.push("01 41", 40), []);
  assert.equal(a.pending().text, "\\x01A");
  assert.equal(a.flush().hex, "01 41");
  assert.equal(a.flush(), undefined);
  // una línea sin fin que crece se corta en el máximo
  assert.equal(createAssembler(4).push("41 41 41 41 41", 0).length, 1);
});

test("uartBits y wavePath dibujan la trama 8N1: inicio en 0, datos con el bit 0 primero y fin en 1", () => {
  const { uartBits, wavePath } = require("../media/serial-view");
  // 0x41 = 0100 0001: el bit 0 sale primero
  assert.deepEqual(uartBits(0x41).map((b) => b.level), [0, 1, 0, 0, 0, 0, 0, 1, 0, 1]);
  assert.deepEqual(uartBits(0x41).map((b) => b.label), ["S", "0", "1", "2", "3", "4", "5", "6", "7", "F"]);
  // paridad par de 0x41 (dos unos) = 0; impar = 1; dos bits de fin
  assert.equal(uartBits(0x41, { parity: "even" })[9].level, 0);
  assert.equal(uartBits(0x41, { parity: "odd" })[9].level, 1);
  assert.equal(uartBits(0x41, { stopBits: 2 }).length, 11);
  // la línea parte arriba (reposo), baja en el inicio y suma 10 bits de ancho por trama
  const { d, width } = wavePath([uartBits(0x41)], 10, 5, 25, 0);
  assert.equal(width, 100);
  assert.ok(d.startsWith("M0 5V25H10V5H20"));
  assert.equal(wavePath([], 10, 5, 25).width, 0);
});

test("buildArgs pasa bits de datos, paridad, parada y flujo solo si no son los de por omisión (8N1, sin flujo)", () => {
  assert.deepEqual(serial.buildArgs({ port: "COM3", baud: 9600, dataBits: 8, parity: "none", stopBits: 1, flow: "none" }), ["monitor", "--port", "COM3", "--baud", "9600", "--format", "jsonl"]);
  const args = serial.buildArgs({ port: "COM3", baud: 19200, dataBits: 7, parity: "even", stopBits: 2, flow: "rts" });
  for (const [flag, value] of [["--data-bits", "7"], ["--parity", "even"], ["--stop-bits", "2"], ["--flow", "rts"]]) assert.equal(args[args.indexOf(flag) + 1], value, flag);
  assert.ok(!serial.buildArgs({ sim: "a.bas", dataBits: 7, parity: "odd" }).includes("--parity"));
});
