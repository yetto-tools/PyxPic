"use strict";

// Capa 1 del Code Configurator: del JSON normalizado del EDC (edc.js) a un "chip" con sus bloques de hardware (familias de IP).
// Los generadores trabajan por tipo de bloque, no por PIC: GPIO tipo A (TRIS/PORT), B (+ comparadores que apagar),
// C (+ ANSEL), D (+ LAT); ADC con ANSEL o con la tabla PCFG; USART o EUSART (BRG16); CCP o ECCP; SSP o MSSP (I2C maestro)...
// Todo se deduce de qué registros y campos tiene el chip; lo que el EDC no dice (tablas PCFG, frecuencias del oscilador
// interno) sale de `variants/*.json`. Sin VS Code: se prueba con `node --test`.

const PCFG = require("./variants/adc-pcfg.json");

/** `nMCLR` -> `MCLR`, `Vref` -> `VREF`: los nombres de función del EDC y de pins.json escritos igual. */
const fnKey = (name) => String(name).replace(/^n(?=[A-Z])/, "").toUpperCase();

function parsePin(raw) {
  // el nombre de la pata es el de su puerto (RA1, GP0) aunque el EDC lo traiga después de otra función (ICSPCLK en el 12F752)
  const all = [raw.name, ...(raw.functions || [])];
  const name = all.find((n) => /^(R[A-Z]\d|GP\d)$/i.test(n)) || raw.name;
  const functions = all.filter((f) => fnKey(f) !== fnKey(name));
  const port = /^R([A-Z])(\d)$/i.exec(name);
  const gp = /^GP(\d)$/i.exec(name);
  const keys = [name, ...functions].map(fnKey);
  const power = /^(VDD|VSS|AVDD|AVSS|VCAP|NC)$/.test(fnKey(name)) || !!raw.power;
  return {
    pin: raw.pin ?? raw.number,
    name,
    port: port ? port[1].toUpperCase() : gp ? "IO" : undefined,
    bit: port ? Number(port[2]) : gp ? Number(gp[1]) : undefined,
    functions,
    power,
    inputOnly: !!raw.input_only || keys.includes("MCLR"),
    keys,
  };
}

/** ¿Un encapsulado del pins.json está completo? Cada pata de 1 a N una sola vez. */
function validPackage(p) {
  const count = p.pin_count ?? p.pins?.length;
  if (!count || p.pins?.length !== count) return false;
  const seen = new Set(p.pins.map((x) => x.number ?? x.pin));
  for (let i = 1; i <= count; i++) if (!seen.has(i)) return false;
  return true;
}

/**
 * Los encapsulados que se pueden mostrar: solo los válidos del pins.json (datasheet). El orden de patas del EDC se usa
 * únicamente si no hay ninguno, porque en varios PIC18 no es un encapsulado real (18F1220: 21 patas).
 */
function packages(edc, pyxpicPins) {
  const list = (pyxpicPins?.packages || []).filter(validPackage).map((p) => ({ name: p.name, source: "pyxpic", origin: p.source, pins: p.pins.map(parsePin) }));
  if (list.length) return list;
  return (edc.packages || []).map((p) => ({ name: p.name, source: p.source, pins: p.pins.map(parsePin) }));
}

function makeAccess(registers) {
  const reg = (name) => registers[name];
  const field = (regName, fieldName) => {
    const r = registers[regName];
    return r && (r.fields[fieldName] || r.aliases?.[fieldName]);
  };
  const has = (regName, fieldName) => (fieldName === undefined ? !!registers[regName] : !!field(regName, fieldName));
  /** El primer registro de la lista que existe. */
  const first = (...names) => names.find((n) => registers[n]);
  return { reg, field, has, first };
}

