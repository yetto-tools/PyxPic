"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFile, execFileSync } = require("node:child_process");
const asmfile = require("../asmfile");

const root = path.resolve(__dirname, "../..");
const binary = path.join(root, "target", "debug", process.platform === "win32" ? "pyxpic.exe" : "pyxpic");
const devices = path.join(root, "devices");
const run = (args) => new Promise((resolve) => execFile(binary, args, { cwd: root }, (error, stdout, stderr) => resolve({ error, stdout, stderr })));

function build() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic asm "));
  const source = path.join(dir, "blink.py");
  const hex = path.join(dir, "blink.hex");
  fs.copyFileSync(path.join(root, "examples", "python", "gpio", "blink.py"), source);
  const stdout = execFileSync(binary, ["build", source, "-o", hex, "--devices-dir", devices], { cwd: root, encoding: "utf8" });
  return { dir, hex, stdout };
}

test("el .S se genera junto al .hex y al ensamblarlo sale el mismo .hex", async () => {
  const { dir, hex, stdout } = build();
  const result = await asmfile.write(hex, asmfile.builtDevice(stdout), run, devices);
  assert.equal(result.file, path.join(dir, "blink.S"));
  assert.ok(fs.readFileSync(result.file, "utf8").startsWith(asmfile.MARK));
  const again = path.join(dir, "again.hex");
  execFileSync(binary, ["asm", result.file, "-o", again, "--devices-dir", devices], { cwd: root });
  assert.equal(fs.readFileSync(again, "utf8"), fs.readFileSync(hex, "utf8"));
  // volver a compilar sustituye el .S propio
  assert.ok((await asmfile.write(hex, "16F887", run, devices)).file);
});

test("un .S escrito a mano no se sobrescribe", async () => {
  const { dir, hex } = build();
  const manual = path.join(dir, "blink.S");
  fs.writeFileSync(manual, "; mi ensamblador\n");
  const result = await asmfile.write(hex, "16F887", run, devices);
  assert.match(result.reason, /no se sobrescribe/);
  assert.equal(fs.readFileSync(manual, "utf8"), "; mi ensamblador\n");
});
