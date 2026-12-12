"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { buildChip } = require("../mcc/chip");
const P = require("../mcc/project");

const { chip } = require("./mcc-helpers");

test("asistente: proyecto nuevo en C con el configurador listo y XC8 como compilador", () => {
  const files = P.newProjectFiles({ chip: chip("pic16f877a"), name: "mi proyecto", language: "c", compiler: "xc8", clock: { source: "HS", hz: 20e6 } });
  for (const f of ["main.c", "pyxpic.toml", "pyxpic.mcc.json", "drivers/system_init.c", ".vscode/settings.json"]) assert.ok(files[f], f);
  assert.match(files["pyxpic.toml"], /name = "mi_proyecto"/);
  assert.match(files["pyxpic.toml"], /sources = \["drivers\/\*\.c"\]/);
  assert.match(files["drivers/device_config.h"], /_XTAL_FREQ 20000000/);
  assert.equal(JSON.parse(files[".vscode/settings.json"])["pyxpic.cAsmCompiler"], "xc8");
  assert.equal(JSON.parse(files["pyxpic.mcc.json"]).system.clock.source, "HS");
});

test("asistente: ensamblador PIC-AS con los fusibles y mcc_initialize, y Python con su bloque", () => {
  const asm = P.newProjectFiles({ chip: chip("pic16f628a"), name: "a", language: "asm", compiler: "pyxpic" });
  assert.match(asm["main.s"], /PROCESSOR 16F628A/);
  assert.match(asm["main.s"], /CONFIG FOSC = \w+, WDTE = OFF/);
  assert.match(asm["main.s"], /call    mcc_initialize/);
  assert.ok(asm["pyxpic.mcc.json"], "el ensamblador también queda listo para el configurador");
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
  assert.match(toml, /\[target\.mplab\]\ndevice = "PIC16F877A"/);
});

test("asistente: relojes por PIC y proyecto desde .hex", () => {
  const c887 = P.clockChoices(chip("pic16f887"));
  assert.ok(c887.find((c) => c.value === "INTRC_NOCLKOUT").hz.includes(8e6));
  assert.ok(!P.clockChoices(chip("pic16f876a")).some((c) => c.kind === "internal"));
  assert.match(P.prebuiltFiles({ name: "x", device: "PIC16F628A", hexName: "a.hex" })["pyxpic.toml"], /device = "16F628A"/);
});

const E = require("../mcc/existing");
const S = require("../mcc/state");
const os = require("node:os");

