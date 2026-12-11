"use strict";

// Capa 4 (parte pura): del chip, el modelo y su resolución a lo que dibuja el webview del Code Configurator:
// Project/Device Resources, Composer del módulo elegido, Pin Manager (Grid View y Package View), Register View y
// Notifications. Todo es JSON serializable (las funciones `show` de los formularios ya vienen evaluadas).

const S = require("./state");
const { deviceResources } = require("./chip");
const { anOf } = require("./modules/pins");
const { manualFor } = require("./pdsc");
const { hex, bin } = require("./modules/util");

const get = (obj, key) => key.split(".").reduce((o, k) => (o == null ? undefined : o[k]), obj);

function configOf(state, id) {
  return id === "SYSTEM" ? state.system : id === "PINS" ? state.pins : state.modules[id];
}

function composer(chip, state, resolved, id) {
  if (id === "PINS") return { id, title: "Pin Module", kind: "pins", info: resolved.results.PINS?.info || [], messages: resolved.messages.filter((m) => m.module === "PINS") };
  if (id === "INTERRUPT") {
    return {
      id,
      title: "Interrupt Module",
      kind: "interrupts",
      interrupts: resolved.interrupts.map((i, n) => ({ order: n + 1, module: i.module, isr: i.isr, enable: `${i.enable.reg}.${i.enable.bit}`, flag: `${i.flag.reg}.${i.flag.bit}`, peripheral: i.peripheral, level: i.level, canLow: !!i.priority })),
      // PIC18: prioridades alta/baja (RCON.IPEN); en gama media no existen
      priority: chip.interrupts.priority ? { enabled: !!resolved.priority } : undefined,
      arch: chip.arch,
      info: [],
      messages: [],
    };
  }
  const mod = S.moduleById(chip, id);
  const cfg = configOf(state, id);
  if (!mod || !cfg) return undefined;
  const fields = (mod.form ? mod.form(chip, cfg, resolved.ctx) : [])
    .filter((f) => !f.show || f.show(cfg))
    .map((f) => {
      const { show, ...rest } = f;
      return f.section ? rest : { ...rest, value: "value" in f ? f.value : get(cfg, f.key) };
    });
  const r = resolved.results[id] || {};
  return { id, title: mod.title, kind: "form", fields, info: r.info || [], messages: resolved.messages.filter((m) => m.module === id) };
}

/** El encapsulado elegido en el proyecto; si no existe para este PIC (o no se eligió), el primero válido. */
function selectedPackage(chip, state) {
  return chip.packages.find((p) => p.name === state.package) || chip.packages[0];
}

/**
 * Cómo se dibuja: DIP/SOIC/SSOP con patas en dos lados; QFN/TQFP/PLCC con patas en los 4 lados, en sentido antihorario.
 * `offset`: cuántas patas hay antes de la primera del lado izquierdo (en PLCC la 1 está en el centro del lado de arriba).
 */
function packageLayout(name, count) {
  if (!/^(L?QFP|TQFP|QFN|PLCC|UQFN|VQFN)/i.test(name || "") || count % 4) return { kind: "dip" };
  const side = count / 4;
  return { kind: "quad", side, offset: /^PLCC/i.test(name) ? Math.ceil(side / 2) : 0 };
}

