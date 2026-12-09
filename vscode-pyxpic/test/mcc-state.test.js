"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const calc = require("../mcc/calc");
const { buildChip } = require("../mcc/chip");
const S = require("../mcc/state");
const G = require("../mcc/gen/c");

const { chip } = require("./mcc-helpers");
const close = (actual, expected, tolerance) => assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} no está cerca de ${expected}`);

test("calc: baudios como en las tablas del datasheet", () => {
  // DS39582 tabla 10-4: 9600 a 4 MHz con BRGH=1 -> SPBRG 25, +0,16 %
  const b4 = calc.baud(4e6, 9600);
  assert.deepEqual([b4.BRGH, b4.SPBRG], [1, 25]);
  close(b4.error, 0.0016, 0.0001);
  // 20 MHz, 9600: BRGH=1, SPBRG 129
  assert.equal(calc.baud(20e6, 9600).SPBRG, 129);
  // EUSART con BRG16 a 8 MHz y 115200: BRG16=1, BRGH=1, n=16 (+2,12 %)
  const b8 = calc.baud(8e6, 115200, { brg16: true });
  assert.deepEqual([b8.BRG16, b8.BRGH, b8.n], [1, 1, 16]);
  assert.ok(calc.baud(32768, 115200).failed);
});

test("calc: timers, PWM, ADC e I2C", () => {
  const t0 = calc.tmr0(4e6, { period: 1e-3 });
  assert.deepEqual([t0.prescaler, t0.PSA, t0.PS, t0.reload], [4, 0, 1, 6]);
  assert.equal(calc.tmr0(4e6, { period: 1 }).failed !== undefined, true);
  const t1 = calc.tmr1(4e6, { period: 0.1 });
  assert.deepEqual([t1.prescaler, t1.reload], [2, 65536 - 50000]);
  const t2 = calc.tmr2(4e6, { period: 1e-3 });
  close(t2.actual, 1e-3, 1e-9);
  // PWM 1 kHz a 4 MHz: prescaler 4, PR2 249, 10 bits; 50 % -> 500
  const p = calc.pwm(4e6, { frequency: 1000, duty: 50 });
  assert.deepEqual([p.prescaler, p.PR2, p.dutyValue], [4, 249, 500]);
  // ADC de 3 bits a 20 MHz: Fosc/32 da TAD 1,6 µs (el mínimo)
  assert.equal(calc.adcClocks(20e6, 3).recommended.label, "Fosc/32");
  assert.equal(calc.adcClocks(4e6, 2).recommended.label, "Fosc/8");
  assert.equal(calc.i2c(4e6, 100000).SSPADD, 9);
  assert.equal(calc.parseTime("250us"), 250e-6);
  assert.equal(calc.parseHz("32.768kHz"), 32768);
});

test("estado: PWM agrega TMR2 y comparte el CCP con la captura", () => {
  const c = chip("pic16f876a");
  const s = S.newState(c);
  assert.equal(S.addModule(s, c, "PWM1"), undefined);
  assert.ok(s.modules.TMR2, "PWM1 necesita TMR2");
  assert.match(S.addModule(s, c, "CCP1"), /mismo hardware/);
  assert.match(S.addModule(s, c, "SPI") || "", /^$/);
  assert.match(S.addModule(s, c, "I2C"), /mismo hardware/);
});

test("estado: OPTION_REG combina TMR0 y las pull-ups sin choques", () => {
  const c = chip("pic16f887");
  const s = S.newState(c);
  S.addModule(s, c, "TMR0");
  S.setValue(s, "PINS", "RB1.gpio", "in");
  S.setValue(s, "PINS", "RB1.wpu", true);
  const r = S.resolve(c, s);
  assert.ok(r.ok, JSON.stringify(r.messages));
  const opt = r.registers.OPTION_REG;
  assert.equal(opt.fieldValues.nRBPU, 0);
  assert.equal(opt.fieldValues.T0CS, 0);
  assert.deepEqual(opt.modules.sort(), ["PINS", "TMR0"]);
  assert.equal(r.registers.WPUB.value, 0b10);
  // las entradas analógicas quedan apagadas (ANSEL se resetea a 1)
  assert.equal(r.registers.ANSEL.value, 0);
  assert.equal(r.registers.ANSELH.value, 0);
});

test("estado: conflictos de patas y salidas en patas de solo entrada", () => {
  const c = chip("pic16f887");
  const s = S.newState(c);
  S.addModule(s, c, "EUSART");
  S.setValue(s, "PINS", "RC6.gpio", "out");
  S.setValue(s, "PINS", "RE3.gpio", "out");
  const r = S.resolve(c, s);
  assert.ok(r.messages.some((m) => /Conflicto en RC6/.test(m.text)));
  assert.ok(r.messages.some((m) => /RE3 solo puede ser entrada/.test(m.text)));
  assert.equal(r.ok, false);
});

test("estado: la tabla PCFG del 16F876A elige el valor con menos patas analógicas de más", () => {
  const c = chip("pic16f876a");
  const s = S.newState(c);
  S.addModule(s, c, "ADC");
  S.setValue(s, "ADC", "channels", [0]);
  let r = S.resolve(c, s);
  assert.equal(r.registers.ADCON1.fieldValues.PCFG, 14);
  S.setValue(s, "ADC", "channels", [0, 1, 4]);
  r = S.resolve(c, s);
  assert.equal(r.registers.ADCON1.fieldValues.PCFG, 2);
  // sin ADC todo PORTA es digital
  S.removeModule(s, "ADC");
  r = S.resolve(c, s);
  assert.equal(r.registers.ADCON1.fieldValues.PCFG, 6);
});

test("estado: el reloj interno del 16F887 escribe IRCF y fija FOSC", () => {
  const c = chip("pic16f887");
  const s = S.newState(c);
  assert.equal(s.system.clock.source, "INTRC_NOCLKOUT");
  assert.equal(s.system.clock.hz, 8e6);
  const r = S.resolve(c, s);
  assert.equal(r.registers.OSCCON.fieldValues.IRCF, 7);
  S.setValue(s, "SYSTEM", "clock.hz", 3e6);
  assert.ok(S.resolve(c, s).messages.some((m) => /no da 3 MHz/.test(m.text)));
});

test("generador C: archivos de MCC Classic sin huecos", () => {
  for (const [name, mods] of [["pic16f887", ["TMR0", "TMR1", "PWM1", "ADC", "EUSART", "I2C", "MEMORY", "EXT_INT", "CMP"]], ["pic16f876a", ["TMR2", "PWM2", "SPI", "VREF"]], ["pic16f628a", ["TMR0", "PWM1", "EUSART", "CMP", "MEMORY"]], ["pic12f675", ["TMR1", "ADC", "CMP", "MEMORY"]]]) {
    const c = chip(name);
    const s = S.newState(c);
    for (const m of mods) assert.equal(S.addModule(s, c, m), undefined, `${name} ${m}`);
    if (s.modules.TMR0) s.modules.TMR0.interrupt = true;
    if (s.modules.EUSART) s.modules.EUSART.interrupt = true;
    const r = S.resolve(c, s);
    const files = G.generate(c, s, r);
    for (const f of ["mcc.h", "mcc.c", "pin_manager.h", "pin_manager.c", "device_config.c", "interrupt_manager.h"]) assert.ok(files[`${G.DIR}/${f}`], `${name}: falta ${f}`);
    for (const [file, text] of Object.entries(files)) {
      assert.ok(!/undefined|NaN|\[object/.test(text), `${name} ${file} tiene un hueco:\n${text.split("\n").find((l) => /undefined|NaN|\[object/.test(l))}`);
      assert.ok(text.startsWith(`// PIC: ${c.device.replace(/^PIC/, "")}`), `${file} no declara el PIC`);
    }
    assert.match(files[`${G.DIR}/device_config.c`], /#pragma config FOSC = /);
  }
});