/** El puerto de cada pata de E/S: registros PORTx/TRISx (o GPIO/TRISIO), LATx si hay. */
function gpioBlock(pins, a) {
  const ports = {};
  for (const p of pins) {
    if (p.port === undefined) continue;
    const id = p.port;
    const portReg = id === "IO" ? "GPIO" : `PORT${id}`;
    if (!a.has(portReg)) continue;
    const trisReg = id === "IO" ? "TRISIO" : `TRIS${id}`;
    const lat = a.has(`LAT${id}`) ? `LAT${id}` : undefined;
    ports[id] ||= { id, port: portReg, tris: trisReg, lat, pins: [] };
    ports[id].pins.push({
      name: p.name,
      bit: p.bit,
      portBit: id === "IO" ? `GP${p.bit}` : `R${id}${p.bit}`,
      trisBit: id === "IO" ? `TRISIO${p.bit}` : `TRIS${id}${p.bit}`,
      latBit: lat ? `LAT${id}${p.bit}` : undefined,
    });
  }
  for (const port of Object.values(ports)) port.pins.sort((x, y) => x.bit - y.bit);

  const ansel = a.has("ANSEL") && Object.keys(a.reg("ANSEL").fields).some((f) => /^ANS\d*$/.test(f));
  const anselPerPort = Object.keys(ports).some((id) => a.has(`ANSEL${id}`));
  const analog = anselPerPort ? "ansel-port" : ansel ? "ansel" : a.has("ADCON1", "PCFG") ? "pcfg" : "none";
  const comparatorOff = a.first("CMCON", "CMCON0");
  const type = Object.values(ports).some((p) => p.lat) ? "TYPE_D" : analog.startsWith("ansel") ? "TYPE_C" : comparatorOff || analog === "pcfg" ? "TYPE_B" : "TYPE_A";

  // pull-ups: WPUB/WPU por pata, o el bit nRBPU/nGPPU global de OPTION_REG
  let pullup = { kind: "none" };
  if (a.has("WPUB")) pullup = { kind: "per-pin", reg: "WPUB", port: "B", global: a.field("OPTION_REG", "nRBPU") ? "nRBPU" : undefined };
  else if (a.has("WPU")) pullup = { kind: "per-pin", reg: "WPU", port: "IO", global: a.field("OPTION_REG", "nGPPU") ? "nGPPU" : undefined, bits: Object.keys(a.reg("WPU").fields) };
  else if (a.field("OPTION_REG", "nRBPU")) pullup = { kind: "port", port: "B", global: "nRBPU" };

  // interrupción por cambio: IOCB/IOC por pata, o RB4-RB7 fijas (RBIE)
  let ioc = { kind: "none" };
  if (a.has("IOCB")) ioc = { kind: "per-pin", reg: "IOCB", port: "B", enable: "RBIE", flag: "RBIF" };
  else if (a.has("IOC")) ioc = { kind: "per-pin", reg: "IOC", port: "IO", enable: "GPIE", flag: "GPIF" };
  else if (a.field("INTCON", "RBIE")) ioc = { kind: "fixed", port: "B", bits: [4, 5, 6, 7], enable: "RBIE", flag: "RBIF" };

  return { type, ports: Object.values(ports).sort((x, y) => x.id.localeCompare(y.id)), analog, comparatorOff, pullup, ioc };
}

/**
 * Los límites de frecuencia de cada modo (LP, XT, HS, EC, RC) y el máximo del PIC. El .atpack no los trae (están en las
 * tablas de características AC del datasheet), así que salen solo del Device Pack de PyxPic: oscillator.json y
 * device.json, que citan la tabla. Sin ese archivo no hay límites (`undefined`) y el configurador lo dice en vez de
 * inventarlos. `confirmed: false` cuando el propio pack avisa que son valores típicos sin revisar contra el datasheet.
 */
function oscLimits(pyxpicOsc, pyxpicDevice) {
  if (!pyxpicOsc?.modes?.length) return undefined;
  const modes = {};
  for (const m of pyxpicOsc.modes) modes[m.mode] = [m.min_hz, m.max_hz];
  const sources = pyxpicOsc.sources || [];
  return {
    max: pyxpicDevice?.cpu?.max_clock_hz || Math.max(...pyxpicOsc.modes.map((m) => m.max_hz)),
    modes,
    source: sources.filter((t) => /tabla|table/i.test(t)).join("; ") || sources[0] || "Device Pack de PyxPic",
    confirmed: !sources.some((t) => /t[ií]pic|conf[ií]rmal/i.test(t)),
    vdd: pyxpicDevice?.cpu?.vdd_min_uv ? [pyxpicDevice.cpu.vdd_min_uv / 1e6, pyxpicDevice.cpu.vdd_max_uv / 1e6] : undefined,
  };
}

/**
 * Las fuentes de reloj según los valores de FOSC (del EDC) y las frecuencias del oscilador interno con su valor de IRCF
 * (del oscillator.json del Device Pack: el EDC solo dice que IRCF existe y su ancho, no qué frecuencia da cada valor).
 */
