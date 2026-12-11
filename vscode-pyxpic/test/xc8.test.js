"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFile, execFileSync } = require("node:child_process");
const xc8 = require("../xc8");
const asmfile = require("../asmfile");

const root = path.resolve(__dirname, "../..");
const binary = path.join(root, "target", "debug", process.platform === "win32" ? "pyxpic.exe" : "pyxpic");
const devices = path.join(root, "devices");

// Las pruebas con las herramientas de Microchip se omiten donde no estén instaladas (como en el CI).
const tools = xc8.findToolchain();
const dfp = xc8.findDfp("16F887");
const skip = !tools || !dfp ? "XC8 o su Device Family Pack no están instalados" : false;

const ASM = `PROCESSOR 16F887
#include <xc.inc>
CONFIG FOSC = INTRC_NOCLKOUT, WDTE = OFF, LVP = OFF
PSECT resetVec,class=CODE,delta=2
resetVec:
    goto main
PSECT code
main:
    BANKSEL TRISD
    clrf BANKMASK(TRISD)
    goto $
    END resetVec
`;

const temp = (name, text) => {
  const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic xc8 ")), name);
  fs.writeFileSync(file, text);
  return file;
};

test("reconoce los archivos, el PIC declarado y las opciones del enlazador", () => {
  assert.deepEqual(["a.c", "a.S", "a.s", "a.asm", "a.py"].map(xc8.kindOf), ["c", "asm", "asm", "asm", undefined]);
  assert.equal(xc8.declaredDevice("a.S", "  PROCESSOR 16f628a\n"), "16F628A");
  assert.equal(xc8.declaredDevice("a.c", "// PIC: PIC16F887\n"), "16F887");
  assert.equal(xc8.declaredDevice("a.c", "#include <xc.h>\n"), undefined);
  assert.deepEqual(xc8.linkerOptions(ASM), ["-Wl,-presetVec=0h"]);
  assert.deepEqual(xc8.linkerOptions(ASM.replace("delta=2", "delta=2, abs ; reset en 0")), []);
  assert.deepEqual(xc8.diagnostics("../x/bad.S:3:: error: (876) syntax error\n../bad.c:2:18: error: no x\n", "C:/p/bad.S"), [{ line: 2, column: 0, severity: "error", message: "(876) syntax error" }]);
  assert.ok(xc8.hasResetVector(":020000000528D1\n:00000001FF\n"));
  assert.ok(!xc8.hasResetVector(":080FF800031383168801FF2F8B\n:00000001FF\n"));
});

for (const name of ["luz.S", "luz.asm", "luz.s"]) {
  test(`PIC-AS ensambla ${name} y deja el código en el vector de reset`, { skip }, async () => {
    const file = temp(name, ASM);
    const result = await xc8.build({ file, text: ASM, device: "16F887", tools, dfp });
    assert.ok(result.ok, result.output);
    assert.equal(result.hex, path.join(path.dirname(file), "build", "luz.hex"));
    assert.deepEqual(result.warnings, []);
  });
}

test("XC8 compila C y deja su ensamblador en build/", { skip }, async () => {
  const text = "#include <xc.h>\n#pragma config FOSC = INTRC_NOCLKOUT, WDTE = OFF, LVP = OFF\nvoid main(void) { TRISD = 0; for (;;) RD0 = 1; }\n";
  const file = temp("main.c", text);
  const result = await xc8.build({ file, text, device: "16F887", tools, dfp });
  assert.ok(result.ok, result.output);
  assert.ok(fs.readFileSync(result.asm, "utf8").startsWith(asmfile.MARK));
});

test("un error de C llega con su línea", { skip }, async () => {
  const text = "#include <xc.h>\nvoid main(void) { x = 1; }\n";
  const file = temp("mal.c", text);
  const result = await xc8.build({ file, text, device: "16F887", tools, dfp });
  assert.ok(!result.ok);
  assert.equal(xc8.diagnostics(result.output, file)[0].line, 1);
});