/** Filas y celdas de la Grid View del Pin Manager. */
function grid(chip, state, resolved) {
  // el número de pata es el del encapsulado elegido (RC7 es la 26 en PDIP40 y la 1 en TQFP44)
  const number = new Map(selectedPackage(chip, state).pins.map((x) => [x.name, x.pin]));
  const ports = chip.blocks.gpio.ports.map((p) => ({ id: p.id, title: p.id === "IO" ? "GPIO" : `Port ${p.id}`, pins: p.pins.map((x) => ({ name: x.name, bit: x.bit, pin: number.get(x.name) })) }));
  const portPins = ports.flatMap((p) => p.pins.map((x) => x.name));
  const assignments = new Map((resolved.results.PINS?.data.assignments || []).map((a) => [a.pin, a.claims]));
  const conflicts = new Set(resolved.results.PINS?.data.conflicts || []);
  const rows = [];
  const inputOnly = new Set(chip.pins.filter((p) => p.inputOnly).map((p) => p.name));
  for (const dir of ["in", "out"]) {
    const cells = {};
    for (const name of portPins) {
      if (dir === "out" && inputOnly.has(name)) continue;
      const selected = state.pins?.[name]?.gpio === dir;
      cells[name] = conflicts.has(name) && selected ? "conflict" : selected ? "selected" : "available";
    }
    rows.push({ module: "Pin Module", fn: "GPIO", dir: dir === "in" ? "input" : "output", action: { kind: "gpio", dir }, cells });
  }
  if (state.modules.ADC && chip.blocks.adc) {
    const chosen = new Set((state.modules.ADC.channels || []).map(Number));
    const cells = {};
    for (const ch of chip.blocks.adc.channels) cells[ch.pin] = conflicts.has(ch.pin) && chosen.has(ch.n) ? "conflict" : chosen.has(ch.n) ? "selected" : "available";
    rows.push({ module: "ADC", fn: "ANx", dir: "input", action: { kind: "adc" }, cells, labels: Object.fromEntries(chip.blocks.adc.channels.map((c) => [c.pin, `AN${c.n}`])) });
  }
  // las patas analógicas que se eligen con un clic: VREF± del ADC, comparadores, CVREF y DAC (solo si el chip los tiene)
  const interactive = analogRows(chip, state, resolved, conflicts);
  rows.push(...interactive.rows);
  for (const [module, r] of Object.entries(resolved.results)) {
    if (module === "PINS") continue;
    for (const c of r.claims || []) {
      if (module === "ADC" && /^AN\d+$/.test(c.fn)) continue;
      if (interactive.covers(module, c.fn)) continue;
      const pin = chip.pinFor(c.fn);
      if (!pin) continue;
      // como en MCC, lo del System Module se agrupa en OSC, RESET y Programming
      const group = module !== "SYSTEM" ? module : /^(OSC|CLK)/.test(c.fn) ? "OSC" : c.fn === "MCLR" ? "RESET" : "Programming";
      const dir = c.shows || c.dir;
      rows.push({ module: group, fn: c.fn, dir: dir === "out" ? "output" : dir === "in" ? "input" : dir, label: c.label, cells: { [pin.name]: conflicts.has(pin.name) ? "conflict" : "locked" } });
    }
  }
  // filas sin ninguna pata de puerto (MCLR u OSC1 dedicados en el 16F876A) no se muestran, como en MCC
  const visible = rows.filter((r) => portPins.some((n) => r.cells[n]));
  return { ports, rows: visible, used: [...assignments.keys()], conflicts: [...conflicts] };
}

/**
 * Qué se puede hacer con una pata desde su menú: GPIO y cada función que tiene (del EDC), con el módulo que la usa.
 * Una función cuyo módulo no está se ofrece igual: elegirla agrega el módulo (como arrastrarlo desde Device Resources).
 */