// Compila de verdad con el compilador de PyxPic si está construido (cargo build) y tiene el Device Pack.
const repo = path.join(__dirname, "..", "..");
const cli = path.join(repo, "target", "debug", process.platform === "win32" ? "pyxpic.exe" : "pyxpic");
test("generador C: PyxPic compila el proyecto generado", { skip: !fs.existsSync(cli) && "sin target/debug/pyxpic" }, () => {
  for (const [name, mods] of [["pic16f887", ["TMR0", "TMR1", "PWM1", "ADC", "EUSART", "I2C", "MEMORY", "EXT_INT"]], ["pic16f876a", ["TMR0", "PWM1", "PWM2", "ADC", "EUSART", "I2C", "MEMORY"]], ["pic16f628a", ["TMR0", "TMR2", "PWM1", "EUSART", "CMP", "MEMORY", "EXT_INT"]]]) {
    const c = chip(name);
    const s = S.newState(c);
    for (const m of mods) S.addModule(s, c, m);
    if (s.modules.TMR0) s.modules.TMR0.interrupt = true;
    if (s.modules.EUSART) s.modules.EUSART.interrupt = true;
    S.setValue(s, "PINS", "RB5.gpio", "out");
    S.setValue(s, "PINS", "RB5.name", "LED");
    const r = S.resolve(c, s);
    assert.ok(r.ok, `${name}: ${JSON.stringify(r.messages.filter((m) => m.level === "error"))}`);
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic-mcc-"));
    try {
      for (const [file, text] of Object.entries(G.generate(c, s, r))) {
        fs.mkdirSync(path.dirname(path.join(dir, file)), { recursive: true });
        fs.writeFileSync(path.join(dir, file), text);
      }
      fs.writeFileSync(path.join(dir, "main.c"), G.mainTemplate(c, r).replace("// agrega aquí el código de la aplicación", "LED_Toggle();"));
      fs.writeFileSync(path.join(dir, "pyxpic.toml"), '[project]\nmain = "main.c"\nsources = ["mcc_generated_files/*.c"]\n');
      execFileSync(cli, ["build", "main.c", "--devices-dir", path.join(repo, "devices"), "-o", "out.hex"], { cwd: dir, stdio: "pipe" });
      assert.ok(fs.existsSync(path.join(dir, "out.hex")), name);
    } catch (error) {
      assert.fail(`${name}: ${error.stdout || ""}${error.stderr || error.message}`);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
});

test("vista: grid, encapsulado y tabla de patas marcan el conflicto; tomlWithSources agrega los fuentes", () => {
  const { buildView } = require("../mcc/view");
  const { tomlWithSources } = require("../mcc/panel");
  const c = chip("pic16f887");
  const s = S.newState(c);
  S.addModule(s, c, "EUSART");
  S.setValue(s, "PINS", "RC6.gpio", "out");
  S.setValue(s, "PINS", "RB0.gpio", "out");
  const v = buildView(c, s, S.resolve(c, s), "EUSART");
  assert.equal(v.composer.title, "EUSART");
  assert.deepEqual(v.grid.ports.map((p) => p.id), ["A", "B", "C", "D", "E"]);
  assert.equal(v.grid.rows.find((r) => r.fn === "TX").cells.RC6, "conflict");
  assert.equal(v.package.pins.find((p) => p.name === "RC6").state, "conflict");
  assert.equal(v.pinTable.find((r) => r.pin === "RB0").gpio, "out");
  assert.ok(v.resources.device.some((g) => g.items.some((i) => i.id === "EUSART" && i.added)));
  assert.equal(tomlWithSources(undefined, "demo", "main.c"), '[project]\nname = "demo"\nmain = "main.c"\nsources = ["mcc_generated_files/*.c"]\n');
  assert.equal(tomlWithSources('[project]\nmain = "main.c"\nsources = ["lib.c"]\n'), '[project]\nmain = "main.c"\nsources = ["lib.c", "mcc_generated_files/*.c"]\n');
  assert.equal(tomlWithSources('[project]\nmain = "main.c"\n'), '[project]\nmain = "main.c"\nsources = ["mcc_generated_files/*.c"]\n');
  assert.equal(tomlWithSources('sources = ["mcc_generated_files/*.c"]'), undefined);
});

test("generadores Python y BASIC: SDK en el 16F887, registros en el resto, bloque entre marcas", () => {
  const gen = require("../mcc/gen");
  const c = chip("pic16f887");
  const s = S.newState(c, { language: "python" });
  S.addModule(s, c, "TMR0");
  S.addModule(s, c, "EUSART");
  S.setValue(s, "PINS", "RB0.gpio", "out");
  const out = gen.generate(c, s, S.resolve(c, s));
  const py = out.patch["main.py"](undefined);
  assert.match(py, /from pyxpic\.device import PIC16F887/);
  assert.match(py, /TMR0\.start\(prescaler=\d+, source=INTERNAL\)/);
  assert.match(py, /UART\.start\(baud=9600\)/);
  assert.match(py, /RB0\.output\(\)/);
  // regenerar respeta el código del usuario y quita las declaraciones repetidas de un main sin marcas
  const user = `${py}\n# mío\n`;
  assert.ok(out.patch["main.py"](user).endsWith("# mío\n"));
  const plain = out.patch["main.py"]('from pyxpic.device import PIC16F887\nCLOCK: Internal\n\ndef main() -> None:\n    pass\n');
  assert.equal(plain.match(/from pyxpic\.device/g).length, 1);
  assert.match(out.patch["pyxpic.toml"](undefined, "demo"), /\[target\.mcc\]\nconfig = \{ WDTE = "OFF"/);
  // en el 16F876A el SDK no tiene timers: TMR0 va por registros
  const c876 = chip("pic16f876a");
  const s876 = S.newState(c876, { language: "basic" });
  S.addModule(s876, c876, "TMR0");
  S.setValue(s876, "PINS", "RB5.gpio", "out");
  S.setValue(s876, "PINS", "RB5.name", "LED");
  const bas = gen.generate(c876, s876, S.resolve(c876, s876)).patch["main.bas"](undefined);
  assert.match(bas, /DEVICE PIC16F876A/);
  assert.match(bas, /SYMBOL LED = B\.5/);
  assert.match(bas, /OPTION_REG\.write \$/);
  assert.doesNotMatch(bas, /TMR0\.start/);
});

test("generadores Python y BASIC: PyxPic compila lo generado", { skip: !fs.existsSync(cli) && "sin target/debug/pyxpic" }, () => {
  const gen = require("../mcc/gen");
  for (const [name, language, mods] of [["pic16f887", "python", ["TMR0", "PWM1", "ADC", "EUSART", "I2C"]], ["pic16f887", "basic", ["TMR0", "PWM1", "ADC", "EUSART"]], ["pic16f876a", "python", ["TMR1", "PWM2", "ADC", "EUSART", "I2C"]], ["pic16f628a", "basic", ["TMR0", "PWM1", "EUSART"]]]) {
    const c = chip(name);
    const s = S.newState(c, { language });
    for (const m of mods) S.addModule(s, c, m);
    if (s.modules.TMR0) s.modules.TMR0.interrupt = true;
    S.setValue(s, "PINS", "RB5.gpio", "out");
    const out = gen.generate(c, s, S.resolve(c, s));
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic-mcc-"));
    try {
      for (const [rel, patch] of Object.entries(out.patch)) fs.writeFileSync(path.join(dir, rel), patch(undefined, "demo"));
      execFileSync(cli, ["build", out.main, "--devices-dir", path.join(repo, "devices"), "-o", "out.hex"], { cwd: dir, stdio: "pipe" });
      assert.ok(fs.existsSync(path.join(dir, "out.hex")), `${name} ${language}`);
    } catch (error) {
      assert.fail(`${name} ${language}: ${error.stdout || ""}${error.stderr || error.message}`);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
});

test("reloj: los límites salen del Device Pack (datasheet), no se inventan", () => {
  // 16F876A: DS39582C tabla 17-3, XT de 100 kHz a 4 MHz y el PIC hasta 20 MHz
  const c876 = chip("pic16f876a");
  const s = S.newState(c876);
  S.setValue(s, "SYSTEM", "clock.hz", 20e6);
  const err = S.resolve(c876, s).messages.find((m) => m.level === "error");
  assert.match(err.text, /fuera del rango seguro del modo XT: de 100 kHz a 4 MHz \(DS39582C tabla 17-3/);
  assert.match(err.text, /Usa HS/);
  S.setValue(s, "SYSTEM", "clock.source", "HS");
  assert.equal(S.SYSTEM.fitClock(c876, s.system), undefined, "20 MHz cabe en HS");
  S.setValue(s, "SYSTEM", "clock.source", "XT");
  assert.equal(S.SYSTEM.fitClock(c876, s.system), "4 MHz");
  const hz = S.SYSTEM.form(c876, s.system).find((f) => f.key === "clock.hz");
  assert.ok(hz.options.every((o) => o.value >= 100e3 && o.value <= 4e6), "solo frecuencias de XT");
  assert.equal(hz.type, "freq");
  assert.match(hz.hint, /Rango seguro XT: 100 kHz – 4 MHz · DS39582C tabla 17-3, p.182/);
  // 16F877A sin Device Pack de PyxPic: el .atpack no trae límites y se dice
  const c877 = chip("pic16f877a", { withPack: false });
  assert.equal(c877.blocks.osc.limits, undefined);
  const s877 = S.newState(c877);
  assert.ok(S.resolve(c877, s877).messages.some((m) => /Sin límites de frecuencia para PIC16F877A: el \.atpack no los trae/.test(m.text)));
  // 12F675: su Device Pack generado avisa que son valores típicos
  const c675 = chip("pic12f675");
  const s675 = S.newState(c675);
  S.setValue(s675, "SYSTEM", "clock.source", "XT");
  assert.ok(S.resolve(c675, s675).messages.some((m) => /típicos, sin confirmar/.test(m.text)));
  // sin Device Pack tampoco se inventan las frecuencias del oscilador interno
  assert.equal(chip("pic16f887", { withPack: false }).blocks.osc.internal.kind, "unknown");
});

test("reloj: cada modo lista todas sus frecuencias y se comprueban VDD, BOR y capacitores del datasheet", () => {
  const c = chip("pic16f876a");
  const s = S.newState(c);
  S.setValue(s, "SYSTEM", "clock.source", "HS");
  S.setValue(s, "SYSTEM", "clock.hz", 20e6);
  // HS del 16F876A: de 4 a 20 MHz, todas las comerciales, no solo el máximo
  const options = S.SYSTEM.form(c, s.system).find((f) => f.key === "clock.hz").options.map((o) => o.value);
  for (const hz of [4e6, 8e6, 10e6, 11059200, 16e6, 20e6]) assert.ok(options.includes(hz), String(hz));
  assert.ok(options.every((hz) => hz >= 4e6 && hz <= 20e6));
  // BOREN = ON por omisión: D001A garantiza hasta 14 MHz
  let r = S.resolve(c, s);
  assert.ok(r.messages.some((m) => m.level === "warning" && /Con BOREN = ON el datasheet garantiza hasta 14 MHz y estás a 20 MHz.*\(D001A, p\.175\)/.test(m.text)));
  const caps = r.results.SYSTEM.info.find((i) => i.label === "Capacitores con cristal");
  assert.deepEqual([caps.group, caps.value, caps.detail, caps.source], ["Componentes externos", "C1 = C2 = 15–33 pF", "HS 20 MHz", "Tabla 14-2 · p.146"]);
  S.setValue(s, "SYSTEM", "config.BOREN", "OFF");
  r = S.resolve(c, s);
  assert.ok(!r.messages.some((m) => /D001A/.test(m.text)));
  // D001: 4,0 a 5,5 V
  S.setValue(s, "SYSTEM", "clock.vdd", 3.3);
  assert.ok(S.resolve(c, s).messages.some((m) => m.level === "error" && /entre 4.0 y 5.5 V \(D001,/.test(m.text)));
  // reloj externo en OSC1 con HS (figura 14-2): OSC2 abierta y sin capacitores
  S.setValue(s, "SYSTEM", "clock.vdd", 5);
  S.setValue(s, "SYSTEM", "clock.external", true);
  r = S.resolve(c, s);
  assert.ok(r.results.SYSTEM.info.some((i) => i.label === "Reloj externo en OSC1" && i.source === "Figura 14-2 · p.145"));
  assert.ok(!r.results.SYSTEM.info.some((i) => /Capacitores/.test(i.label)));
});

test("PIC18F: VDD a la Fosc tras el PLL, VBOR por BORV y BOR apagado (datasheet.json de PIC18)", () => {
  const c = chip("pic18f4550");
  const s = S.newState(c);
  // un proyecto nuevo ya abre con el BORV seguro, sin avisos de VBOR
  assert.equal(s.system.config.BORV, "1");
  assert.ok(!S.resolve(c, s).messages.some((m) => /VBOR|BORV/.test(m.text)));
  S.resetAll(s, c);
  // el BORV de fábrica (11: 2,05 V) es solo para PIC18LF; Restablecer elige 01 (4,33 V típico) y no deja avisos
  assert.equal(s.system.config.BORV, "1");
  assert.ok(!S.resolve(c, s).messages.some((m) => m.level !== "info"));
  // cristal de 20 MHz → PLL 96 MHz → CPUDIV 2: se comprueba a 48 MHz (figura 28-1: 4,2-5,5 V hasta 48 MHz)
  S.setValue(s, "SYSTEM", "clock.source", "HSPLL_HS");
  S.setValue(s, "SYSTEM", "clock.hz", 20e6);
  S.SYSTEM.fitClock(c, s.system);
  s.system.config.CPUDIV = "OSC1_PLL2";
  let r = S.resolve(c, s);
  const vddInfo = r.results.SYSTEM.info.find((i) => /^VDD a /.test(i.label));
  assert.deepEqual([vddInfo.label, vddInfo.value, vddInfo.source], ["VDD a 48 MHz", "4.2–5.5 V", "D001 · p.369"]);
  assert.ok(!r.messages.some((m) => m.level === "error"));
  S.setValue(s, "SYSTEM", "clock.vdd", 3.3);
  assert.ok(S.resolve(c, s).messages.some((m) => m.level === "error" && /entre 4.2 y 5.5 V \(D001, p\.369/.test(m.text)));
  S.setValue(s, "SYSTEM", "clock.vdd", 5);
  // cada BORV con su fila de D005
  const vborOf = () => S.resolve(c, s).results.SYSTEM.info.find((i) => /VBOR/.test(i.label));
  s.system.config.BORV = "0";
  assert.equal(vborOf().value, "4.59 V típico");
  s.system.config.BORV = "2";
  assert.equal(vborOf().value, "2.79 V típico");
  assert.ok(S.resolve(c, s).messages.some((m) => m.level === "warning" && /por debajo del VDD mínimo de PIC18F4550 \(4.2 V\)/.test(m.text)));
  // el campo es BOR (no BOREN) en el 18F4550: apagado no hay VBOR ni avisos de BOR
  s.system.config.BOR = "OFF";
  assert.equal(vborOf(), undefined);
  assert.ok(!S.resolve(c, s).messages.some((m) => /VBOR|BORV/.test(m.text)));
  // 18F452: BORV con nombre de voltaje (20/27/42/45); 1x es N/A en PIC18F (fuera de su rango de operación)
  const old = chip("pic18f452");
  const t = S.newState(old);
  t.system.config.BOR = "ON";
  t.system.config.BORV = "27";
  assert.ok(S.resolve(old, t).messages.some((m) => m.level === "warning" && /BORV = 27 el datasheet no especifica el VBOR/.test(m.text)));
  t.system.config.BORV = "42";
  assert.equal(S.resolve(old, t).results.SYSTEM.info.find((i) => /VBOR/.test(i.label)).value, "4.16–4.5 V");
});

test("menú de la pata: GPIO y cada función de la pata con el módulo que la usa", () => {
  const { buildView } = require("../mcc/view");
  const c = chip("pic16f876a");
  const s = S.newState(c);
  S.addModule(s, c, "PWM1");
  const pins = buildView(c, s, S.resolve(c, s)).package.pins;
  const labels = (n) => pins.find((p) => p.name === n).options.map((o) => o.label);
  assert.ok(labels("RC2").some((l) => /CCP1 en uso por PWM1/.test(l)));
  assert.ok(labels("RA0").some((l) => /Usar como AN0 → ADC/.test(l)));
  assert.ok(labels("RC6").some((l) => /Usar como TX → USART/.test(l)));
  assert.ok(labels("RC3").some((l) => /SCL → I2C/.test(l)) && labels("RC3").some((l) => /SCK → SPI/.test(l)));
  assert.ok(labels("MCLR").some((l) => /MCLR/.test(l)));
  assert.ok(labels("RB3").some((l) => /PGM → programación en bajo voltaje/.test(l)));
  assert.deepEqual(pins.find((p) => p.name === "RA4").options.find((o) => /T0CKI/.test(o.label)).action, { kind: "module", id: "TMR0", set: { clock: "t0cki" } });
});

test("restablecer: un módulo vuelve a sus valores y todo queda sin errores del datasheet", () => {
  const c = chip("pic16f876a");
  const s = S.newState(c);
  S.addModule(s, c, "EUSART");
  S.setValue(s, "EUSART", "baud", 115200);
  S.setValue(s, "PINS", "RB0.gpio", "out");
  S.setValue(s, "SYSTEM", "clock.source", "HS");
  S.setValue(s, "SYSTEM", "clock.hz", 20e6);
  S.resetModule(s, c, "EUSART");
  assert.equal(s.modules.EUSART.baud, 9600);
  s.generated = { "mcc_generated_files/mcc.c": "abc" };
  S.resetAll(s, c);
  assert.deepEqual([s.modules, s.pins, s.language, s.generated], [{}, {}, "c", { "mcc_generated_files/mcc.c": "abc" }]);
  assert.ok(!S.resolve(c, s).messages.some((m) => m.level !== "info"), "el valor por omisión no tiene errores ni avisos");
  // a 20 MHz con HS, lo seguro apaga BOR (D001A: con BOR, hasta 14 MHz)
  // si una condición del datasheet no admite la frecuencia por omisión (aquí, BOR hasta 1 MHz), lo seguro la apaga
  const strict = { ...c, datasheet: { ...c.datasheet, supply: [...c.datasheet.supply, { param: "X", page: 1, vdd_min: 4, vdd_max: 5.5, fmax_hz: 1e6, when: { BOREN: "ON" } }] } };
  assert.equal(S.safeSystem(strict).config.BOREN, "OFF");
  assert.equal(S.safeSystem(c).config.BOREN, "ON", "a 4 MHz BOR se queda como viene");
});

test("dejar de usar una pata: GPIO, canal del ADC, periférico y funciones del sistema", () => {
  const { buildView } = require("../mcc/view");
  const c = chip("pic16f876a");
  const s = S.newState(c);
  S.setValue(s, "PINS", "RB0.gpio", "out");
  S.setValue(s, "PINS", "RB0.name", "LED");
  S.addModule(s, c, "ADC");
  S.setValue(s, "ADC", "channels", [0, 1]);
  S.addModule(s, c, "PWM1");
  S.setValue(s, "SYSTEM", "config.LVP", "ON");
  let left = S.freePin(s, c, "RB0");
  assert.equal(s.pins.RB0, undefined, "se borran el GPIO y el nombre");
  assert.deepEqual(left, { modules: [], system: [] });
  S.freePin(s, c, "RA0");
  assert.deepEqual(s.modules.ADC.channels, [1]);
  left = S.freePin(s, c, "RC2");
  assert.deepEqual(left.modules, ["PWM1"], "un periférico solo se quita si se confirma");
  assert.ok(s.modules.PWM1);
  const options = (pin) => buildView(c, s, S.resolve(c, s)).package.pins.find((p) => p.name === pin).options;
  assert.ok(options("RC2").some((o) => o.label === "Quitar PWM1 (libera RC2)"));
  assert.ok(options("RB3").some((o) => /LVP = OFF/.test(o.label)));
  assert.ok(options("OSC1").some((o) => /no tiene oscilador interno/.test(o.label)), "el 16F876A no tiene interno");
});

test("16F887: el VDD mínimo depende de la frecuencia (figura 17-1, D001-D001D) y VBOR del BOR4V", () => {
  const c = chip("pic16f887");
  const check = (source, hz, vdd, config = {}) => {
    const s = S.newState(c);
    s.system.clock = { source, hz, vdd };
    Object.assign(s.system.config, config);
    return S.resolve(c, s);
  };
  assert.ok(check("HS", 20e6, 3.3).messages.some((m) => m.level === "error" && /entre 4.5 y 5.5 V \(D001D/.test(m.text)));
  assert.ok(!check("HS", 20e6, 5).messages.some((m) => m.level === "error"));
  assert.ok(check("HS", 8e6, 2.5).messages.some((m) => m.level === "error" && /entre 3.0 y 5.5 V \(D001C/.test(m.text)), "con cristal a 8 MHz pide 3.0 V");
  assert.ok(!check("INTRC_NOCLKOUT", 8e6, 2.5, { BOR4V: "BOR21V" }).messages.some((m) => m.level !== "info"), "con HFINTOSC a 8 MHz bastan 2.0 V");
  const vbor = (cfg) => check("INTRC_NOCLKOUT", 8e6, 5, cfg).results.SYSTEM.info.find((i) => /VBOR/.test(i.label));
  assert.equal(vbor({ BOR4V: "BOR40V" }).value, "4.0 V típico");
  assert.equal(vbor({ BOR4V: "BOR21V" }).value, "2.0–2.2 V");
  assert.ok(check("INTRC_NOCLKOUT", 8e6, 3.3, { BOR4V: "BOR40V" }).messages.some((m) => /puede quedarse reiniciando/.test(m.text)));
});

test("analógico: filas de la Grid View para comparadores, CVREF y VREF del ADC; DAC solo donde existe", () => {
  const { buildView } = require("../mcc/view");
  const G = require("../mcc/gen/c");
  const c = chip("pic16f887");
  const s = S.newState(c);
  for (const m of ["ADC", "CMP", "VREF"]) S.addModule(s, c, m);
  const rows = () => buildView(c, s, S.resolve(c, s)).grid.rows;
  const fns = rows().map((r) => `${r.module}:${r.fn}`);
  for (const f of ["ADC:VREF+", "ADC:VREF−", "CMP:C1 IN−", "CMP:C1 IN+", "CMP:C1OUT", "CMP:C2 IN−", "VREF:CVREF"]) assert.ok(fns.includes(f), f);
  // elegir C12IN2- (RB3) para C1 desde la Grid View
  const inMinus = rows().find((r) => r.fn === "C1 IN−");
  const pin = c.pinFor("C12IN2-").name;
  for (const [k, v] of Object.entries(inMinus.cellActions[pin].values)) S.setValue(s, inMinus.cellActions[pin].target, k, v);
  assert.equal(s.modules.CMP.c1ch, 2);
  assert.equal(rows().find((r) => r.fn === "C1 IN−").cells[pin], "selected");
  // el DAC solo aparece en los PIC que lo tienen (12F752 sí, 16F887 no, 16F753 sin soporte por su DACR en dos registros)
  assert.ok(!S.catalogFor(c).some((m) => m.id === "DAC"));
  const c752 = chip("pic12f752");
  assert.deepEqual(c752.blocks.gpio.ports.map((p) => p.pins.length), [6], "las patas del 12F752 se reconocen aunque el EDC ponga ICSPCLK primero");
  assert.equal(c752.blocks.osc.sources.find((x) => x.value === "INT").kind, "internal");
  const s752 = S.newState(c752);
  assert.equal(S.addModule(s752, c752, "DAC"), undefined);
  s752.modules.DAC.output = true;
  const r = S.resolve(c752, s752);
  assert.ok(!r.messages.some((m) => m.level === "error"), JSON.stringify(r.messages));
  const dac = G.generate(c752, s752, r)["mcc_generated_files/dac.c"];
  assert.match(dac, /DACCON0 = 0xA0;/);
  assert.match(dac, /void DAC_SetOutput\(uint8_t inputData\)/);
  assert.ok(require("../mcc/chip").deviceResources(chip("pic16f753")).find((x) => x.id === "DAC").unsupported);
});

test("el panel del configurador no depende de style=\"\" en el HTML: su CSP (style-src sin unsafe-inline) los ignora", () => {
  const fs = require("node:fs");
  const path = require("node:path");
  const js = fs.readFileSync(path.join(__dirname, "..", "media", "mcc.js"), "utf8");
  // --n (patas por lado) y el punto de la pata 1 los aplica applyQuadStyles(); --rows del PDIP funciona sin él
  const inline = [...js.matchAll(/(?<![\w-])style="([^"]+)"/g)].map((m) => m[1]).filter((s) => !/^--rows:/.test(s));
  assert.deepEqual(inline, []);
  assert.match(js, /function applyQuadStyles\(\)/);
  const panel = fs.readFileSync(path.join(__dirname, "..", "mcc", "panel.js"), "utf8");
  assert.ok(/style-src \$\{webview\.cspSource\};/.test(panel), "si la CSP cambia, revisa este supuesto");
});