function oscBlock(name, config, a, pyxpic = {}) {
  // el campo del oscilador: FOSC en casi todos, FOSC0 en el 12F752 (EC/INT)
  const isOsc = (f) => /^FOSC\d*$/.test(f.name);
  const word = config.find((w) => w.fields.some(isOsc));
  const fosc = word?.fields.find(isOsc);
  const sources = (fosc?.values || []).map((v) => {
    const n = v.name.toUpperCase();
    const kind = /INT(RC|OSC)|^INT$/.test(n) ? "internal" : /^(LP|XT|HS)/.test(n) ? "crystal" : /^EC/.test(n) ? "external" : /RC/.test(n) ? "rc" : "other";
    return { value: v.name, kind, crystal: kind === "crystal" ? n.slice(0, 2) : undefined, clkout: /CLKOUT|CLK$/.test(n) && !/NOCLKOUT/.test(n), desc: v.desc };
  });
  let internal;
  if (sources.some((s) => s.kind === "internal")) {
    const freqs = pyxpic.osc?.internal?.frequencies;
    const ircf = a.field("OSCCON", "IRCF");
    if (!freqs?.length) internal = { kind: "unknown" };
    else if (ircf) internal = { kind: "ircf", reg: "OSCCON", values: freqs.map((f) => ({ hz: f.hz, ircf: f.ircf })), scs: !!a.field("OSCCON", "SCS") };
    else internal = { kind: "fixed", values: freqs.map((f) => ({ hz: f.hz })), calibration: a.has("OSCCAL") ? "OSCCAL" : undefined };
  }
  // límites: solo los del Device Pack (datasheet). El <edc:Oscillator> del .atpack es del simulador de MPLAB y no siempre
  // coincide con el datasheet (40 MHz en el 16F88, que llega a 20 MHz): se guarda como dato pero no se usa para validar.
  return { word: word?.name, field: fosc, sources, internal, limits: oscLimits(pyxpic.osc, pyxpic.device), simulator: pyxpic.edcOscillator };
}

/** El ADC: cómo se eligen las entradas analógicas, el reloj (ADCS repartido entre registros), canales y referencias. */
function adcBlock(name, pins, gpio, a) {
  if (!a.has("ADCON0")) return undefined;
  const channels = [];
  for (const p of pins) {
    for (const k of p.keys) {
      const m = /^AN(\d+)$/.exec(k);
      if (m) channels.push({ n: Number(m[1]), pin: p.name });
    }
  }
  channels.sort((x, y) => x.n - y.n);
  // ADCS puede estar en ADCON0 (2 bits) + ADCON1.ADCS2, o en ANSEL (12F675) o en ADCON1 (16F88x no)
  const adcs = [];
  for (const reg of ["ADCON0", "ADCON1", "ANSEL"]) {
    const r = a.reg(reg);
    if (!r) continue;
    if (r.fields.ADCS) adcs.push({ reg, field: "ADCS", pos: r.fields.ADCS.pos, width: r.fields.ADCS.width });
    else if (r.fields.ADCS2 || r.aliases?.ADCS2) {
      if (reg === "ADCON1") adcs.push({ reg, field: "ADCS2", pos: a.field(reg, "ADCS2").pos, width: 1 });
    }
  }
  const adcsWidth = adcs.reduce((t, x) => t + x.width, 0);
  let select = { kind: gpio.analog };
  if (gpio.analog === "pcfg") {
    const table = PCFG.tables.find((t) => t.width === a.field("ADCON1", "PCFG").width && new RegExp(t.devices, "i").test(name));
    select = table ? { kind: "pcfg", table: table.values, source: table.source } : { kind: "pcfg", unsupported: `No hay tabla PCFG para ${name} en variants/adc-pcfg.json` };
  }
  const vref = a.has("ADCON1", "VCFG0") ? { kind: "vcfg01", reg: "ADCON1" } : a.has("ADCON0", "VCFG") ? { kind: "vcfg", reg: "ADCON0" } : select.kind === "pcfg" ? { kind: "pcfg" } : { kind: "vdd" };
  const adfm = a.has("ADCON1", "ADFM") ? "ADCON1" : a.has("ADCON0", "ADFM") ? "ADCON0" : undefined;
  const chs = a.field("ADCON0", "CHS");
  return {
    channels,
    chsWidth: chs?.width || 0,
    adcs,
    adcsWidth,
    select,
    vref,
    adfm,
    bits: a.has("ADRESL") ? 10 : 8,
    supported: !select.unsupported && chs && adcsWidth >= 2,
  };
}