test("proyecto existente: detecta el main de pyxpic.toml, su lenguaje y su PIC", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic-existing-"));
  try {
    fs.writeFileSync(path.join(dir, "pyxpic.toml"), '[project]\nmain = "blink.bas"\n');
    fs.writeFileSync(path.join(dir, "blink.bas"), "DEVICE PIC16F628A\nCLOCK INTERNAL\nmain:\n  TOGGLE B.5\n  GOTO main\n");
    assert.deepEqual(E.detectProject(dir), { main: "blink.bas", language: "basic", device: "PIC16F628A", toml: '[project]\nmain = "blink.bas"\n', sources: ["blink.bas"], exists: true });
    fs.writeFileSync(path.join(dir, "pyxpic.toml"), '[project]\nmain = "app.s"\n');
    fs.writeFileSync(path.join(dir, "app.s"), "PROCESSOR 16F876A\n#include <xc.inc>\n");
    assert.equal(E.detectProject(dir).device, "PIC16F876A");
    assert.equal(E.detectProject(dir).language, "asm");
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("proyecto existente: importa fusibles, reloj y patas que el código ya declara", () => {
  const c887 = chip("pic16f887");
  const s = S.newState(c887, { language: "c" });
  const imported = E.seed(c887, s, { language: "c", texts: { "main.c": "#pragma config FOSC = HS, WDTE = ON\n#pragma config LVP = ON\n#define _XTAL_FREQ 20000000UL\n" } });
  assert.equal(s.system.clock.source, "HS");
  assert.equal(s.system.clock.hz, 20e6);
  assert.equal(s.system.config.WDTE, "ON");
  assert.equal(s.system.config.LVP, "ON");
  assert.ok(imported.length >= 4);
  const py = S.newState(c887, { language: "python" });
  E.seed(c887, py, { language: "python", texts: { "main.py": "from pyxpic.device import PIC16F887\nCLOCK: Crystal\nFREQUENCY: 11.0592MHz\n\ndef main() -> None:\n    RD0.output()\n    RB0.value()\n" } });
  assert.equal(py.system.clock.source, "HS");
  assert.equal(py.system.clock.hz, 11059200);
  assert.deepEqual([py.pins.RD0.gpio, py.pins.RB0.gpio], ["out", "in"]);
  const c628 = chip("pic16f628a");
  const bas = S.newState(c628, { language: "basic" });
  E.seed(c628, bas, { language: "basic", texts: { "main.bas": "DEVICE PIC16F628A\nCLOCK INTERNAL\nHIGH B.5\nINPUT RA0\n" } });
  assert.equal(bas.system.clock.source, "INTOSCIO");
  assert.deepEqual([bas.pins.RB5.gpio, bas.pins.RA0.gpio], ["out", "in"]);
});

test("proyecto existente en C: comenta los fusibles repetidos y conecta main con SYSTEM_Initialize", () => {
  const main = '#include <xc.h>\n#pragma config FOSC = HS\n#define _XTAL_FREQ 20000000\n\nvoid main(void)\n{\n    TRISB = 0;\n}\n';
  const commented = E.commentDuplicates(main);
  assert.match(commented, /^\/\/ \[PyxPic Code Configurator\].*#pragma config FOSC = HS$/m);
  assert.equal(E.commentDuplicates(commented), undefined, "lo ya comentado no se vuelve a tocar");
  const { text, changes } = E.integrateC(commented);
  assert.match(text, /#include <xc\.h>\n#include "drivers\/system_init\.h"/);
  assert.match(text, /void main\(void\)\n\{\n    SYSTEM_Initialize\(\);\n    TRISB = 0;/);
  assert.equal(changes.length, 2);
  assert.equal(E.integrateC(text).changes.length, 0);
});

test("ensamblador existente: el bloque va después de xc.inc y comenta los CONFIG anteriores", () => {
  const gen = require("../mcc/gen");
  const c = chip("pic16f876a");
  const s = S.newState(c, { language: "asm" });
  S.addModule(s, c, "TMR0");
  const out = gen.generate(c, s, S.resolve(c, s), { main: "app.s" });
  const user = "PROCESSOR 16F876A\n#include <xc.inc>\nCONFIG FOSC = HS\nPSECT code\nmain:\n    goto main\n";
  const text = out.patch["app.s"](user);
  assert.match(text, /#include <xc\.inc>\n\n; PyxPic Code Configurator: inicio/);
  assert.match(text, /^; \[PyxPic Code Configurator\].*CONFIG FOSC = HS$/m);
  assert.match(text, /mcc_initialize:\n/);
  assert.equal((out.patch["app.s"](text).match(/PyxPic Code Configurator: inicio/g) || []).length, 1, "regenerar reemplaza el bloque");
});

test("Python existente: respeta el docstring y su @init_device llama a mcc_initialize()", () => {
  const gen = require("../mcc/gen");
  const c = chip("pic16f887");
  const s = S.newState(c, { language: "python" });
  S.addModule(s, c, "EUSART");
  const patch = gen.generate(c, s, S.resolve(c, s)).patch["main.py"];
  const user = '"""Mi programa."""\nfrom pyxpic.device import PIC16F887\nCLOCK: Internal\n\n\n@init_device\ndef configurar() -> None:\n    pass\n\n\ndef main() -> None:\n    pass\n';
  const once = patch(user);
  assert.ok(once.startsWith('"""Mi programa."""\n\n# PyxPic Code Configurator: inicio'));
  assert.equal((once.match(/@init_device/g) || []).length, 1);
  assert.match(once, /def configurar\(\) -> None:\n    mcc_initialize\(\)/);
  assert.equal(patch(once), once, "regenerar no cambia nada");
});

test("parseMplabX lee las carpetas lógicas y el árbol las muestra como MPLAB X", () => {
  const xml = `<configurationDescriptor><logicalFolder name="root" displayName="root" projectFiles="true">
    <logicalFolder name="HeaderFiles" displayName="Header Files" projectFiles="true"><itemPath>drivers/gpio.h</itemPath><itemPath>adc.h</itemPath></logicalFolder>
    <logicalFolder name="LinkerScript" displayName="Linker Files" projectFiles="true">
    </logicalFolder>
    <logicalFolder name="SourceFiles" displayName="Source Files" projectFiles="true"><itemPath>main.c</itemPath><itemPath>drivers\\adc.c</itemPath></logicalFolder>
  </logicalFolder><confs><conf name="default"><toolsSet><targetDevice>PIC16F876A</targetDevice><languageToolchain>XC8</languageToolchain><languageToolchainVersion>4.00</languageToolchainVersion></toolsSet></conf></confs></configurationDescriptor>`;
  const info = P.parseMplabX(xml);
  assert.deepEqual(info.folders.map((f) => [f.label, f.items]), [["Header Files", ["drivers/gpio.h", "adc.h"]], ["Linker Files", []], ["Source Files", ["main.c", "drivers/adc.c"]]]);
  const tree = require("../mplabtree").buildTree(info, "demo.X", (rel) => rel !== "adc.h");
  assert.equal(tree.description, "PIC16F876A · XC8 4.00");
  const [headers, linker, sources] = tree.children;
  assert.deepEqual(headers.children.map((n) => n.label), ["adc.h", "gpio.h"]);
  assert.equal(headers.children[0].missing, true);
  assert.deepEqual(linker.children, []);
  assert.deepEqual(sources.children.map((n) => n.rel), ["drivers/adc.c", "main.c"]);
});

test("el árbol de MPLAB X ofrece «Importar a PyxPic» solo si la carpeta aún no tiene pyxpic.toml", () => {
  const { buildTree } = require("../mplabtree");
  const info = { device: "PIC16F876A", folders: [{ name: "SourceFiles", label: "Source Files", items: ["main.c"], folders: [] }] };
  assert.equal(buildTree(info, "demo.X", () => true, false).children[0].command, "pyxpic.mcc.importMplab");
  assert.deepEqual(buildTree(info, "demo.X", () => true, true).children.map((n) => n.label), ["Source Files"]);
});
