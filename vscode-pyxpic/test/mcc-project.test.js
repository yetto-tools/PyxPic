"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { buildChip } = require("../mcc/chip");
const P = require("../mcc/project");

const chip = (name) => buildChip(JSON.parse(fs.readFileSync(path.join(__dirname, "fixtures", "mcc", `${name}.json`), "utf8")));

test("asistente: proyecto nuevo en C con el configurador listo y XC8 como compilador", () => {
  const files = P.newProjectFiles({ chip: chip("pic16f877a"), name: "mi proyecto", language: "c", compiler: "xc8", clock: { source: "HS", hz: 20e6 } });
  for (const f of ["main.c", "pyxpic.toml", "pyxpic.mcc.json", "mcc_generated_files/mcc.c", ".vscode/settings.json"]) assert.ok(files[f], f);
  assert.match(files["pyxpic.toml"], /name = "mi_proyecto"/);
  assert.match(files["pyxpic.toml"], /sources = \["mcc_generated_files\/\*\.c"\]/);
  assert.match(files["mcc_generated_files/device_config.h"], /_XTAL_FREQ 20000000/);
  assert.equal(JSON.parse(files[".vscode/settings.json"])["pyxpic.cAsmCompiler"], "xc8");
  assert.equal(JSON.parse(files["pyxpic.mcc.json"]).system.clock.source, "HS");
});

test("asistente: ensamblador PIC-AS con los fusibles del PIC y Python con su bloque", () => {
  const asm = P.newProjectFiles({ chip: chip("pic16f628a"), name: "a", language: "asm", compiler: "pyxpic" });
  assert.match(asm["main.s"], /PROCESSOR 16F628A/);
  assert.match(asm["main.s"], /CONFIG FOSC = \w+, WDTE = OFF/);
  assert.equal(asm["pyxpic.mcc.json"], undefined, "el configurador no genera ensamblador");
  const py = P.newProjectFiles({ chip: chip("pic16f887"), name: "p", language: "python" });
  assert.match(py["main.py"], /from pyxpic\.device import PIC16F887/);
  assert.match(py["pyxpic.toml"], /\[target\.mcc\]/);
});

test("asistente: importar MPLAB X lee el PIC, el compilador y los fuentes", () => {
  const xml = `<?xml version="1.0" encoding="UTF-8"?>
<configurationDescriptor version="65">
  <logicalFolder name="root" displayName="root" projectFiles="true">
    <logicalFolder name="SourceFiles" displayName="Source Files" projectFiles="true">
      <itemPath>main.c</itemPath>
      <itemPath>mcc_generated_files\\mcc.c</itemPath>
      <itemPath>mcc_generated_files\\pin_manager.c</itemPath>
    </logicalFolder>
    <logicalFolder name="HeaderFiles" displayName="Header Files" projectFiles="true"><itemPath>mcc_generated_files/mcc.h</itemPath></logicalFolder>
  </logicalFolder>
  <confs>
    <conf name="default" type="2">
      <toolsSet><developmentServer>localhost</developmentServer><targetDevice>PIC16F877A</targetDevice><languageToolchain>XC8</languageToolchain><languageToolchainVersion>2.46</languageToolchainVersion></toolsSet>
    </conf>
  </confs>
</configurationDescriptor>`;
  const info = P.parseMplabX(xml);
  assert.equal(info.device, "PIC16F877A");
  assert.equal(info.toolchain, "XC8");
  assert.deepEqual(info.sources, ["main.c", "mcc_generated_files/mcc.c", "mcc_generated_files/pin_manager.c"]);
  assert.equal(info.mcc, true);
  const toml = P.importToml(info, "demo");
  assert.match(toml, /main = "main\.c"/);
  assert.match(toml, /sources = \["mcc_generated_files\/mcc\.c", "mcc_generated_files\/pin_manager\.c"\]/);
  assert.match(toml, /\[target\.mplab\]\ndevice = "16F877A"/);
});

test("asistente: relojes por PIC y proyecto desde .hex", () => {
  const c887 = P.clockChoices(chip("pic16f887"));
  assert.ok(c887.find((c) => c.value === "INTRC_NOCLKOUT").hz.includes(8e6));
  assert.ok(!P.clockChoices(chip("pic16f876a")).some((c) => c.kind === "internal"));
  assert.match(P.prebuiltFiles({ name: "x", device: "PIC16F628A", hexName: "a.hex" })["pyxpic.toml"], /device = "16F628A"/);
});