/**
 * El DAC (12F752, 16F707, 16F753…): control en DACCON0/DAC1CON0 y el nivel en el campo DACR. El EDC da los campos y sus
 * anchos, no qué fuente es cada valor de DACPSS ni qué hacen DACLPS/DACRNG/DACFM (eso está en el datasheet). Con el nivel
 * repartido en dos registros (DAC1REFH:DAC1REFL del 16F753) la resolución no se puede deducir: queda sin soporte.
 */
function dacBlock(a) {
  const con = a.first("DACCON0", "DAC1CON0");
  if (!con) return undefined;
  const level = ["DACCON1", "DAC1REFL", "DAC1REFH"].filter((r) => a.field(r, "DACR"));
  const source = ["DACPSS", "DACPSS0"].find((f) => a.field(con, f));
  return {
    con,
    level: level[0],
    bits: level.length === 1 ? a.field(level[0], "DACR").width : undefined,
    source,
    sourceWidth: source ? a.field(con, source).width : 0,
    extras: ["DACLPS", "DACRNG", "DACFM", "DACNSS"].filter((f) => a.field(con, f)),
    supported: level.length === 1,
    unsupported: level.length === 1 ? undefined : `El nivel del DAC está repartido en ${level.join(" y ")}: su resolución no viene en el .atpack (va en datasheet.json).`,
  };
}

/** Pares habilitación/bandera: INTCON (núcleo) y PIEn/PIRn (periféricos, necesitan PEIE). */
function interrupts(a, registers) {
  const list = [];
  const flagRegs = Object.keys(registers).filter((r) => /^(INTCON\d?|PIR\d+|EECON1)$/.test(r));
  for (const enableReg of Object.keys(registers).filter((r) => /^(INTCON\d?|PIE\d+)$/.test(r))) {
    for (const enable of Object.keys(registers[enableReg].fields)) {
      // INTE/INTF (pata INT) no termina en IE
      if (!/(IE|^INT\d?E)$/.test(enable) || /^(GIE|PEIE)$/.test(enable)) continue;
      const flag = /^INT\d?E$/.test(enable) ? enable.replace(/E$/, "F") : enable.replace(/IE$/, "IF");
      const flagReg = flagRegs.find((r) => registers[r].fields[flag]) || (registers[enableReg].fields[flag] ? enableReg : undefined);
      if (!flagReg) continue;
      list.push({ id: flag.replace(/I?F$/, ""), enable: { reg: enableReg, bit: enable }, flag: { reg: flagReg, bit: flag }, peripheral: /^PIE/.test(enableReg) });
    }
  }
  return { list, peie: !!a.field("INTCON", "PEIE") };
}