function pinOptions(chip, state, resolved, pin, claims) {
  const available = new Set(S.catalogFor(chip).map((m) => m.id));
  const has = (id) => available.has(id);
  const added = (id) => !!state.modules[id];
  const mine = (module, fn) => claims.some((c) => c.module === module && (!fn || c.fn === fn));
  const out = [];
  const option = (o) => out.push(o);
  if (pin.port && !pin.power) {
    const gpio = state.pins?.[pin.name]?.gpio;
    option({ label: `${gpio === "in" ? "Quitar" : "Usar como"} GPIO de entrada`, action: { kind: "gpio", dir: "in" }, active: gpio === "in" });
    if (!pin.inputOnly) option({ label: `${gpio === "out" ? "Quitar" : "Usar como"} GPIO de salida`, action: { kind: "gpio", dir: "out" }, active: gpio === "out" });
  }
  const module = (id, fn, label, set) => {
    if (!has(id)) return;
    const active = added(id) && mine(id, fn);
    option({ label: active ? `${fn} en uso por ${id} (abrir)` : `Usar como ${fn} → ${label || id}${added(id) ? "" : " (lo agrega)"}`, action: { kind: "module", id, set: active ? undefined : set }, active });
  };
  // las funciones de la pata; su nombre también cuenta si no es de un puerto (MCLR, OSC1...)
  for (const key of pin.keys.filter((k, i) => i > 0 || !pin.port)) {
    let m;
    if ((m = /^AN(\d+)$/.exec(key)) && has("ADC")) {
      const on = (state.modules.ADC?.channels || []).map(Number).includes(Number(m[1]));
      option({ label: `${on ? "Quitar" : "Usar como"} ${key} → ADC${added("ADC") ? "" : " (lo agrega)"}`, action: { kind: "adc", channel: Number(m[1]) }, active: on });
    } else if ((m = /^CCP(\d)$/.exec(key))) {
      module(`PWM${m[1]}`, key, `PWM${m[1]}`);
      module(`CCP${m[1]}`, key, `CCP${m[1]} (captura/comparación)`);
    } else if (/^P1A$/.test(key)) module("PWM1", "CCP1", "PWM1 (ECCP)");
    else if (/^(TX|RX|CK|DT)$/.test(key)) module("EUSART", /^(TX|CK)$/.test(key) ? "TX" : "RX", chip.blocks.uart?.kind);
    else if (/^(SCL|SDA)$/.test(key)) module("I2C", key, "I2C (MSSP)");
    else if (/^(SCK|SDI|SDO)$/.test(key)) module("SPI", key, "SPI (MSSP)");
    else if (key === "T0CKI") module("TMR0", key, "TMR0 con reloj externo", { clock: "t0cki" });
    else if (key === "T1CKI") module("TMR1", key, "TMR1 con reloj externo", { clock: "t1cki" });
    else if (/^T1OS[OI]|^T1OSCI$/.test(key)) module("TMR1", "T1OSO", "TMR1 con cristal de 32 kHz", { clock: "t1osc" });
    else if (key === "INT") module("EXT_INT", key, "INT (interrupción externa)");
    else if (/^(C\d?OUT|C\d?IN[+-]?|C12IN\d-|CMP\d)$/.test(key)) module("CMP", key, "Comparadores");
    else if (/^C?VREF$/.test(key) && !/^VREF[+-]$/.test(key)) module("VREF", key, "Referencia de voltaje", { output: true });
    else if (/^VREF[+-]$/.test(key) && has("ADC")) option({ label: `Usar como ${key} → referencia externa del ADC`, action: { kind: "module", id: "ADC", set: { vref: key === "VREF-" ? "ext+-" : "ext+" } }, active: mine("ADC", key) });
    else if (key === "MCLR") option({ label: `${mine("SYSTEM", "MCLR") ? "MCLR en uso (abrir System Module)" : "Usar como MCLR (reset externo) → MCLRE = ON"}`, action: { kind: "system", key: "config.MCLRE", value: "ON" }, active: mine("SYSTEM", "MCLR") });
    else if (key === "PGM") option({ label: "Usar como PGM → programación en bajo voltaje (LVP = ON)", action: { kind: "system", key: "config.LVP", value: "ON" }, active: mine("SYSTEM", "PGM") });
    else if (/^(OSC1|OSC2|CLKIN|CLKOUT|CLKI|CLKO)$/.test(key)) option({ label: `${key}: se elige con la fuente de reloj (System Module)`, action: { kind: "select", id: "SYSTEM" }, active: mine("SYSTEM") });
  }
  // cómo dejar de usar la pata: lo que la ocupa, con la forma de soltarlo (al principio del menú)
  const free = [];
  const modules = [...new Set(claims.map((c) => c.module))].filter((m) => !["Pin Module", "SYSTEM", "PINS"].includes(m) && !(m === "ADC" && claims.every((c) => c.module !== "ADC" || c.analog)));
  if (claims.length) free.push({ label: "Liberar esta pata", action: { kind: "free" }, danger: true });
  for (const id of modules) free.push({ label: `Quitar ${id} (libera ${pin.name})`, action: { kind: "remove", id }, danger: true });
  for (const c of claims.filter((x) => x.module === "SYSTEM")) {
    const fields = chip.config.flatMap((w) => w.fields).map((f) => f.name);
    if (c.fn === "MCLR" && pin.port && fields.includes("MCLRE")) free.push({ label: `Liberar ${pin.name} para E/S → MCLRE = OFF (reset interno)`, action: { kind: "system", key: "config.MCLRE", value: "OFF" }, danger: true });
    else if (c.fn === "PGM") free.push({ label: `Liberar ${pin.name} → LVP = OFF (programación solo con alto voltaje)`, action: { kind: "system", key: "config.LVP", value: "OFF" }, danger: true });
    else if (/^(PGC|PGD|ICSPCLK|ICSPDAT)$/.test(c.fn)) free.push({ label: `Liberar ${pin.name} → DEBUG = OFF`, action: { kind: "system", key: "config.DEBUG", value: "OFF" }, danger: true });
    else if (/^(OSC1|OSC2|CLKIN|CLKOUT)$/.test(c.fn)) {
      const internal = chip.blocks.osc.sources.find((s) => s.kind === "internal" && !s.clkout);
      if (internal && pin.port) free.push({ label: `Usar el oscilador interno (libera ${pin.name})`, action: { kind: "system", key: "clock.source", value: internal.value }, danger: true });
      else free.push({ label: `${pin.name} la usa el oscilador: ${internal ? "es una pata dedicada" : `${chip.device} no tiene oscilador interno`}`, action: { kind: "select", id: "SYSTEM" } });
    }
  }
  // sin repetir la misma acción (T1OSO y T1OSI llevan a lo mismo)
  const all = [...free, ...out];
  return all.filter((o, i) => all.findIndex((x) => JSON.stringify(x.action) === JSON.stringify(o.action) && x.label === o.label) === i);
}

