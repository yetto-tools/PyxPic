"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const edc = require("../mcc/edc");
const { buildChip, deviceResources } = require("../mcc/chip");

const fixture = (name) => JSON.parse(fs.readFileSync(path.join(__dirname, "fixtures", "mcc", `${name}.json`), "utf8"));
const pyxpicPins = (name) => {
  const file = path.join(__dirname, "..", "..", "devices", name, "pins.json");
  return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, "utf8")) : undefined;
};
const { chip } = require("./mcc-helpers");

const MINI = `<?xml version="1.0"?>
<edc:PIC xmlns:edc="http://crownking/edc" edc:arch="16xxxx" edc:name="PIC16FTEST">
  <edc:Power><edc:VDD edc:minvoltage="2.000" edc:maxvoltage="5.500"/></edc:Power>
  <edc:ProgramSpace><edc:CodeSector edc:beginaddr="0x0" edc:endaddr="0x800"/>
    <edc:ConfigFuseSector><edc:DCRDef edc:cname="CONFIG" edc:default="0x3FFF" edc:impl="0x3fff" edc:_addr="0x2007">
      <edc:DCRModeList><edc:DCRMode edc:id="DS.0">
        <edc:DCRFieldDef edc:cname="FOSC" edc:desc="Oscilador" edc:mask="0x13" edc:nzwidth="0x5">
          <edc:DCRFieldSemantic edc:cname="INTOSCIO" edc:desc="interno" edc:when="(field &amp; 0x13) == 0x10"/>
          <edc:DCRFieldSemantic edc:cname="HS" edc:desc="cristal" edc:when="(field &amp; 0x13) == 0x2"/>
        </edc:DCRFieldDef>
        <edc:AdjustPoint edc:offset="2"/>
        <edc:DCRFieldDef edc:cname="WDTE" edc:mask="0x1" edc:nzwidth="0x1">
          <edc:DCRFieldSemantic edc:cname="ON" edc:when="(field &amp; 0x1) == 0x1"/>
          <edc:DCRFieldSemantic edc:cname="OFF" edc:when="(field &amp; 0x1) == 0x0"/>
        </edc:DCRFieldDef>
      </edc:DCRMode></edc:DCRModeList></edc:DCRDef></edc:ConfigFuseSector>
  </edc:ProgramSpace>
  <edc:DataSpace><edc:SFRDataSector>
    <edc:SFRDef edc:cname="ADCON1" edc:nzwidth="0x8" edc:por="00--0000" edc:_addr="0x9F">
      <edc:SFRModeList>
        <edc:SFRMode edc:id="DS.0">
          <edc:SFRFieldDef edc:cname="PCFG" edc:mask="0xf" edc:nzwidth="0x4"/>
          <edc:AdjustPoint edc:offset="2"/>
          <edc:SFRFieldDef edc:cname="ADCS2" edc:nzwidth="0x1"/>
          <edc:SFRFieldDef edc:cname="ADFM" edc:nzwidth="0x1"/>
        </edc:SFRMode>
        <edc:SFRMode edc:id="LT.0"><edc:SFRFieldDef edc:cname="PCFG0" edc:nzwidth="0x1"/></edc:SFRMode>
      </edc:SFRModeList>
    </edc:SFRDef>
  </edc:SFRDataSector></edc:DataSpace>
  <edc:PinList edc:ppsflavor="none">
    <edc:Pin><edc:VirtualPin edc:name="MCLR"/><edc:VirtualPin edc:name="VPP"/></edc:Pin>
    <edc:Pin><edc:VirtualPin edc:name="RA0"/><edc:VirtualPin edc:name="AN0"/></edc:Pin>
  </edc:PinList>
</edc:PIC>`;

test("edc: campos de bit desde el bit 0 con AdjustPoint, alias de otros modos y máscaras no contiguas", () => {
  const parsed = edc.parseEdc(MINI, { pack: "X_DFP" });
  assert.equal(parsed.schema, edc.SCHEMA);
  assert.equal(parsed.device, "PIC16FTEST");
  assert.equal(parsed.arch, "mid-range");
  assert.deepEqual(parsed.registers.ADCON1.fields, { PCFG: { pos: 0, width: 4 }, ADCS2: { pos: 6, width: 1 }, ADFM: { pos: 7, width: 1 } });
  assert.deepEqual(parsed.registers.ADCON1.aliases, { PCFG0: { pos: 0, width: 1 } });
  assert.equal(parsed.registers.ADCON1.address, 0x9f);
  const [word] = parsed.config;
  assert.equal(word.address, 0x2007);
  assert.deepEqual(word.fields.map((f) => [f.name, f.pos, f.mask]), [["FOSC", 0, 0x13], ["WDTE", 7, 1]]);
  assert.deepEqual(word.fields[0].values.map((v) => [v.name, v.value]), [["INTOSCIO", 0x10], ["HS", 2]]);
  assert.equal(parsed.packages[0].name, "PDIP2");
  assert.deepEqual(parsed.packages[0].pins[1], { pin: 2, name: "RA0", functions: ["AN0"] });
  assert.equal(parsed.memory.program_words, 0x800);
});

test("chip: bloques de GPIO tipo A/B/C según los registros", () => {
  assert.equal(chip("pic16f84a").blocks.gpio.type, "TYPE_A");
  assert.equal(chip("pic16f628a").blocks.gpio.type, "TYPE_B");
  assert.equal(chip("pic16f876a").blocks.gpio.type, "TYPE_B");
  assert.equal(chip("pic16f887").blocks.gpio.type, "TYPE_C");
  assert.equal(chip("pic12f675").blocks.gpio.type, "TYPE_C");
  assert.deepEqual(chip("pic12f675").blocks.gpio.ports.map((p) => [p.port, p.tris]), [["GPIO", "TRISIO"]]);
});