for (const device of ["16F887", "16F876A", "16F628A"]) {
  test(`el .S generado para el ${device} lo ensambla PIC-AS con el mismo .hex`, { skip: !tools || !xc8.findDfp(device) ? "sin XC8 o DFP" : false }, async () => {
    const source = temp("blink.py", `from pyxpic.device import PIC${device}\nfrom pyxpic.periph.gpio import RB0\nfrom pyxpic.system.time import pause\n\n\ndef main() -> None:\n    RB0.output()\n    while True:\n        RB0.toggle()\n        pause(500)\n`);
    const hex = source.replace(/\.py$/, ".hex");
    execFileSync(binary, ["build", source, "-o", hex, "--devices-dir", devices], { cwd: root });
    const run = (args) => new Promise((resolve) => execFile(binary, args, { cwd: root }, (error, stdout, stderr) => resolve({ error, stdout, stderr })));
    const { file } = await asmfile.write(hex, device, run, devices);
    const text = fs.readFileSync(file, "utf8");
    assert.match(text, /#include <xc\.inc>/);
    assert.match(text, /CONFIG WDTE = /);
    const result = await xc8.build({ file, text, device, tools, dfp: xc8.findDfp(device) });
    assert.ok(result.ok, result.output);
    assert.doesNotMatch(result.output, /warning/, result.output);
    assert.equal(fs.readFileSync(result.hex, "utf8").replace(/\r/g, ""), fs.readFileSync(hex, "utf8").replace(/\r/g, ""));
  });
}

test("el DFP configurado puede ser un .atpack o una carpeta que lo contiene", async () => {
  const base = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic dfp "));
  const pack = path.join(base, "Microchip.X_DFP.1.0.0.atpack");
  fs.writeFileSync(pack, "");
  const store = path.join(base, "store");
  let extractions = 0;
  const unzip = async (_tool, _args, cwd) => {
    extractions += 1;
    const proc = path.join(cwd, "xc8", "pic", "include", "proc");
    fs.mkdirSync(proc, { recursive: true });
    fs.writeFileSync(path.join(proc, "pic16f887.h"), "");
    return {};
  };
  const expected = path.join(store, "Microchip.X_DFP.1.0.0", "xc8");
  assert.equal(await xc8.resolveDfp("16F887", pack, store, unzip), expected);
  assert.equal(await xc8.resolveDfp("16F887", base, store, unzip), expected);
  assert.equal(extractions, 1);
  assert.equal(xc8.findDfp("16F887", path.dirname(expected)), expected);
});

test("sin ajuste, un .atpack suelto de ~/.mchp_packs de la familia del chip se extrae y se usa", async () => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic home "));
  const packs = path.join(home, ".mchp_packs");
  fs.mkdirSync(packs);
  for (const name of ["Microchip.PIC10-12Fxxx_DFP.1.10.193.atpack", "Microchip.PIC10-12Fxxx_DFP.1.10.193 (1).atpack", "Microchip.PIC18Fxxxx_DFP.1.8.178.atpack"]) fs.writeFileSync(path.join(packs, name), "");
  const extracted = [];
  const unzip = async (_tool, args, cwd) => {
    extracted.push(path.basename(args[1]));
    const proc = path.join(cwd, "xc8", "pic", "include", "proc");
    fs.mkdirSync(proc, { recursive: true });
    fs.writeFileSync(path.join(proc, "pic12f675.h"), "");
    return {};
  };
  const store = path.join(home, "store");
  const dfp = await xc8.resolveDfp("12F675", undefined, store, unzip, home);
  assert.equal(dfp, path.join(store, "Microchip.PIC10-12Fxxx_DFP.1.10.193", "xc8"));
  assert.deepEqual(extracted, ["Microchip.PIC10-12Fxxx_DFP.1.10.193.atpack"]);
  assert.equal(await xc8.resolveDfp("16F887", undefined, store, unzip, home), undefined);
});