/**
 * Filas de la Grid View para lo analógico, cada celda con su acción (`cellActions`): elegir la entrada − de un
 * comparador entre C12IN0-…C12IN3-, su entrada + (pata o CVREF), sacar su salida, las referencias externas del ADC, la
 * salida de CVREF y la del DAC. Solo aparecen si el chip tiene el bloque y el módulo está agregado.
 */
function analogRows(chip, state, resolved, conflicts) {
  const rows = [];
  const covered = new Set();
  const cell = (pin, on) => (conflicts.has(pin) && on ? "conflict" : on ? "selected" : "available");
  const add = (module, fn, dir, entries, label) => {
    const cells = {};
    const cellActions = {};
    const labels = {};
    for (const e of entries) {
      covered.add(`${module}:${e.fn}`);
      const pin = chip.pinFor(e.fn);
      if (!pin?.port) continue;
      cells[pin.name] = cell(pin.name, e.on);
      cellActions[pin.name] = { kind: "set", target: module, values: e.values };
      labels[pin.name] = e.fn;
    }
    if (Object.keys(cells).length) rows.push({ module, fn, dir, cells, cellActions, labels, label });
  };
  const adc = state.modules.ADC && chip.blocks.adc;
  if (adc) {
    const d = resolved.results.ADC?.data || {};
    const kind = adc.vref.kind;
    if (kind !== "vdd") add("ADC", "VREF+", "input", [{ fn: "VREF+", on: !!d.vplus, values: { vref: d.vplus ? "vdd" : d.vminus ? "ext+-" : "ext+" } }], "referencia + externa");
    if (kind === "vcfg01" || kind === "pcfg") add("ADC", "VREF−", "input", [{ fn: "VREF-", on: !!d.vminus, values: { vref: d.vminus ? "ext+" : "ext+-" } }], "referencia − externa (también usa VREF+)");
  }
  const cmp = state.modules.CMP && chip.blocks.comparator;
  if (cmp?.kind === "cmxcon0") {
    const cfg = state.modules.CMP;
    for (const n of [1, 2].filter((x) => chip.has(`CM${x}CON0`))) {
      const on = !!cfg[`c${n}`];
      const ch = Number(cfg[`c${n}ch`]);
      add("CMP", `C${n} IN−`, "input", [0, 1, 2, 3].map((k) => ({ fn: `C12IN${k}-`, on: on && ch === k, values: on && ch === k ? { [`c${n}`]: false } : { [`c${n}`]: true, [`c${n}ch`]: k } })), "entrada inversora");
      const pinRef = cfg[`c${n}ref`] !== "cvref";
      add("CMP", `C${n} IN+`, "input", [{ fn: `C${n}IN+`, on: on && pinRef, values: on && pinRef ? { [`c${n}ref`]: "cvref" } : { [`c${n}`]: true, [`c${n}ref`]: "pin" } }], "entrada no inversora (sin pata: CVREF interna)");
      const oe = !!cfg[`c${n}oe`];
      add("CMP", `C${n}OUT`, "output", [{ fn: `C${n}OUT`, on: on && oe, values: { [`c${n}`]: true, [`c${n}oe`]: !(on && oe) } }], "salida del comparador");
    }
  }
  if (state.modules.VREF && chip.blocks.vref) {
    const fn = chip.pinFor("CVREF") ? "CVREF" : "VREF";
    const out = !!state.modules.VREF.output;
    add("VREF", fn, "output", [{ fn, on: out, values: { output: !out } }], "salida de la referencia de voltaje");
  }
  if (state.modules.DAC && chip.blocks.dac) {
    const out = !!state.modules.DAC.output;
    add("DAC", "DACOUT", "output", [{ fn: "DACOUT", on: out, values: { output: !out } }], "salida del DAC");
  }
  return { rows, covers: (module, fn) => covered.has(`${module}:${fn}`) };
}