/** El chip listo para el configurador: registros, pines, bloques y fusibles. */
function buildChip(edc, { pyxpicPins, pyxpicOsc, pyxpicDevice, pyxpicDatasheet } = {}) {
  const a = makeAccess(edc.registers);
  const pkgs = packages(edc, pyxpicPins);
  const pins = pkgs[0]?.pins || [];
  const gpio = gpioBlock(pins, a);
  const osc = oscBlock(edc.device, edc.config, a, { osc: pyxpicOsc, device: pyxpicDevice, edcOscillator: edc.oscillator });
  const ccp = Object.keys(edc.registers)
    .map((r) => /^CCP(\d)CON$/.exec(r))
    .filter(Boolean)
    .map((m) => ({ n: Number(m[1]), reg: m[0], eccp: !!a.field(m[0], `P${m[1]}M`), dcb: a.field(m[0], `DC${m[1]}B`) ? `DC${m[1]}B` : `CCP${m[1]}X` }));
  const sspcon = a.first("SSPCON", "SSPCON1");
  const blocks = {
    gpio,
    osc,
    tmr0: a.has("OPTION_REG", "T0CS") || a.has("OPTION_REG", "PSA") ? { option: "OPTION_REG", rbpu: gpio.pullup.global } : undefined,
    tmr1: a.has("T1CON") ? { gate: a.has("T1CON", "TMR1GE"), osc: a.has("T1CON", "T1OSCEN"), sync: a.field("T1CON", "nT1SYNC") ? "nT1SYNC" : "T1SYNC" } : undefined,
    tmr2: a.has("T2CON") && a.has("PR2") ? {} : undefined,
    adc: adcBlock(edc.device, pins, gpio, a),
    uart: a.has("TXSTA") ? { kind: a.has("BAUDCTL") ? "EUSART" : "USART", brg16: a.has("BAUDCTL", "BRG16") && a.has("SPBRGH") } : undefined,
    ccp,
    mssp: sspcon ? { kind: a.has("SSPCON2") ? "MSSP" : "SSP", con: sspcon, i2cMaster: a.has("SSPCON2", "SEN") } : undefined,
    comparator: a.first("CMCON", "CMCON0") ? { kind: "cmcon", reg: a.first("CMCON", "CMCON0") } : a.has("CM1CON0") ? { kind: "cmxcon0", regs: ["CM1CON0", "CM2CON0"].filter((r) => a.has(r)) } : undefined,
    vref: a.first("VRCON", "CVRCON") ? { reg: a.first("VRCON", "CVRCON") } : undefined,
    dac: dacBlock(a),
    eeprom: edc.memory?.eeprom_bytes && a.has("EECON1") ? { bytes: edc.memory.eeprom_bytes, data: a.first("EEDATA", "EEDAT"), addr: "EEADR" } : undefined,
    extInt: a.has("INTCON", "INTE") ? { edge: a.has("OPTION_REG", "INTEDG") } : undefined,
    wdt: { wdtcon: a.has("WDTCON") },
  };
  return {
    device: edc.device,
    arch: edc.arch,
    vdd: edc.vdd,
    memory: edc.memory,
    source: edc.source,
    // valores del datasheet que el .atpack no trae (VDD, capacitores del cristal...): devices/<pic>/datasheet.json
    datasheet: pyxpicDatasheet,
    // del EDC del .atpack: VDD absoluto y por omisión, LVP, ID del dispositivo y revisiones de silicio
    programming: edc.programming,
    deviceId: edc.deviceId,
    packages: pkgs,
    pins,
    registers: edc.registers,
    config: edc.config,
    blocks,
    interrupts: interrupts(a, edc.registers),
    ...a,
    /** La pata que tiene la función `fn` (TX, CCP1, AN0, MCLR...). */
    pinFor: (fn) => pins.find((p) => p.keys.includes(fnKey(fn))),
  };
}

/** La lista de Device Resources (lo que se puede agregar) que tiene un chip. */
function deviceResources(chip) {
  const b = chip.blocks;
  const list = [];
  const add = (group, id, title, extra = {}) => list.push({ group, id, title, ...extra });
  if (b.tmr0) add("Timer", "TMR0", "TMR0");
  if (b.tmr1) add("Timer", "TMR1", "TMR1");
  if (b.tmr2) add("Timer", "TMR2", "TMR2");
  if (b.adc) add("ADC", "ADC", "ADC", b.adc.supported ? {} : { unsupported: b.adc.select.unsupported || "ADC sin datos suficientes" });
  if (b.uart) add("EUSART", "EUSART", b.uart.kind);
  for (const c of b.ccp) {
    add("CCP", `PWM${c.n}`, `PWM${c.n}`, { needs: "TMR2" });
    add("CCP", `CCP${c.n}`, `CCP${c.n} (captura/comparación)`);
  }
  if (b.mssp) {
    if (b.mssp.i2cMaster) add("MSSP", "I2C", "MSSP (I2C maestro)", { exclusive: "MSSP" });
    add("MSSP", "SPI", `${b.mssp.kind} (SPI maestro)`, { exclusive: "MSSP" });
  }
  if (b.comparator) add("Comparador", "CMP", "Comparadores");
  if (b.vref) add("Comparador", "VREF", "Referencia de voltaje (CVREF)");
  if (b.dac) add("Comparador", "DAC", `DAC (${b.dac.bits ? `${b.dac.bits} bits` : "convertidor D/A"})`, b.dac.supported ? {} : { unsupported: b.dac.unsupported });
  if (b.eeprom) add("Memoria", "MEMORY", `EEPROM (${b.eeprom.bytes} bytes)`);
  if (b.extInt) add("Interrupción", "EXT_INT", "INT (interrupción externa)");
  return list;
}

module.exports = { buildChip, deviceResources, parsePin, fnKey };