test("cada chip sabe de qué familia de DFP es y dónde bajarlo", () => {
  assert.equal(xc8.dfpFamily("12F675"), "PIC10-12Fxxx_DFP");
  assert.equal(xc8.dfpFamily("PIC16F887"), "PIC16Fxxx_DFP");
  assert.equal(xc8.dfpFamily("16F1829"), "PIC12-16F1xxx_DFP");
  assert.equal(xc8.dfpFamily("18F25K22"), "PIC18F-K_DFP");
  assert.match(xc8.DFP_DOWNLOAD_URL, /^https:\/\/packs\.download\.microchip\.com\//);
});

test("si el ajuste de DFP no conoce el chip se prueba ~/.mchp_packs", async () => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic home2 "));
  const packs = path.join(home, ".mchp_packs");
  const mine = path.join(home, "Microchip_DFP");
  fs.mkdirSync(packs);
  fs.mkdirSync(mine);
  fs.writeFileSync(path.join(mine, "Microchip.PIC16Fxxx_DFP.1.9.176.atpack"), "");
  fs.writeFileSync(path.join(packs, "Microchip.PIC10-12Fxxx_DFP.1.10.193.atpack"), "");
  fs.writeFileSync(path.join(packs, "Microchip.PIC16Fxxx_DFP.1.9.176.atpack"), "");
  const store = path.join(home, "store");
  const extracted = [];
  const unzip = async (_tool, args, cwd) => {
    const name = path.basename(args[1]);
    extracted.push(name);
    // cada pack solo trae los chips de su familia
    const header = name.includes("PIC10-12F") ? "pic12f675.h" : "pic16f887.h";
    const proc = path.join(cwd, "xc8", "pic", "include", "proc");
    fs.mkdirSync(proc, { recursive: true });
    fs.writeFileSync(path.join(proc, header), "");
    return {};
  };
  // el ajuste apunta a un lugar que solo tiene el PIC16Fxxx: el 12F675 sale de ~/.mchp_packs
  const dfp = await xc8.resolveDfp("12F675", mine, store, unzip, home);
  assert.equal(dfp, path.join(store, "Microchip.PIC10-12Fxxx_DFP.1.10.193", "xc8"));
  assert.equal(await xc8.resolveDfp("16F887", mine, store, unzip, home), path.join(store, "Microchip.PIC16Fxxx_DFP.1.9.176", "xc8"));
  // un chip que ningun pack conoce: undefined, sin error
  assert.equal(await xc8.resolveDfp("12F999", mine, store, unzip, home), undefined);
});

test("el selector de PIC ofrece también los Device Packs sin compilador propio", async () => {
  const project = require("../project");
  let shown;
  const vscode = { window: { showQuickPick: async (items) => { shown = items; return undefined; }, showErrorMessage() {} } };
  const device = (name, buildable) => ({ name, buildable, program_words: 1024, ram_bytes: 64, io_pins: 5, limits: null, clocks: [] });
  await project.chooseTarget(vscode, [device("PIC12F675", false), device("PIC16F887", true)], undefined);
  assert.deepEqual(shown.slice(0, 2).map((i) => i.label), ["PIC16F887", "PIC12F675"]);
  assert.ok(shown.at(-1).generate, "al final, la salida para un PIC que no está en la lista");
  assert.match(shown[1].detail, /XC8/);
});

test("el paso del reloj ofrece escribir otro y editar el Device Pack", async () => {
  const project = require("../project");
  const calls = [];
  let step = 0;
  const vscode = {
    window: {
      showQuickPick: async (items) => (++step === 1 ? items[0] : (calls.push(items.map((i) => i.label)), items.find((i) => i.custom))),
      showInputBox: async () => " Internal 4MHz ",
      showErrorMessage() {},
    },
    commands: { executeCommand: async () => {} },
  };
  const device = { name: "PIC12F675", buildable: false, program_words: 1024, ram_bytes: 64, io_pins: 5, limits: null, clocks: [{ label: "Cristal · 4 MHz", value: "Crystal 4MHz" }] };
  const chosen = await project.chooseTarget(vscode, [device], undefined);
  assert.deepEqual(chosen, { device: "PIC12F675", clock: "Internal 4MHz" });
  assert.equal(calls[0].length, 3, "el reloj de la lista, escribir otro y editar el pack");
});

test("editar un Device Pack lista sus JSON y ofrece crear oscillator.json si falta", async () => {
  const packs = require("../packs");
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "packs-"));
  fs.mkdirSync(path.join(dir, "pic12f675"));
  fs.writeFileSync(path.join(dir, "pic12f675", "device.json"), "{}");
  let listed;
  let opened;
  const vscode = {
    Uri: { file: (f) => ({ fsPath: f }) },
    window: {
      showQuickPick: async (items) => { listed = items; return items.find((i) => i.create); },
      showTextDocument: async (uri) => { opened = uri.fsPath; },
    },
  };
  await packs.editPack(vscode, dir, "PIC12F675");
  assert.ok(listed.some((i) => i.label === "device.json"));
  assert.match(opened, /oscillator\.json$/);
  assert.ok(fs.existsSync(opened), "se crea con un oscilador interno de partida");
  assert.deepEqual(packs.installed(dir), ["PIC12F675"]);
});