/** Las patas del encapsulado con su uso, para la Package View. */
function packageView(chip, state, resolved) {
  const pkg = selectedPackage(chip, state);
  const assignments = new Map((resolved.results.PINS?.data.assignments || []).map((a) => [a.pin, a.claims]));
  const conflicts = new Set(resolved.results.PINS?.data.conflicts || []);
  return {
    name: pkg?.name,
    source: pkg?.source,
    origin: pkg?.origin,
    layout: packageLayout(pkg?.name, pkg?.pins.length || 0),
    // solo los encapsulados con datos válidos de este PIC; con uno solo no hay nada que elegir
    choices: chip.packages.map((p) => p.name),
    pins: (pkg?.pins || []).map((p) => {
      const claims = assignments.get(p.name) || [];
      return {
        pin: p.pin,
        name: p.name,
        functions: p.functions,
        power: p.power,
        use: claims.map((c) => (c.fn === "GPIO" ? c.label : c.fn)).join(" / "),
        modules: [...new Set(claims.map((c) => c.module))],
        analog: claims.some((c) => c.analog),
        state: conflicts.has(p.name) ? "conflict" : claims.length ? "used" : p.power ? "power" : "free",
        options: pinOptions(chip, state, resolved, chip.pins.find((x) => x.name === p.name) || p, claims),
      };
    }),
  };
}

/** La tabla del Pin Module (Easy Setup): una fila por pata GPIO o con nombre. */
function pinTable(chip, state, resolved) {
  const assignments = new Map((resolved.results.PINS?.data.assignments || []).map((a) => [a.pin, a.claims]));
  const pu = chip.blocks.gpio.pullup;
  const ioc = chip.blocks.gpio.ioc;
  return chip.pins
    .filter((p) => p.port && (state.pins?.[p.name] || (assignments.get(p.name) || []).length))
    .map((p) => {
      const cfg = state.pins?.[p.name] || {};
      const claims = assignments.get(p.name) || [];
      const other = claims.filter((c) => c.module !== "Pin Module");
      return {
        pin: p.name,
        module: other.length ? [...new Set(other.map((c) => c.module))].join(", ") : "Pin Module",
        function: other.length ? other.map((c) => c.fn).join(", ") : cfg.gpio === "out" ? "GPIO salida" : cfg.gpio === "in" ? "GPIO entrada" : "—",
        gpio: cfg.gpio || "",
        name: cfg.name || "",
        start: !!Number(cfg.start),
        analog: !!cfg.analog,
        wpu: !!cfg.wpu,
        ioc: cfg.ioc || "none",
        can: {
          gpio: !other.length,
          analog: anOf(p) !== undefined && !!chip.blocks.adc,
          wpu: pu.kind !== "none" && p.port === pu.port && (!pu.bits || pu.bits.includes(`WPU${p.bit}`)),
          ioc: ioc.kind !== "none" && p.port === ioc.port && (ioc.kind !== "fixed" || ioc.bits.includes(p.bit)),
          output: !p.inputOnly,
        },
      };
    });
}

function registers(chip, resolved) {
  return Object.values(resolved.registers)
    .sort((a, b) => a.address - b.address)
    .map((r) => ({
      name: r.name,
      address: chip.reg(r.name).control ? "—" : `0x${r.address.toString(16).toUpperCase().padStart(3, "0")}`,
      hex: r.hex,
      bin: r.bin,
      fields: Object.entries(r.fieldValues).map(([name, value]) => ({ name, value, width: chip.field(r.name, name).width })),
      modules: r.modules,
    }));
}

