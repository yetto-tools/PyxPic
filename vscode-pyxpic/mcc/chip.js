"use strict";

// Capa 1 del Code Configurator: del JSON normalizado del EDC (edc.js) a un "chip" con sus bloques de hardware (familias de IP).
// Los generadores trabajan por tipo de bloque, no por PIC: GPIO tipo A (TRIS/PORT), B (+ comparadores que apagar),
// C (+ ANSEL), D (+ LAT); ADC con ANSEL o con la tabla PCFG; USART o EUSART (BRG16); CCP o ECCP; SSP o MSSP (I2C maestro)...
// Todo se deduce de qué registros y campos tiene el chip; lo que el EDC no dice (tablas PCFG, frecuencias del oscilador
// interno) sale de `variants/*.json`. Sin VS Code: se prueba con `node --test`.

const PCFG = require("./variants/adc-pcfg.json");

/** `nMCLR` -> `MCLR`, `Vref` -> `VREF`: los nombres de función del EDC y de pins.json escritos igual. */
const fnKey = (name) => String(name).replace(/^n(?=[A-Z])|_n$/g, "").toUpperCase();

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
function packages(edc, pyxpicPins, pyxpicPackages) {
  // pins.json (el del compilador, con su DIP) primero; packages.json agrega TQFP/QFN/SOIC del datasheet sin repetir nombres
  const all = [...(pyxpicPins?.packages || [])];
  for (const p of pyxpicPackages?.packages || []) if (!all.some((x) => x.name === p.name)) all.push(p);
  const list = all.filter(validPackage).map((p) => ({ name: p.name, source: "pyxpic", origin: p.source, pins: p.pins.map(parsePin) }));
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

/** El CMCON clásico (el campo CM elige el modo y CM = 7 apaga los comparadores): CMCON o CMCON0. En el 18F1230 CMCON es otro registro (CMEN por comparador). */
function cmconWithMode(a) {
  return ["CMCON", "CMCON0"].find((r) => a.has(r, "CM"));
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
    // un puerto con solo RE3 (MCLR, solo entrada) no tiene TRISE en los PIC de 28 patas
    ports[id] ||= { id, port: portReg, tris: a.has(trisReg) ? trisReg : undefined, lat, pins: [] };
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
  // CMCON clásico: el campo CM elige el modo de los comparadores (CM = 7 los apaga). En el 18F1230 CMCON es otro registro (CMEN por comparador): no vale
  const comparatorOff = cmconWithMode(a);
  const type = Object.values(ports).some((p) => p.lat) ? "TYPE_D" : analog.startsWith("ansel") ? "TYPE_C" : comparatorOff || analog === "pcfg" ? "TYPE_B" : "TYPE_A";

  // pull-ups: WPUB/WPU por pata, o el bit nRBPU/nGPPU global de OPTION_REG
  let pullup = { kind: "none" };
  // `globalReg`: dónde está el bit global (OPTION_REG en la gama media, INTCON2 en PIC18)
  if (a.has("WPUB")) pullup = { kind: "per-pin", reg: "WPUB", port: "B", global: a.field("OPTION_REG", "nRBPU") ? "nRBPU" : undefined, globalReg: "OPTION_REG" };
  else if (a.has("WPU")) pullup = { kind: "per-pin", reg: "WPU", port: "IO", global: a.field("OPTION_REG", "nGPPU") ? "nGPPU" : undefined, globalReg: "OPTION_REG", bits: Object.keys(a.reg("WPU").fields) };
  else if (a.field("OPTION_REG", "nRBPU")) pullup = { kind: "port", port: "B", global: "nRBPU", globalReg: "OPTION_REG" };
  else if (a.field("INTCON2", "nRBPU")) pullup = { kind: "port", port: "B", global: "nRBPU", globalReg: "INTCON2" };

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
  // grados de velocidad (16F877-04/-10/-20, 16F84A-04/-20): una fila con `grade` solo vale para ese grado; sin `grade`,
  // para todos. Por omisión, el grado más bajo (el seguro)
  const grades = pyxpicOsc.grades?.length ? pyxpicOsc.grades : undefined;
  const build = (grade) => {
    const modes = {};
    for (const m of pyxpicOsc.modes) if (!m.grade || m.grade === grade) modes[m.mode] = [m.min_hz, m.max_hz];
    return modes;
  };
  const modes = build(grades?.[0]);
  const sources = pyxpicOsc.sources || [];
  const maxOf = (ms) => Math.max(...Object.values(ms).map((r) => r[1]));
  return {
    max: pyxpicDevice?.cpu?.max_clock_hz || maxOf(build(grades?.at(-1))),
    modes,
    grades,
    byGrade: grades ? Object.fromEntries(grades.map((g) => [g, { modes: build(g), max: maxOf(build(g)) }])) : undefined,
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
  // el campo del oscilador: FOSC en casi todos, FOSC0 en el 12F752 (EC/INT), OSC en los PIC18 antiguos (18F452, 18F1220)
  const isOsc = (f) => /^(?:F?OSC\d*|RSTOSC)$/.test(f.name);
  const word = config.find((w) => w.fields.some(isOsc));
  const fosc = word?.fields.find(isOsc);
  const sources = (fosc?.values || []).filter(({ name }) => !/^RESERVED/i.test(name)).map((v) => {
    const n = v.name.toUpperCase();
    // IRC/IRCIO/IRCIO67: el bloque interno en algunos PIC18 (18F2331, 18F4580: "Internal oscillator block")
    const kind = /INT(RC|OSC|IO)|^INT$|^IRC/.test(n) ? "internal" : /^(LP|XT|HS)/.test(n) ? "crystal" : /^(EC|EXTOSC)/.test(n) ? "external" : /RC|^ER(CLK|IO)/.test(n) ? "rc" : "other"; // ER: resistencia externa (16F627/628)
    const source = { value: v.name, kind, crystal: kind === "crystal" ? n.slice(0, 2) : undefined, clkout: /CLKOUT|CLK$/.test(n) && !/NOCLKOUT/.test(n), desc: v.desc };
    const startup = fosc.name === "RSTOSC" && /_(\d+)([MK])HZ$/.exec(n);
    if (startup) source.fixedHz = Number(startup[1]) * (startup[2] === "M" ? 1e6 : 1e3);
    if (pyxpic.pic18) {
      // PIC18: CLKO en RA6 según la descripción del EDC ("CLKO function on RA6", "divide-by-4 clock output"); RC y EC
      // sin "IO" también lo sacan. PLL: el x4 (HSPLL) o el de 96 MHz del USB (XTPLL_XT, ECPLL_EC...)
      const d = v.desc || "";
      source.clkout = /CLKO|clock output/i.test(d) || (/^(RC|EC)$/.test(n) && !/port function|as RA6/i.test(d));
      source.pll = /PLL/.test(n);
      // 18F4550: el sufijo dice qué oscilador usa el USB (INTOSC_HS: interno para la CPU y cristal HS para el USB)
      const usb = /_(HS|XT|EC)$/.exec(n);
      if (usb) source.usb = usb[1];
      if (kind === "internal" && usb && usb[1] !== "EC") source.crystal = usb[1];
    }
    return source;
  });
  let internal;
  if (sources.some((s) => s.kind === "internal")) {
    const freqs = pyxpic.osc?.internal?.frequencies;
    // el selector de frecuencia: IRCF, o IOSCF en el 16F684/688/636 (mismo campo con otro nombre)
    const field = ["IRCF", "IOSCF"].find((f) => a.field("OSCCON", f));
    // frecuencias que el propio Device Pack marca como pendientes de revisar contra el datasheet ("confirmed": false)
    const confirmed = pyxpic.osc?.internal?.confirmed !== false;
    if (!freqs?.length) internal = { kind: "unknown" };
    else if (field) internal = { kind: "ircf", reg: "OSCCON", field, values: freqs.map((f) => ({ hz: f.hz, ircf: f.ircf })), scs: !!a.field("OSCCON", "SCS"), confirmed };
    else internal = { kind: "fixed", values: freqs.map((f) => ({ hz: f.hz })), calibration: a.has("OSCCAL") ? "OSCCAL" : undefined, confirmed };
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
  for (const reg of ["ADCON0", "ADCON1", "ADCON2", "ANSEL"]) {
    const r = a.reg(reg);
    if (!r) continue;
    if (r.fields.ADCS) adcs.push({ reg, field: "ADCS", pos: r.fields.ADCS.pos, width: r.fields.ADCS.width });
    else if (r.fields.ADCS0) {
      // ADCS0/ADCS1/ADCS2 como bits sueltos (ADCON1 del 16F720/721)
      for (const f of ["ADCS0", "ADCS1", "ADCS2"].filter((x) => r.fields[x])) adcs.push({ reg, field: f, pos: r.fields[f].pos, width: 1 });
    } else if (r.fields.ADCS2 || r.aliases?.ADCS2) {
      if (reg === "ADCON1") adcs.push({ reg, field: "ADCS2", pos: a.field(reg, "ADCS2").pos, width: 1 });
    }
  }
  const adcsWidth = adcs.reduce((t, x) => t + x.width, 0);
  let select = { kind: gpio.analog };
  if (gpio.analog === "pcfg") {
    // la tabla de un bit por pata ("mask") vale para cualquier ancho de PCFG (7 bits en el 18F1220, 4 en el 18F1230)
    const table = PCFG.tables.find((t) => (t.kind === "mask" || t.width === a.field("ADCON1", "PCFG").width) && new RegExp(t.devices, "i").test(name));
    // "mask" (18F1220): un bit por pata ANn, sin tabla; el resto: tabla PCFG → patas analógicas y referencias
    if (table?.kind === "mask") select = { kind: "pcfg-mask", digital: table.digital, source: table.source };
    else select = table ? { kind: "pcfg", table: table.values, source: table.source, confirmed: table.confirmed !== false } : { kind: "pcfg", unsupported: `No hay tabla PCFG para ${name} en variants/adc-pcfg.json` };
  }
  // referencias: VCFG de 2 bits (PIC18: bit 0 = VREF+ en su pata, bit 1 = VREF- en su pata), VCFG1:VCFG0, VCFG de 1 bit o la tabla PCFG
  const vcfg2 = ["ADCON1", "ADCON0"].find((r) => a.field(r, "VCFG")?.width === 2);
  // VCFG de 1 bit en ADCON1 (18F1230: VCFG0, solo VREF+)
  const vcfg1 = ["ADCON0", "ADCON1"].find((r) => a.field(r, "VCFG")?.width === 1);
  const vref = vcfg2 ? { kind: "vcfg2", reg: vcfg2 } : a.has("ADCON1", "VCFG1") && a.has("ADCON1", "VCFG0") ? { kind: "vcfg01", reg: "ADCON1" } : vcfg1 ? { kind: "vcfg", reg: vcfg1 } : select.kind === "pcfg" ? { kind: "pcfg" } : { kind: "vdd" };
  const adfm = ["ADCON2", "ADCON1", "ADCON0"].find((r) => a.has(r, "ADFM"));
  // tiempo de adquisición automático (ADCON2.ACQT en PIC18): sin él, el programa espera antes de poner GO
  const acqt = a.field("ADCON2", "ACQT") ? { reg: "ADCON2", width: a.field("ADCON2", "ACQT").width } : undefined;
  const chs = a.field("ADCON0", "CHS");
  return {
    channels,
    chsWidth: chs?.width || 0,
    adcs,
    adcsWidth,
    select,
    vref,
    adfm,
    acqt,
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
      // PIC18: el bit de prioridad (TMR1IP en IPR1, TMR0IP en INTCON2, INT1IP en INTCON3); INT0 siempre es de alta
      const ipBit = flag.replace(/F$/, "P");
      const ipReg = Object.keys(registers).find((r) => /^(IPR\d+|INTCON\d)$/.test(r) && registers[r].fields[ipBit]);
      list.push({ id: flag.replace(/I?F$/, ""), enable: { reg: enableReg, bit: enable }, flag: { reg: flagReg, bit: flag }, peripheral: /^PIE/.test(enableReg), priority: ipReg ? { reg: ipReg, bit: ipBit } : undefined });
    }
  }
  // prioridades (PIC18): RCON.IPEN las activa; GIEH/GIEL reemplazan a GIE/PEIE
  const priority = a.field("RCON", "IPEN") ? { enable: { reg: "RCON", bit: "IPEN" }, high: { reg: "INTCON", bit: "GIEH" }, low: { reg: "INTCON", bit: "GIEL" } } : undefined;
  return { list, peie: !!a.field("INTCON", "PEIE"), priority };
}

/** INT0/INT1/INT2 de PIC18: habilitación, bandera, flanco (INTCON2.INTEDGn) y prioridad (INT0 siempre alta). */
function extIntPic18(a, pins) {
  const list = [];
  for (let n = 0; n <= 3; n++) {
    const enable = [`INT${n}IE`, `INT${n}E`].find((b) => a.field("INTCON", b) || a.field("INTCON3", b));
    if (!enable) continue;
    const enableReg = a.field("INTCON", enable) ? "INTCON" : "INTCON3";
    const flagReg = a.field("INTCON", `INT${n}IF`) ? "INTCON" : "INTCON3";
    const pin = pins.find((p) => p.keys.includes(`INT${n}`));
    list.push({
      n,
      pin: pin?.name,
      enable: { reg: enableReg, bit: `INT${n}IE` },
      flag: { reg: flagReg, bit: `INT${n}IF` },
      edge: a.field("INTCON2", `INTEDG${n}`) ? { reg: "INTCON2", bit: `INTEDG${n}` } : undefined,
      priority: a.field("INTCON3", `INT${n}IP`) ? { reg: "INTCON3", bit: `INT${n}IP` } : undefined,
    });
  }
  return list.length ? { kind: "pic18", list } : undefined;
}

/** Timer1/Timer3 de PIC18 o Timer1 de la gama media: oscilador, sincronía y lectura de 16 bits (RD16). */
function timer16(a, con, n) {
  if (!a.has(con)) return undefined;
  return {
    con,
    gate: a.has(con, `TMR${n}GE`),
    osc: a.has(con, "T1OSCEN"),
    sync: a.field(con, `nT${n}SYNC`) ? `nT${n}SYNC` : `T${n}SYNC`,
    rd16: a.has(con, "RD16"),
    // T3CON.T3CCP1/T3CCP2: qué timer usan CCP1/CCP2 para captura y comparación
    ccpSelect: n === 3 && a.has(con, "T3CCP1") ? ["T3CCP1", "T3CCP2"].filter((b) => a.has(con, b)) : undefined,
  };
}

/** Las EUSART/USART: una o varias (TXSTA1/TXSTA2 en algunos PIC18), con BAUDCTL o BAUDCON y SPBRGH (BRG16). */
function uartUnits(a) {
  const units = [];
  for (const n of ["", "1", "2"]) {
    const txsta = a.has(`TXSTA${n}`) ? `TXSTA${n}` : undefined;
    // TXSTA y TXSTA1 pueden ser el mismo registro (alias): solo cuenta una vez
    if (!txsta || units.some((u) => a.reg(u.txsta).address === a.reg(txsta).address)) continue;
    const baud = [`BAUDCTL${n}`, `BAUDCON${n}`, n === "1" ? "BAUDCON" : undefined].filter(Boolean).find((r) => a.has(r));
    const spbrgh = [`SPBRGH${n}`, n === "1" ? "SPBRGH" : undefined].filter(Boolean).find((r) => a.has(r));
    units.push({
      n: n || "1",
      txsta,
      rcsta: [`RCSTA${n}`, "RCSTA"].find((r) => a.has(r)),
      spbrg: [`SPBRG${n}`, "SPBRG"].find((r) => a.has(r)),
      spbrgh,
      baud,
      kind: baud ? "EUSART" : "USART",
      brg16: !!(baud && a.has(baud, "BRG16") && spbrgh),
    });
  }
  return units;
}

/** El chip listo para el configurador: registros, pines, bloques y fusibles. */
function buildChip(edc, { pyxpicPins, pyxpicPackages, pyxpicOsc, pyxpicDevice, pyxpicDatasheet } = {}) {
  const a = makeAccess(edc.registers);
  const pkgs = packages(edc, pyxpicPins, pyxpicPackages);
  const pins = pkgs[0]?.pins || [];
  const gpio = gpioBlock(pins, a);
  const pic18 = edc.arch === "pic18";
  const osc = oscBlock(edc.device, edc.config, a, { osc: pyxpicOsc, device: pyxpicDevice, edcOscillator: edc.oscillator, pic18 });
  const uarts = uartUnits(a);
  const ccp = Object.keys(edc.registers)
    .map((r) => /^CCP(\d)CON$/.exec(r))
    .filter(Boolean)
    .map((m) => ({
      n: Number(m[1]),
      reg: m[0],
      eccp: !!a.field(m[0], `P${m[1]}M`),
      dcb: a.field(m[0], `DC${m[1]}B`) ? `DC${m[1]}B` : `CCP${m[1]}X`,
      // ECCP de PIC18: apagado automático (ECCPxAS) y banda muerta (PWMxCON)
      autoShutdown: a.first(`ECCP${m[1]}AS`, m[1] === "1" ? "ECCPAS" : undefined),
      deadBand: a.first(`PWM${m[1]}CON`, m[1] === "1" ? "PWMCON" : undefined),
    }))
    .sort((x, y) => x.n - y.n);
  const sspcon = a.first("SSPCON", "SSPCON1");
  const blocks = {
    gpio,
    osc,
    // TMR0: en OPTION_REG (gama media, 8 bits) o en T0CON (PIC18, 8 o 16 bits con T08BIT)
    tmr0: a.has("T0CON")
      ? { kind: "t0con", con: "T0CON", bits16: a.has("T0CON", "T08BIT") }
      : a.has("OPTION_REG", "T0CS") || a.has("OPTION_REG", "PSA") ? { kind: "option", option: "OPTION_REG", rbpu: gpio.pullup.global } : undefined,
    tmr1: timer16(a, "T1CON", 1),
    tmr2: a.has("T2CON") && a.has("PR2") ? {} : undefined,
    tmr3: timer16(a, "T3CON", 3),
    adc: adcBlock(edc.device, pins, gpio, a),
    uart: uarts.length ? { kind: uarts[0].kind, brg16: uarts[0].brg16 } : undefined,
    uarts,
    ccp,
    mssp: sspcon ? { kind: a.has("SSPCON2") ? "MSSP" : "SSP", con: sspcon, i2cMaster: a.has("SSPCON2", "SEN") } : undefined,
    comparator: cmconWithMode(a) ? { kind: "cmcon", reg: cmconWithMode(a) } : a.has("CM1CON0") ? { kind: "cmxcon0", regs: ["CM1CON0", "CM2CON0"].filter((r) => a.has(r)) } : undefined,
    vref: a.first("VRCON", "CVRCON") ? { reg: a.first("VRCON", "CVRCON") } : undefined,
    dac: dacBlock(a),
    // EEPROM: en PIC18 EECON1.CFGS elige entre configuración y datos/Flash, y con más de 256 bytes hay EEADRH
    eeprom: edc.memory?.eeprom_bytes && a.has("EECON1") ? { bytes: edc.memory.eeprom_bytes, data: a.first("EEDATA", "EEDAT"), addr: "EEADR", addrHigh: a.has("EEADRH") ? "EEADRH" : undefined, cfgs: a.has("EECON1", "CFGS") } : undefined,
    // INT: una pata (INTE, gama media) o INT0/INT1/INT2 con flanco y prioridad (PIC18). En PIC18 el EDC trae INTE como
    // alias de INT0IE, por eso se mira la arquitectura y no solo el campo
    extInt: pic18 ? extIntPic18(a, pins) : a.has("INTCON", "INTE") ? { kind: "single", edge: a.has("OPTION_REG", "INTEDG") } : undefined,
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
  if (b.tmr3) add("Timer", "TMR3", "TMR3");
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
  if (b.extInt) add("Interrupción", "EXT_INT", b.extInt.kind === "pic18" ? `${b.extInt.list.map((x) => `INT${x.n}`).join("/")} (interrupciones externas)` : "INT (interrupción externa)");
  return list;
}

module.exports = { buildChip, deviceResources, parsePin, fnKey };
