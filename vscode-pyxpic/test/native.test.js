"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFile } = require("node:child_process");
const native = require("../native");

const root = path.resolve(__dirname, "../..");
const binary = path.join(root, "target", "debug", process.platform === "win32" ? "pyxpic.exe" : "pyxpic");
const skip = fs.existsSync(binary) ? false : "falta compilar la CLI (cargo build -p pyxpic-cli)";
const run = (args, cwd) => new Promise((resolve) => execFile(binary, args, { cwd }, (error, stdout, stderr) => resolve({ error, stdout: String(stdout), stderr: String(stderr) })));

test("la orden de C y de ensamblador usa la CLI de PyxPic, no XC8", () => {
  assert.deepEqual(native.command({ file: "a.c", text: "", device: "16F887", hex: "o.hex" }).args, ["build", "a.c", "-mcpu=16F887", "-o", "o.hex"]);
  const asm = native.command({ file: "a.s", text: "PSECT resetVec\n", device: "16F887", hex: "o.hex" }).args;
  assert.deepEqual(asm.slice(0, 2), ["asm", "a.s"]);
  assert.ok(asm.includes("-Wl,-presetVec=0h"));
});

test("lee los diagnosticos de la CLI con su causa", () => {
  const out = "C:/x/a.c:3:5: error[PYC2023]: malo\n  causa: porque\nC:/x/otro.c:1:1: error[X]: ajeno\n";
  assert.deepEqual(native.diagnostics(out, path.join("C:/x", "a.c")), [{ line: 2, column: 4, severity: "error", code: "PYC2023", message: "malo", cause: "porque" }]);
});

test("compila C y ensamblador de verdad sin XC8", { skip }, async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic-native-"));
  const extra = ["--devices-dir", path.join(root, "devices")];
  const c = path.join(dir, "led.c");
  fs.writeFileSync(c, "// PIC: 16F887\n#pragma config FOSC = INTRC_NOCLKOUT, WDTE = OFF\n#include <xc.h>\nvoid main(void){ TRISD = 0; for(;;){ PORTD ^= 1; } }\n");
  const built = await native.build({ file: c, text: fs.readFileSync(c, "utf8"), device: "16F887", extra }, run);
  assert.ok(built.ok, built.output);
  assert.match(fs.readFileSync(built.hex, "utf8"), /:00000001FF/);
  const s = path.join(dir, "led.s");
  fs.copyFileSync(path.join(root, "examples/asm/gpio/blink_rd0.s"), s);
  const asm = await native.build({ file: s, text: fs.readFileSync(s, "utf8"), device: "16F887", extra }, run);
  assert.ok(asm.ok, asm.output);
});

test("un .c de un proyecto con sources compila con --project y los errores se reparten por archivo", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic-proj-"));
  fs.mkdirSync(path.join(dir, "src"));
  fs.writeFileSync(path.join(dir, "pyxpic.toml"), '[project]\nmain = "src/main.c"\nsources = ["src/lib.c", "util/*.c"]\n');
  const main = path.join(dir, "src", "main.c");
  assert.equal(native.projectFor(main), path.join(dir, "pyxpic.toml"));
  assert.equal(native.projectFor(path.join(dir, "src", "lib.c")), path.join(dir, "pyxpic.toml"));
  assert.equal(native.projectFor(path.join(dir, "util", "uart.c")), path.join(dir, "pyxpic.toml"));
  assert.equal(native.projectFor(path.join(dir, "src", "otro.c")), undefined);
  assert.deepEqual(native.command({ file: main, text: "", device: "16F887", hex: "o.hex" }).args.slice(0, 4), ["build", main, "--project", path.join(dir, "pyxpic.toml")]);
  const out = "src/main.c:3:5: error[PYC2006]: x\n  causa: y\nsrc/lib.c:7:1: warning[PYC3001]: z\n";
  const byFile = native.diagnosticsByFile(out, dir);
  assert.equal(byFile.size, 2);
  assert.equal(byFile.get(path.join(dir, "src", "main.c"))[0].cause, "y");
  assert.equal(byFile.get(path.join(dir, "src", "lib.c"))[0].severity, "warning");
});