function resources(chip, state, resolved) {
  const errors = (id) => resolved.messages.filter((m) => m.module === id && m.level === "error").length;
  const project = [
    { id: "SYSTEM", title: "System Module", group: "System", fixed: true, errors: errors("SYSTEM") },
    { id: "PINS", title: "Pin Module", group: "System", fixed: true, errors: errors("PINS") },
    { id: "INTERRUPT", title: "Interrupt Module", group: "System", fixed: true, errors: 0, count: resolved.interrupts.length },
    ...Object.keys(state.modules).map((id) => ({ id, title: S.moduleById(chip, id)?.title || id, group: "Peripherals", errors: errors(id) })),
  ];
  const available = new Set(S.catalogFor(chip).map((m) => m.id));
  const groups = new Map();
  for (const r of deviceResources(chip)) {
    if (!groups.has(r.group)) groups.set(r.group, []);
    groups.get(r.group).push({ id: r.id, title: r.title, added: !!state.modules[r.id], unsupported: r.unsupported || (!available.has(r.id) ? "Todavía no hay generador para este periférico en este PIC." : undefined) });
  }
  return { project, device: [...groups].map(([group, items]) => ({ group, items })) };
}

/** El "?" de MCC: el manual de referencia de la familia para ese módulo, del .pdsc del pack. */
function withManual(chip, c) {
  const manual = manualFor(chip.docs, c.id);
  return manual ? { ...c, manual } : c;
}

/** Todo lo que necesita el webview. `meta` aporta datos del entorno (si PyxPic compila el chip, la carpeta...). */
function configBits(chip, words) {
  return words.map((word, index) => {
    const spec = chip.config[index];
    const width = spec.width ?? { baseline: 12, pic18: 8 }[chip.arch] ?? 14;
    const fields = new Map(spec.fields.map((field) => [field.name, field]));
    return {
      name: word.name,
      address: `0x${word.address.toString(16).toUpperCase()}`,
      value: hex(word.value, width),
      binary: bin(word.value, width),
      settings: word.settings.map((setting) => {
        const field = fields.get(setting.field);
        const bits = (word.value >>> field.pos) & field.mask;
        const fieldWidth = Math.max(field.width, field.mask.toString(2).length);
        return { ...setting, hex: hex(bits, fieldWidth), binary: bin(bits, fieldWidth) };
      }),
    };
  });
}

function buildView(chip, state, resolved, selected = "SYSTEM", meta = {}) {
  const destinations = S.destinationsFor(chip, meta.pyxpic);
  return {
    device: {
      name: chip.device,
      arch: chip.arch,
      memory: chip.memory,
      pack: chip.source?.pack ? `${chip.source.pack} ${chip.source.version}` : undefined,
      gpio: chip.blocks.gpio.type,
      pyxpic: destinations.some(({ id }) => id === "pyxpic"),
      // de dónde salen los datos: el .atpack (EDC y .pdsc) y, para el oscilador, el Device Pack de PyxPic
      source: meta.pack ? { pack: `${meta.pack.pack} ${meta.pack.version}`, path: meta.pack.dfp } : undefined,
      docs: chip.docs ? { datasheet: chip.docs.datasheet, errata: chip.docs.errata, product: chip.docs.product } : undefined,
      oscillator: chip.blocks.osc.limits ? (chip.blocks.osc.limits.confirmed ? "datasheet" : "sin confirmar") : "sin datos",
    },
    language: S.selectLanguage(destinations, state.language),
    destinations,
    folder: meta.folder,
    resources: resources(chip, state, resolved),
    selected,
    composer: withManual(chip, composer(chip, state, resolved, selected) || composer(chip, state, resolved, "SYSTEM")),
    grid: grid(chip, state, resolved),
    package: packageView(chip, state, resolved),
    pinTable: pinTable(chip, state, resolved),
    registers: registers(chip, resolved),
    configBits: configBits(chip, resolved.results.SYSTEM?.data.words || []),
    messages: resolved.messages,
    ok: resolved.ok,
    fosc: resolved.fosc,
  };
}

module.exports = { buildView, selectedPackage, packageLayout };