test("generar Device Packs usa el .atpack de ~/.mchp_packs y pide solo los PIC que faltan", async () => {
  const packs = require("../packs");
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "home-"));
  fs.mkdirSync(path.join(home, ".mchp_packs"));
  fs.writeFileSync(path.join(home, ".mchp_packs", "Microchip.PIC10-12Fxxx_DFP.1.0.atpack"), "");
  const devices = fs.mkdtempSync(path.join(os.tmpdir(), "devs-"));
  fs.writeFileSync(path.join(devices, "pack_from_dfp.py"), "");
  const runs = [];
  const run = async (args) => { runs.push(args); return { stdout: args.includes("--list") ? "PIC12F675\nPIC12F683\n" : "", stderr: "" }; };
  const vscode = {
    window: { showQuickPick: async (items) => items.filter((i) => i.label === "PIC12F683"), showInformationMessage: async () => undefined, showErrorMessage() {}, showWarningMessage: async () => undefined },
    commands: { executeCommand: async () => {} },
  };
  await packs.generatePacks(vscode, { devicesDir: devices, home, run });
  assert.equal(runs.length, 2);
  assert.ok(runs[0].includes("--list") && runs[0][1] === path.join(home, ".mchp_packs"));
  assert.deepEqual(runs[1].slice(2, 3), ["PIC12F683"]);
  assert.ok(!runs[1].includes("--force"));
});

test("una extracción de DFP vacía se rehace en vez de reutilizarse", async () => {
  const store = fs.mkdtempSync(path.join(os.tmpdir(), "dfp-vacio-"));
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "home-vacio-"));
  fs.mkdirSync(path.join(home, ".mchp_packs"));
  fs.writeFileSync(path.join(home, ".mchp_packs", "Microchip.PIC10-12Fxxx_DFP.1.0.atpack"), "");
  fs.mkdirSync(path.join(store, "Microchip.PIC10-12Fxxx_DFP.1.0")); // quedó vacía
  let extracted = 0;
  const run = async (_tool, args) => {
    extracted += 1;
    const partial = args[args.indexOf("-C") + 1] || args[args.indexOf("-d") + 1];
    fs.mkdirSync(path.join(partial, "xc8", "pic", "dat", "ini"), { recursive: true });
    fs.mkdirSync(path.join(partial, "edc"), { recursive: true });
    fs.writeFileSync(path.join(partial, "xc8", "pic", "dat", "ini", "pic12f675.ini"), "");
    return {};
  };
  await xc8.resolveDfp("12F675", undefined, store, run, home).catch(() => undefined);
  assert.ok(extracted >= 1, "se volvió a extraer");
});

test("generar Device Packs con el ejecutable de PyxPic usa `pyxpic device from-dfp`, sin Python", async () => {
  const packs = require("../packs");
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "home-"));
  fs.mkdirSync(path.join(home, ".mchp_packs"));
  fs.writeFileSync(path.join(home, ".mchp_packs", "Microchip.PIC10-12Fxxx_DFP.1.0.atpack"), "");
  // sin pack_from_dfp.py junto a los packs: con el ejecutable no hace falta
  const devices = fs.mkdtempSync(path.join(os.tmpdir(), "devs-"));
  const runs = [];
  const run = async (args) => { runs.push(args); return { stdout: args.includes("--list") ? "PIC12F675\nPIC12F683\n" : "", stderr: "" }; };
  const errors = [];
  const vscode = {
    window: { showQuickPick: async (items) => items.filter((i) => i.label === "PIC12F683"), showInformationMessage: async () => undefined, showErrorMessage: (m) => errors.push(m), showWarningMessage: async () => undefined },
    commands: { executeCommand: async () => {} },
  };
  await packs.generatePacks(vscode, { devicesDir: devices, home, run, executable: "pyxpic" });
  assert.deepEqual(errors, []);
  assert.equal(runs.length, 2);
  assert.deepEqual(runs[0].slice(0, 2), ["device", "from-dfp"]);
  assert.ok(runs[0].includes("--list") && runs[0][2] === path.join(home, ".mchp_packs"));
  assert.deepEqual(runs[1].slice(0, 4), ["device", "from-dfp", path.join(home, ".mchp_packs"), "PIC12F683"]);
  assert.deepEqual(runs[1].slice(4), ["--out", devices]);
});