test("chip: el ADC elige ANSEL o la tabla PCFG y reparte ADCS entre registros", () => {
  const a887 = chip("pic16f887").blocks.adc;
  assert.equal(a887.select.kind, "ansel");
  assert.equal(a887.adcsWidth, 2);
  assert.equal(a887.channels.length, 14);
  const a876 = chip("pic16f876a").blocks.adc;
  assert.equal(a876.select.kind, "pcfg");
  assert.ok(a876.select.table.length > 10);
  assert.equal(a876.adcsWidth, 3);
  assert.deepEqual(a876.channels.map((c) => c.pin), ["RA0", "RA1", "RA2", "RA3", "RA5"]);
  assert.equal(chip("pic16f628a").blocks.adc, undefined);
  assert.equal(chip("pic12f675").blocks.adc.adcs[0].reg, "ANSEL");
});

test("chip: el encapsulado DIP de PyxPic manda sobre el orden del EDC", () => {
  const c = chip("pic16f887");
  assert.equal(c.packages[0].name, "PDIP40");
  assert.equal(c.pins[0].pin, 1);
  assert.ok(c.pins[0].inputOnly);
  assert.equal(c.pinFor("TX").name, "RC6");
  assert.equal(chip("pic16f628a").pinFor("TX").name, "RB2");
});

test("chip: USART/EUSART, CCP/ECCP, oscilador interno e interrupciones", () => {
  const c887 = chip("pic16f887");
  assert.deepEqual(c887.blocks.uart, { kind: "EUSART", brg16: true });
  assert.equal(c887.blocks.ccp[0].eccp, true);
  assert.equal(c887.blocks.osc.internal.kind, "ircf");
  assert.equal(c887.blocks.osc.internal.values.at(-1).hz, 8000000);
  const ids = c887.interrupts.list.map((i) => i.id);
  for (const id of ["T0", "INT", "RB", "TMR1", "TMR2", "RC", "TX", "AD"]) assert.ok(ids.includes(id), id);
  assert.equal(chip("pic16f876a").blocks.uart.kind, "USART");
  assert.equal(chip("pic16f876a").blocks.osc.internal, undefined);
  assert.equal(chip("pic16f628a").blocks.osc.internal.kind, "fixed");
});

test("chip: Device Resources solo lista lo que el PIC tiene", () => {
  const ids = (name) => deviceResources(chip(name)).map((r) => r.id);
  assert.deepEqual(ids("pic16f84a"), ["TMR0", "MEMORY", "EXT_INT"]);
  assert.ok(!ids("pic16f628a").includes("ADC"));
  assert.ok(ids("pic16f877a").includes("I2C"));
  assert.ok(!ids("pic16f88").includes("I2C"), "el SSP del 16F88 no es maestro I2C");
});

test("catálogo: la arquitectura sale del EDC y pegar un .atpack cambia la huella", async () => {
  const os = require("node:os");
  const catalog = require("../mcc/catalog");
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic-packs-"));
  try {
    const dfp = path.join(root, "Microchip.TEST_DFP.1.0.0");
    fs.mkdirSync(path.join(dfp, "edc"), { recursive: true });
    const pic = (name, arch) => fs.writeFileSync(path.join(dfp, "edc", `${name}.PIC`), `<?xml version="1.0"?>\n<edc:PIC xmlns:edc="http://crownking/edc" edc:arch="${arch}" edc:name="${name}"></edc:PIC>`);
    pic("PIC16F877A", "16xxxx");
    pic("PIC10F200", "16c5x");
    pic("PIC18F4550", "18xxxx");
    const before = catalog.packSignature([root]);
    const r = await catalog.catalog({ folders: [root], store: path.join(root, "store") });
    const by = Object.fromEntries(r.devices.map((d) => [d.name, d]));
    assert.equal(by.PIC16F877A.supported, true);
    assert.equal(by.PIC10F200.supported, false);
    assert.match(by.PIC10F200.reason, /gama base/);
    assert.equal(by.PIC18F4550.arch, "pic18");
    // PIC18: configurable con el generador C para XC8 (fase D)
    assert.equal(by.PIC18F4550.supported, true);
    // "pegar" otro pack en la carpeta: la huella cambia y el configurador vuelve a leer
    fs.writeFileSync(path.join(root, "Microchip.OTRO_DFP.2.0.0.atpack"), "x");
    assert.notEqual(catalog.packSignature([root]), before);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("del .atpack: Device ID y revisiones fiables; oscilador y alimentación del EDC solo informativos", () => {
  const S = require("../mcc/state");
  const c876 = chip("pic16f876a");
  assert.equal(c876.deviceId.value, 0x0e00);
  assert.deepEqual(c876.deviceId.revisions.map((r) => r.rev), ["a0,a1", "b0", "b1", "b2", "b3", "b4"]);
  const card = S.resolve(c876, S.newState(c876)).results.SYSTEM.info.find((i) => i.label === "Device ID");
  assert.equal(card.value, "0x0E00");
  // el <edc:Oscillator> del 16F88 dice 40 MHz y su datasheet 20 MHz: no se usa para validar
  const c88 = chip("pic16f88", { withPack: false });
  assert.equal(c88.blocks.osc.simulator.max, 40e6);
  assert.equal(c88.blocks.osc.limits, undefined);
  // el <edc:Power> del 16F628A llega a 6.0 V (programación): no da errores de VDD
  const c628 = chip("pic16f628a");
  const s = S.newState(c628);
  s.system.clock.vdd = 5.8;
  assert.ok(!S.resolve(c628, s).messages.some((m) => m.level === "error" && /VDD/.test(m.text)));
});

test("pins.json de PIC18 (datasheet): cada encapsulado tiene cada pata una sola vez", () => {
  const fs = require("node:fs");
  const path = require("node:path");
  const root = path.join(__dirname, "..", "..", "devices");
  const dirs = fs.readdirSync(root).filter((d) => /^pic18f/.test(d) && fs.existsSync(path.join(root, d, "pins.json")));
  assert.ok(dirs.length >= 18);
  for (const d of dirs) {
    const { packages } = JSON.parse(fs.readFileSync(path.join(root, d, "pins.json"), "utf8"));
    for (const p of packages) {
      const numbers = p.pins.map((x) => x.number).sort((a, b) => a - b);
      assert.deepEqual(numbers, Array.from({ length: p.pin_count }, (_, i) => i + 1), `${d} ${p.name}`);
      // la tabla del capítulo 1, o la tabla más los diagramas de patas donde la tabla no se lee entera
      assert.match(p.source, /^DS\d+\w* tabla 1-\d(, p\.\d+| y diagramas? de la)/, `${d} ${p.name}`);
    }
  }
  // 18F4550 TQFP44: RC7 en la pata 1 y las NC 12, 13, 33, 34 (DS39632E tabla 1-3)
  const tqfp = JSON.parse(fs.readFileSync(path.join(root, "pic18f4550", "pins.json"), "utf8")).packages.find((p) => p.name === "TQFP44");
  assert.equal(tqfp.pins[0].name, "RC7");
  assert.deepEqual(tqfp.pins.filter((p) => p.name === "NC").map((p) => p.number), [12, 13, 33, 34]);
});

test("encapsulados: solo los válidos; el selector ofrece únicamente esos y el grid usa su numeración", () => {
  const S = require("../mcc/state");
  const V = require("../mcc/view");
  const { buildChip } = require("../mcc/chip");
  const { fixture, pack } = require("./mcc-helpers");
  // 18F1220: el EDC trae 21 patas (no es un encapsulado real); con el pins.json del datasheet no se ofrece
  const c1220 = chip("pic18f1220");
  assert.deepEqual(c1220.packages.map((p) => p.name), ["PDIP18", "SSOP20", "QFN28"]);
  // un encapsulado incompleto en pins.json se descarta; los demás siguen
  const pins = JSON.parse(JSON.stringify(pack("pic18f4550", "pins.json")));
  pins.packages.find((p) => p.name === "QFN44").pins.pop();
  const c4550 = buildChip(fixture("pic18f4550"), { pyxpicPins: pins });
  assert.deepEqual(c4550.packages.map((p) => p.name), ["PDIP40", "TQFP44"]);
  // un proyecto guardado con un encapsulado que ya no está disponible vuelve al primero
  const s = S.newState(c4550);
  s.package = "QFN44";
  assert.equal(V.selectedPackage(c4550, s).name, "PDIP40");
  s.package = "TQFP44";
  const view = V.buildView(c4550, s, S.resolve(c4550, s));
  assert.deepEqual(view.package.choices, ["PDIP40", "TQFP44"]);
  assert.deepEqual(view.package.layout, { kind: "quad", side: 11, offset: 0 });
  assert.equal(view.grid.ports.flatMap((p) => p.pins).find((x) => x.name === "RB0").pin, 8);
  // un PIC con un solo encapsulado: una sola opción (el webview no muestra selector)
  const c84 = chip("pic16f84a");
  assert.equal(V.buildView(c84, S.newState(c84), S.resolve(c84, S.newState(c84))).package.choices.length, 1);
  // PLCC: la pata 1 está en el centro del lado de arriba
  assert.deepEqual(V.packageLayout("PLCC44", 44), { kind: "quad", side: 11, offset: 6 });
  assert.equal(V.packageLayout("SSOP20", 20).kind, "dip");
});

test("PIC18 (18F4550): bloques deducidos de los registros del .atpack", () => {
  const { deviceResources } = require("../mcc/chip");
  const c = chip("pic18f4550");
  const b = c.blocks;
  assert.equal(c.arch, "pic18");
  assert.equal(b.gpio.type, "TYPE_D");
  assert.equal(b.gpio.ports.find((p) => p.id === "B").lat, "LATB");
  assert.deepEqual({ kind: b.gpio.pullup.kind, globalReg: b.gpio.pullup.globalReg }, { kind: "port", globalReg: "INTCON2" });
  assert.deepEqual(b.tmr0, { kind: "t0con", con: "T0CON", bits16: true });
  assert.equal(b.tmr1.rd16, true);
  assert.deepEqual(b.tmr3.ccpSelect, ["T3CCP1", "T3CCP2"]);
  // ADC: reloj y adquisición en ADCON2, referencias con VCFG de 2 bits, tabla PCFG de 13 canales
  assert.deepEqual(b.adc.adcs.map((x) => x.reg), ["ADCON2"]);
  assert.deepEqual(b.adc.acqt, { reg: "ADCON2", width: 3 });
  assert.equal(b.adc.adfm, "ADCON2");
  assert.deepEqual(b.adc.vref, { kind: "vcfg2", reg: "ADCON1" });
  assert.equal(b.adc.select.kind, "pcfg");
  assert.deepEqual(b.adc.select.table.find((v) => v.pcfg === 14).analog, [0]);
  assert.deepEqual(b.adc.select.table.find((v) => v.pcfg === 3).analog, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
  assert.ok(b.adc.supported);
  // EUSART con BAUDCON (no BAUDCTL) y BRG16
  assert.deepEqual(b.uarts.map((u) => [u.txsta, u.baud, u.brg16]), [["TXSTA", "BAUDCON", true]]);
  assert.equal(b.uart.kind, "EUSART");
  // ECCP con apagado automático; CCP2 normal
  assert.deepEqual(b.ccp.map((x) => [x.n, x.eccp, x.autoShutdown]), [[1, true, "ECCP1AS"], [2, false, undefined]]);
  // oscilador: PLL del USB y qué oscilador usa el USB
  const src = (v) => b.osc.sources.find((s) => s.value === v);
  assert.deepEqual([src("HSPLL_HS").kind, src("HSPLL_HS").pll, src("HSPLL_HS").crystal], ["crystal", true, "HS"]);
  assert.deepEqual([src("INTOSC_HS").kind, src("INTOSC_HS").usb, src("INTOSC_HS").crystal], ["internal", "HS", "HS"]);
  assert.equal(src("EC_EC").clkout, true);
  assert.equal(src("ECIO_EC").clkout, false);
  // interrupciones: prioridad por fuente; INT0 sin bit de prioridad (siempre alta)
  const irq = (id) => c.interrupts.list.find((i) => i.id === id);
  assert.deepEqual(irq("TMR1").priority, { reg: "IPR1", bit: "TMR1IP" });
  assert.deepEqual(irq("TMR0").priority, { reg: "INTCON2", bit: "TMR0IP" });
  assert.equal(irq("INT0").priority, undefined);
  assert.deepEqual(c.interrupts.priority.enable, { reg: "RCON", bit: "IPEN" });
  assert.deepEqual(b.extInt.list.map((x) => [x.n, x.pin, x.edge.bit, x.priority?.bit]), [[0, "RB0", "INTEDG0", undefined], [1, "RB1", "INTEDG1", "INT1IP"], [2, "RB2", "INTEDG2", "INT2IP"]]);
  assert.equal(b.eeprom.cfgs, true);
  const res = deviceResources(c).map((r) => r.id);
  for (const id of ["TMR0", "TMR1", "TMR2", "TMR3", "ADC", "EUSART", "PWM1", "PWM2", "I2C", "SPI", "CMP", "VREF", "MEMORY", "EXT_INT"]) assert.ok(res.includes(id), id);
});

test("PIC18 antiguos: 18F452 (tabla PCFG del 87x, OSC sin F) y 18F1220 (PCFG de un bit por pata)", () => {
  const c452 = chip("pic18f452");
  assert.deepEqual(c452.blocks.osc.sources.map((s) => s.value).sort(), ["EC", "ECIO", "HS", "HSPLL", "LP", "RC", "RCIO", "XT"]);
  assert.equal(c452.blocks.osc.sources.find((s) => s.value === "RC").clkout, true);
  assert.equal(c452.blocks.osc.sources.find((s) => s.value === "RCIO").clkout, false);
  assert.match(c452.blocks.adc.select.source, /DS39564C/);
  assert.deepEqual(c452.blocks.adc.adcs.map((x) => `${x.reg}.${x.field}`), ["ADCON0.ADCS", "ADCON1.ADCS2"]);
  assert.equal(c452.blocks.uart.kind, "USART");
  assert.equal(c452.blocks.adc.acqt, undefined);
  const c1220 = chip("pic18f1220");
  assert.deepEqual(c1220.blocks.adc.select.kind, "pcfg-mask");
  assert.deepEqual(c1220.blocks.adc.vref, { kind: "vcfg2", reg: "ADCON0" });
  assert.equal(c1220.blocks.uarts[0].baud, "BAUDCTL");
  assert.equal(c1220.blocks.osc.sources.find((s) => s.value === "INTIO1").kind, "internal");
  assert.equal(c1220.blocks.osc.sources.find((s) => s.value === "INTIO1").clkout, true);
  assert.equal(c1220.blocks.osc.sources.find((s) => s.value === "INTIO2").clkout, false);
  assert.equal(c1220.blocks.ccp[0].deadBand, "PWM1CON");
});

test("datos aportados: referencias en VCFG, ANSELx por puerto, PCFG por bit y oscilador interno sin confirmar", () => {
  const S = require("../mcc/state");
  const run = (name, setup) => {
    const c = chip(name);
    const s = S.newState(c);
    setup(c, s);
    return { c, r: S.resolve(c, s) };
  };
  const reg = (r, name) => r.registers[name]?.value ?? r.registers[name];
  // 16F737: VREF+ externa en VCFG (no en la tabla PCFG); la tabla viene sin confirmar y lo avisa; RE3 sin TRISE
  const a = run("pic16f737", (c, s) => {
    S.addModule(s, c, "ADC");
    s.modules.ADC.channels = [0, 1];
    s.modules.ADC.vref = "ext+";
  });
  assert.ok(a.r.ok, a.r.messages.map((m) => m.text).join(" | "));
  assert.equal((reg(a.r, "ADCON1") >> 4) & 3, 1);
  assert.ok([0, 1, 3].every((n) => a.c.blocks.adc.select.table.find((v) => v.pcfg === (reg(a.r, "ADCON1") & 15)).analog.includes(n)));
  assert.ok(a.r.messages.some((m) => /no está revisada contra el datasheet/.test(m.text)));
  // 16F720: ANSELA por pata y ADCS0..2 sueltos
  const b = run("pic16f720", (c, s) => {
    S.addModule(s, c, "ADC");
    s.modules.ADC.channels = [0];
  });
  assert.equal(reg(b.r, "ANSELA"), 1);
  assert.deepEqual(b.c.blocks.adc.adcs.map((x) => x.field), ["ADCS0", "ADCS1", "ADCS2"]);
  // 18F1230: PCFG de un bit por pata (1 = digital) con VCFG0 de 1 bit
  const c1230 = chip("pic18f1230");
  assert.equal(c1230.blocks.adc.select.kind, "pcfg-mask");
  assert.deepEqual(c1230.blocks.adc.vref, { kind: "vcfg", reg: "ADCON1" });
  // 16F88: oscilador interno de 8 MHz (IRCF = 111); 16F684: el campo se llama IOSCF
  const d = run("pic16f88", (c, s) => {
    s.system.clock.source = "INTOSCIO";
    s.system.clock.hz = 8e6;
  });
  assert.equal((reg(d.r, "OSCCON") >> 4) & 7, 7);
  assert.ok(!d.r.messages.some((m) => /sin confirmar/.test(m.text)));
});

test("fase D: código C para PIC18 (T0CON 16 bits, TMR3, prioridades, INT0-2, BAUDCON, CFGS)", () => {
  const S = require("../mcc/state");
  const { generate } = require("../mcc/gen");
  const { mainTemplate } = require("../mcc/gen/c");
  const c = chip("pic18f4550");
  const s = S.newState(c, { language: "python" });
  assert.equal(s.language, "c", "PIC18: solo C por ahora");
  assert.deepEqual(S.languagesFor(c), ["c"]);
  s.system.clock.source = "HS";
  s.system.clock.hz = 20e6;
  for (const m of ["TMR0", "TMR1", "TMR3", "EUSART", "EXT_INT", "MEMORY"]) S.addModule(s, c, m);
  s.modules.TMR0.period = "100ms";
  s.modules.TMR0.interrupt = true;
  s.modules.TMR1.interrupt = true;
  s.modules.TMR3.interrupt = true;
  s.modules.EXT_INT.int2 = true;
  s.interruptPriority = { enabled: true, low: ["TMR1_ISR"] };
  const r = S.resolve(c, s);
  assert.ok(r.ok, r.messages.filter((m) => m.level === "error").map((m) => m.text).join(" | "));
  // 100 ms a 20 MHz no cabe en 8 bits: TMR0 pasa a 16 bits (T08BIT = 0)
  assert.equal(r.results.TMR0.data.bits, 16);
  assert.equal((r.registers.T0CON.value >> 6) & 1, 0);
  const files = generate(c, s, r, {});
  const f = (n) => (files.files || files)[`mcc_generated_files/${n}`];
  assert.match(f("tmr0.c"), /TMR0H = \(uint8_t\)\(timerVal >> 8\);\n    TMR0L = \(uint8_t\)timerVal;/);
  assert.match(f("tmr3.c"), /T3CONbits\.TMR3ON = 1;/);
  assert.match(f("interrupt_manager.c"), /RCONbits\.IPEN = 1;/);
  assert.match(f("interrupt_manager.c"), /IPR1bits\.TMR1IP = 0;/);
  assert.match(f("interrupt_manager.c"), /__interrupt\(high_priority\) INTERRUPT_InterruptManagerHigh[\s\S]*INT0_ISR[\s\S]*__interrupt\(low_priority\) INTERRUPT_InterruptManagerLow[\s\S]*TMR1_ISR/);
  assert.match(f("ext_int.c"), /INTCON3bits\.INT2IE = 1;/);
  assert.match(f("memory.c"), /EECON1bits\.CFGS = 0;/);
  assert.match(f("eusart.c"), /TXSTAbits\.TRMT/);
  assert.match(f("mcc.c"), /INTERRUPT_Initialize\(\);/);
  assert.match(mainTemplate(c, r), /INTERRUPT_GlobalInterruptHighEnable\(\);\n    INTERRUPT_GlobalInterruptLowEnable\(\);/);
  // sin prioridades: un solo gestor, como la gama media
  s.interruptPriority.enabled = false;
  const r2 = S.resolve(c, s);
  const one = generate(c, s, r2, {});
  assert.match((one.files || one)["mcc_generated_files/interrupt_manager.c"], /void __interrupt\(\) INTERRUPT_InterruptManager\(void\)/);
});

test("PIC16: TQFP/QFN del datasheet en packages.json; el compilador sigue con su pins.json DIP", () => {
  const S = require("../mcc/state");
  const V = require("../mcc/view");
  const c = chip("pic16f887");
  assert.deepEqual(c.packages.map((p) => p.name), ["PDIP40", "QFN44", "TQFP44"]);
  const s = S.newState(c);
  const rb0 = (pkg) => {
    s.package = pkg;
    return V.buildView(c, s, S.resolve(c, s)).grid.ports.flatMap((p) => p.pins).find((x) => x.name === "RB0").pin;
  };
  // DS40001291H tablas 3-5: el QFN44 no es igual al TQFP44
  assert.deepEqual([rb0("PDIP40"), rb0("QFN44"), rb0("TQFP44")], [33, 9, 8]);
  const c877 = chip("pic16f877a");
  assert.deepEqual(c877.packages.map((p) => p.name), ["PDIP40", "PLCC44", "TQFP44", "QFN44"]);
  // 16F876A QFN28: VSS en 5 y 16 (diagrama de la p.2; la tabla 1-2 tiene la errata "5, 6")
  const qfn = chip("pic16f876a").packages.find((p) => p.name === "QFN28");
  assert.deepEqual(qfn.pins.filter((p) => p.name === "VSS").map((p) => p.pin), [5, 16]);
});

test("fase E: Fosc con PLL (18F4550: PLLDIV/96 MHz/CPUDIV; 18F452: HSPLL ×4) y rangos del parámetro 1A", () => {
  const S = require("../mcc/state");
  const c = chip("pic18f4550");
  const s = S.newState(c);
  // HSPLL con cristal de 20 MHz: PLLDIV se ajusta a 5 (20 / 5 = 4 MHz) y CPUDIV = OSC1_PLL2 da 96 / 2 = 48 MHz
  s.system.clock.source = "HSPLL_HS";
  s.system.clock.hz = 20e6;
  S.SYSTEM.fitClock(c, s.system);
  assert.equal(s.system.config.PLLDIV, "5");
  s.system.config.CPUDIV = "OSC1_PLL2";
  let r = S.resolve(c, s);
  assert.equal(r.fosc, 48e6);
  assert.ok(!r.messages.some((m) => m.level === "error"), r.messages.map((m) => m.text).join(" | "));
  // PLLDIV mal: error que dice cuál usar
  s.system.config.PLLDIV = "3";
  r = S.resolve(c, s);
  assert.ok(r.messages.some((m) => m.level === "error" && /PLLDIV = 5/.test(m.text)));
  // HS sin PLL a 20 MHz con CPUDIV = OSC2_PLL3: el primario se divide entre 2
  s.system.clock.source = "HS";
  s.system.config.CPUDIV = "OSC2_PLL3";
  assert.equal(S.resolve(c, s).fosc, 10e6);
  // HSPLL de 24 MHz: dentro del rango (DS39632E tabla 28-8: 4-24 MHz); 25 MHz no
  assert.deepEqual(c.blocks.osc.limits.modes.HSPLL, [4e6, 24e6]);
  // 18F452: HSPLL ×4, entrada de 4 a 10 MHz (DS39564C tabla 22-4)
  const c452 = chip("pic18f452");
  const s2 = S.newState(c452);
  s2.system.clock.source = "HSPLL";
  s2.system.clock.hz = 10e6;
  const r2 = S.resolve(c452, s2);
  assert.equal(r2.fosc, 40e6);
  assert.match(r2.results.SYSTEM.info.find((i) => i.label === "Frecuencia del sistema").detail, /× 4/);
  s2.system.clock.hz = 12e6;
  assert.ok(S.resolve(c452, s2).messages.some((m) => m.level === "error" && /HSPLL/.test(m.text)));
});

test("grados de velocidad (PIC16F877-04/-10/-20): por omisión el más bajo; HS se limita por grado", () => {
  const S = require("../mcc/state");
  const c = chip("pic16f877");
  assert.deepEqual(c.blocks.osc.limits.grades, ["-04", "-10", "-20"]);
  const s = S.newState(c);
  s.system.clock.source = "HS";
  s.system.clock.hz = 20e6;
  // sin grado elegido: -04, HS hasta 4 MHz (DS30292D tabla 15-1)
  assert.ok(S.resolve(c, s).messages.some((m) => m.level === "error" && /HS/.test(m.text)));
  S.SYSTEM.fitClock(c, s.system);
  assert.equal(s.system.clock.hz, 4e6);
  // con el chip -20, 20 MHz en HS vale
  s.system.clock.grade = "-20";
  s.system.clock.hz = 20e6;
  assert.ok(!S.resolve(c, s).messages.some((m) => m.level === "error"), S.resolve(c, s).messages.map((m) => m.text).join(" | "));
  // el -10 llega a 10 MHz
  s.system.clock.grade = "-10";
  assert.ok(S.resolve(c, s).messages.some((m) => m.level === "error" && /10 MHz/.test(m.text)));
  // el formulario pregunta el grado
  const form = S.SYSTEM.form(c, s.system);
  assert.ok(form.some((f) => f.key === "clock.grade" && f.options.length === 3));
  // 16F84A: en el -04 no hay HS (solo existe en el -20)
  const c84 = chip("pic16f84a");
  assert.equal(c84.blocks.osc.limits.byGrade["-04"].modes.HS, undefined);
  assert.deepEqual(c84.blocks.osc.limits.byGrade["-20"].modes.HS, [1e6, 20e6]);
});

test("ADC del 16F872 y del 16F818: la tabla PCFG del 87x, comparada fila por fila con sus datasheets", () => {
  const S = require("../mcc/state");
  for (const name of ["pic16f872", "pic16f818"]) {
    const c = chip(name, { withPack: false });
    assert.ok(c.blocks.adc.supported, name);
    assert.match(c.blocks.adc.select.source, name === "pic16f872" ? /DS30221C/ : /DS39598F/);
    const s = S.newState(c);
    S.addModule(s, c, "ADC");
    // AN0, AN1 y AN4 con VREF+ externa: PCFG = 0011 (AN0-AN2 y AN4 analógicas, VREF+ en AN3); AN2 queda analógica de más
    s.modules.ADC.channels = [0, 1, 4];
    s.modules.ADC.vref = "ext+";
    const r = S.resolve(c, s);
    assert.ok(r.ok, r.messages.map((m) => m.text).join(" | "));
    assert.equal(r.registers.ADCON1.value & 0xf, 0b0011, name);
  }
});

test("16F628A y 16F88: SSOP20 y QFN28 de los diagramas de sus datasheets", () => {
  const c = chip("pic16f628a");
  assert.deepEqual(c.packages.map((p) => p.name), ["PDIP18", "SSOP20", "QFN28", "SOIC18"]);
  const at = (pkg, n) => c.packages.find((p) => p.name === pkg).pins.find((p) => p.pin === n).name;
  // SSOP20: VSS en 5 y 6, VDD en 15 y 16; QFN28: RA5/MCLR en la 1 y RB0 en la 7 (DS40044G p.4)
  assert.deepEqual([at("SSOP20", 6), at("SSOP20", 16), at("QFN28", 1), at("QFN28", 7), at("QFN28", 22)], ["VSS", "VDD", "RA5", "RB0", "NC"]);
  const c88 = chip("pic16f88");
  assert.equal(c88.packages.find((p) => p.name === "QFN28").pins.find((p) => p.pin === 23).name, "RA0");
});

test("packs sin usar: sus PIC no se ofrecen y el pack queda marcado (pyxpic.dfpDisabled)", () => {
  const catalog = require("../mcc/catalog");
  const result = {
    packs: [{ pack: "PIC16Fxxx_DFP", version: "1.9.176" }, { pack: "PIC18Fxxxx_DFP", version: "1.8.178" }],
    devices: [{ name: "PIC16F887", pack: "PIC16Fxxx_DFP" }, { name: "PIC18F4550", pack: "PIC18Fxxxx_DFP" }, { name: "PIC18F452", pack: "PIC18Fxxxx_DFP" }],
  };
  const none = catalog.applyPackUse(result, []);
  assert.equal(none.devices.length, 3);
  assert.deepEqual(none.packs.map((p) => p.disabled), [false, false]);
  const off = catalog.applyPackUse(result, ["PIC18Fxxxx_DFP"]);
  assert.deepEqual(off.devices.map((d) => d.name), ["PIC16F887"]);
  assert.deepEqual(off.packs.map((p) => [p.pack, p.disabled]), [["PIC16Fxxx_DFP", false], ["PIC18Fxxxx_DFP", true]]);
  assert.equal(result.devices.length, 3, "el catálogo completo no se modifica");
});

test("hardware: la frecuencia para Proteus y el aviso del temporizador de arranque salen del chip, no de un PIC concreto", () => {
  const S = require("../mcc/state");
  const run = (name, source, hz) => {
    const c = chip(name);
    const s = S.newState(c);
    s.system.clock.source = source;
    s.system.clock.hz = hz;
    return S.resolve(c, s);
  };
  const row = (r) => r.results.SYSTEM.info.find((i) => i.group === "Simulación y placa" && /Proteus/.test(i.label));
  // cristal: la frecuencia de _XTAL_FREQ y el aviso de PWRTE (gama media) o PWRT (PIC18)
  for (const [name, source, hz, field] of [["pic16f876a", "HS", 20e6, "PWRTE"], ["pic16f887", "HS", 20e6, "PWRTE"], ["pic18f4550", "HS", 20e6, "PWRT"]]) {
    const r = run(name, source, hz);
    assert.match(row(r).value, /20/, name);
    assert.match(row(r).detail, /_XTAL_FREQ = \d+/, name);
    assert.ok(r.messages.some((m) => m.level === "info" && m.text.startsWith(`${field} = OFF`)), `${name}: aviso de ${field}`);
  }
  // oscilador interno: no hay cristal que poner y no se avisa del temporizador de arranque
  const internal = run("pic16f887", "INTRC_NOCLKOUT", 4e6);
  assert.match(row(internal).detail, /oscilador interno/);
  assert.ok(!internal.messages.some((m) => /PWRTE = OFF/.test(m.text)));
  // con PWRTE encendido el aviso desaparece
  const c = chip("pic16f876a");
  const s = S.newState(c);
  s.system.clock.source = "HS";
  s.system.clock.hz = 20e6;
  s.system.config.PWRTE = "ON";
  assert.ok(!S.resolve(c, s).messages.some((m) => /PWRTE = OFF/.test(m.text)));
});

test("EUSART con STDIO: getch devuelve int y putch recibe char, como los declara <stdio.h> de XC8 (si no, 'conflicting types')", () => {
  const S = require("../mcc/state");
  const { generate } = require("../mcc/gen");
  for (const name of ["pic16f876a", "pic16f887", "pic18f4550"]) {
    const c = chip(name);
    const s = S.newState(c);
    S.addModule(s, c, "EUSART");
    const g = generate(c, s, S.resolve(c, s), {});
    const text = Object.values(g.files).join("\n");
    assert.match(text, /int getch\(void\);/, name);
    assert.match(text, /void putch\(char txData\);/, name);
    assert.doesNotMatch(text, /char getch\(void\)/, name);
  }
});

test("cfgdata de XC8: el EDC puede traer ajustes (DEBUG en el 16F753) que #pragma config no acepta; no se escriben", () => {
  const S = require("../mcc/state");
  const { generate } = require("../mcc/gen");
  const { xc8Settings } = require("../mcc/catalog");
  const os = require("node:os");
  // un cfgdata como el del DFP (xc8/pic/dat/cfgdata/<chip>.cfgdata): sin DEBUG, con alias
  const dfp = fs.mkdtempSync(path.join(os.tmpdir(), "cfgdata-"));
  fs.mkdirSync(path.join(dfp, "xc8", "pic", "dat", "cfgdata"), { recursive: true });
  fs.writeFileSync(path.join(dfp, "xc8", "pic", "dat", "cfgdata", "16f876a.cfgdata"), ["# x", "CWORD:2007:3FFF:3FFF:CONFIG", "CSETTING:3:FOSC:Oscillator", "CVALUE:2:HS:HS", "CVALUE:0:LP,LPOSC:LP", "CSETTING:4:WDTE:Watchdog", "CVALUE:4:ON:on", "CVALUE:0:OFF:off"].join("\r\n"));
  const settings = xc8Settings(dfp, "PIC16F876A");
  assert.deepEqual(settings.FOSC, ["HS", "LP", "LPOSC"]);
  assert.equal(settings.DEBUG, undefined);
  assert.equal(xc8Settings(dfp, "PIC16F887"), undefined, "sin el archivo no se filtra nada");
  const c = chip("pic16f876a");
  const s = S.newState(c);
  const text = (xc8) => {
    c.xc8 = xc8;
    const r = S.resolve(c, s);
    return { files: Object.values(generate(c, s, r, {}).files).join("\n"), messages: r.messages };
  };
  const without = text({ settings: { FOSC: [], WDTE: [], PWRTE: [], BOREN: [], LVP: [], CPD: [], WRT: [], CP: [] } });
  assert.doesNotMatch(without.files, /config DEBUG/);
  assert.match(without.files, /config WDTE/);
  assert.ok(without.messages.some((m) => /XC8 no tiene el ajuste DEBUG/.test(m.text)));
  c.xc8 = undefined;
  assert.match(text(undefined).files, /config DEBUG/, "sin cfgdata se escriben todos, como antes");
});

test("ADC de 8 bits: el resultado sale de ADRESH o de ADRES, según el PIC", () => {
  const S = require("../mcc/state");
  const { generate } = require("../mcc/gen");
  for (const [name, reg] of [["pic16f720", "ADRES"], ["pic16f707", "ADRES"], ["pic16f872", "ADRESH"]]) {
    const c = chip(name);
    const s = S.newState(c);
    S.addModule(s, c, "ADC");
    const adc = generate(c, s, S.resolve(c, s), {}).files["mcc_generated_files/adc.c"] ?? Object.entries(generate(c, s, S.resolve(c, s), {}).files).find(([k]) => k.endsWith("adc.c"))[1];
    if (c.has("ADRESL")) continue;
    assert.match(adc, new RegExp(`return ${reg};`), name);
  }
});

test("código generado seguro: EUSART por interrupción sin desbordar el buffer y EEPROM con la secuencia comprobada", () => {
  const S = require("../mcc/state");
  const { generate } = require("../mcc/gen");
  const file = (g, name) => Object.entries(g.files).find(([k]) => k.endsWith(name))[1];
  const make = (name, modules, tweak) => {
    const c = chip(name);
    const s = S.newState(c);
    for (const m of modules) S.addModule(s, c, m);
    tweak?.(s);
    return generate(c, s, S.resolve(c, s), {});
  };
  // RX por interrupción: con el buffer lleno el byte nuevo se descarta, y el byte se lee antes de reiniciar el receptor
  const uart = file(make("pic16f887", ["EUSART"], (s) => (s.modules.EUSART.interrupt = true)), "eusart.c");
  assert.ok(uart.includes("if (eusartRxCount >= sizeof(eusartRxBuffer))"), "buffer lleno");
  assert.ok(uart.indexOf("uint8_t received = RCREG;") < uart.indexOf("RCSTAbits.CREN = 0;"), "leer antes de reiniciar");
  // por sondeo también se lee antes de reiniciar el receptor
  const polled = file(make("pic16f876a", ["EUSART"]), "eusart.c");
  assert.ok(polled.indexOf("uint8_t received = RCREG;") < polled.indexOf("RCSTAbits.CREN = 0;"));
  assert.ok(polled.includes("return received;"));
  // EEPROM: espera la escritura anterior y comprueba que GIE quedó en 0
  const mem = file(make("pic16f887", ["MEMORY"]), "memory.c");
  assert.ok(mem.indexOf("while (EECON1bits.WR)") < mem.indexOf("EEADR = (uint8_t)bAdd;"), "espera la escritura anterior");
  assert.ok(mem.includes("} while (INTCONbits.GIE);"), "GIE comprobado");
  assert.ok(!mem.includes("GIELBitValue"), "sin prioridades no hay GIEL");
  // PIC18 con prioridades de interrupción: GIEL también se guarda, se apaga y se restaura
  const mem18 = file(make("pic18f4550", ["MEMORY"]), "memory.c");
  assert.ok(mem18.includes("uint8_t GIELBitValue = INTCONbits.GIEL;") && mem18.includes("INTCONbits.GIEL = 0;") && mem18.includes("INTCONbits.GIEL = GIELBitValue;"));
});

test("Python, BASIC y ensamblador generados: el reset es absoluto y BASIC configura I2C y SPI por registros", () => {
  const S = require("../mcc/state");
  const { generate } = require("../mcc/gen");
  const make = (name, language, modules) => {
    const c = chip(name);
    const s = S.newState(c, { language });
    for (const m of modules) S.addModule(s, c, m);
    const g = generate(c, s, S.resolve(c, s), {});
    return Object.fromEntries(Object.entries(g.patch).map(([k, fn]) => [k, fn(undefined, "demo")]));
  };
  // el ensamblador no depende de -presetVec=0h: sin él, un psect de reset sin dirección queda al final de la memoria y el PIC no arranca
  const asm = make("pic16f876a", "asm", [])["main.s"];
  assert.match(asm, /PSECT resetVec, class=CODE, delta=2, abs/);
  // BASIC no tiene objetos I2C ni SPI: se escriben los registros, y en SPI maestro las patas SCK y SDO (TRISC) como salidas
  const i2c = make("pic16f887", "basic", ["I2C"])["main.bas"];
  assert.ok(!/^\s*I2C\./m.test(i2c), "sin I2C.start");
  assert.match(i2c, /SSPCON\.write \$28/);
  const spi = make("pic16f887", "basic", ["SPI"])["main.bas"];
  assert.ok(!/^\s*SPI\./m.test(spi), "sin SPI.start");
  assert.match(spi, /SSPCON\.write \$21/);
  assert.match(spi, /TRISC\.write \$D7/, "SCK (RC3) y SDO (RC5) como salidas");
  // Python sí tiene el SDK de SPI en el 16F887
  assert.match(make("pic16f887", "python", ["SPI"])["main.py"], /SPI\.start\(/);
});

test("cabecera de XC8: el C generado solo usa registros y campos que ese PIC tiene en su proc/<chip>.h", async () => {
  const H = require("../mcc/header");
  const catalog = require("../mcc/catalog");
  const os = require("node:os");
  // una cabecera como la del DFP: un registro, una unión de campos, un bit suelto y un #define
  const text = [
    "#define PIR1 PIR1",
    "extern volatile unsigned char           PIR1                __at(0x00C);",
    "typedef union {",
    "    struct {",
    "        unsigned int TMR1IF             :1;",
    "        unsigned int TXIF               :1;",
    "    };",
    "} PIR1bits_t;",
    "extern volatile PIR1bits_t PIR1bits __at(0x00C);",
    "extern volatile unsigned char           ADRES               __at(0x01E);",
    "extern volatile __bit                   nPOR                __at(0x471);",
    "#define _PIR1_TXIF_POSN 0x1",
  ].join("\n");
  const header = H.parseHeader(text);
  assert.ok(header.registers.has("PIR1") && header.registers.has("ADRES") && header.bits.has("nPOR"));
  assert.deepEqual([...header.fields.get("PIR1")], ["TMR1IF", "TXIF"]);
  // código correcto: sin problemas (registros, campos, y nombres que define el propio código generado)
  const good = "#define IO_RB0_TRIS PIR1\ntypedef enum { channel_AN0 = 0 } adc_channel_t;\nvoid ADC_Initialize(void);\nvoid f(void)\n{\n    PIR1bits.TXIF = 0; // ADRESH en un comentario no cuenta\n    PIR1 = ADRES;\n}\n";
  assert.deepEqual(H.findProblems({ "adc.c": good }, header), []);
  // un registro que ese PIC no tiene (ADRESH en un ADC de 8 bits) y un campo inexistente
  const bad = H.findProblems({ "adc.c": "uint8_t f(void)\n{\n    PIR1bits.NOEXISTE = 1;\n    return ADRESH;\n}\n" }, header);
  assert.deepEqual(bad.map((p) => [p.name, p.line]), [["PIR1bits.NOEXISTE", 3], ["ADRESH", 4]]);
  // sin cabecera no se comprueba nada
  assert.deepEqual(H.findProblems({ "x.c": "ADRESH = 1;" }, undefined), []);

  // loadHeader extrae solo ese archivo del .atpack y lo lee (con una herramienta de extracción simulada)
  const dfp = fs.mkdtempSync(path.join(os.tmpdir(), "hdr-"));
  const calls = [];
  const run = async (tool, args) => {
    calls.push(args);
    const member = args.find((a) => String(a).endsWith(".h"));
    fs.mkdirSync(path.dirname(path.join(dfp, member)), { recursive: true });
    fs.writeFileSync(path.join(dfp, member), text);
    return {};
  };
  const loaded = await catalog.loadHeader({ name: "PIC16F707", dfp, file: "x.atpack" }, { run });
  assert.ok(loaded.registers.has("ADRES"));
  assert.ok(calls[0].includes("xc8/pic/include/proc/pic16f707.h"), "se pide un solo archivo");
  await catalog.loadHeader({ name: "PIC16F707", dfp, file: "x.atpack" }, { run });
  assert.equal(calls.length, 1, "la segunda vez ya está extraído");
  assert.equal(await catalog.loadHeader({ name: "PIC16F999", dfp, file: undefined }, { run }), undefined, "sin .atpack ni archivo no hay cabecera");
});
