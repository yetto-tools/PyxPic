"use strict";

// Capa 2 del Code Configurator: el modelo del proyecto (pyxpic.mcc.json) y su resolución. Cada módulo (mcc/modules/*.js)
// dice qué campos de registro escribe y qué patas pide; aquí se combinan los registros compartidos (OPTION_REG lo tocan
// TMR0 y las pull-ups; ADCON1 el ADC y el Pin Module), se detectan choques y se juntan los mensajes de todos.
// Sin VS Code: se prueba con `node --test`.

const SYSTEM = require("./modules/system");
const PINS = require("./modules/pins");
const { TMR0, TMR1, TMR2, TMR3 } = require("./modules/timers");
const { ADC } = require("./modules/adc");
const { EUSART } = require("./modules/eusart");
const { pwmModule, ccpModule } = require("./modules/ccp");
const { MSSP_I2C, MSSP_SPI } = require("./modules/mssp");
const { CMP, VREF, MEMORY, EXT_INT, DAC } = require("./modules/misc");
const { bin, hex } = require("./modules/util");

const FILE = "pyxpic.mcc.json";
const VERSION = 1;

/** Los módulos que se pueden agregar a este chip (Device Resources), en el orden de la lista. */
function catalogFor(chip) {
  const list = [TMR0, TMR1, TMR2, TMR3, ADC, EUSART];
  for (const ccp of chip.blocks.ccp) list.push(pwmModule(ccp), ccpModule(ccp));
  list.push(MSSP_I2C, MSSP_SPI, CMP, VREF, DAC, MEMORY, EXT_INT);
  return list.filter((m) => m.available(chip));
}

const moduleById = (chip, id) => (id === "SYSTEM" ? SYSTEM : id === "PINS" ? PINS : catalogFor(chip).find((m) => m.id === id));

/** El backend de Python y BASIC de PyxPic admite PIC de gama media clásica. */
const DESTINATIONS = [
  { id: "xc8", label: "XC8 / PIC-AS", languages: ["c", "asm"] },
  { id: "pyxpic", label: "PyxPic", languages: ["basic", "python"] },
];

const languagesFor = (chip) => chip.arch === "mid-range" ? DESTINATIONS.flatMap(({ languages }) => languages) : DESTINATIONS[0].languages;

function destinationsFor(chip, pyxpic) {
  return DESTINATIONS
    .filter(({ id }) => id !== "pyxpic" || pyxpic)
    .map((destination) => ({ ...destination, languages: destination.languages.filter((language) => languagesFor(chip).includes(language)) }))
    .filter(({ languages }) => languages.length);
}

function selectLanguage(destinations, language) {
  return destinations.some((destination) => destination.languages.includes(language)) ? language : destinations[0].languages[0];
}

function newState(chip, { language = "c" } = {}) {
  if (!languagesFor(chip).includes(language)) language = "c";
  return { version: VERSION, device: chip.device, package: chip.packages[0]?.name, language, system: safeBorv(chip, SYSTEM.defaults(chip)), pins: {}, modules: {}, order: [] };
}

/** Agrega un módulo (y los que necesita, como TMR2 para un PWM). Devuelve un texto de error o `undefined`. */
function addModule(state, chip, id) {
  const m = moduleById(chip, id);
  if (!m || m.fixed) return `${id} no se puede agregar en ${chip.device}.`;
  if (state.modules[id]) return undefined;
  const clash = m.exclusive && Object.keys(state.modules).find((other) => other !== id && moduleById(chip, other)?.exclusive === m.exclusive);
  if (clash) return `${id} y ${clash} usan el mismo hardware (${m.exclusive}); quita ${clash} primero.`;
  for (const need of m.needs || []) if (!state.modules[need]) addModule(state, chip, need);
  state.modules[id] = m.defaults(chip, state);
  state.order = [...(state.order || []).filter((x) => x !== id), id];
  return undefined;
}

/**
 * Valores por omisión seguros del System Module: los del chip (reloj por omisión, WDT y LVP apagados) con la frecuencia
 * dentro del rango del modo, y apagando lo que el datasheet no garantiza a esa frecuencia (BOR por encima de 14 MHz
 * en el 16F87XA, D001A). Así "Restablecer" deja una configuración sin errores ni avisos del datasheet.
 */
function safeSystem(chip) {
  const system = SYSTEM.defaults(chip);
  SYSTEM.fitClock(chip, system);
  for (const row of chip.datasheet?.supply || []) {
    if (!row.when || Number(system.clock.hz) <= row.fmax_hz) continue;
    for (const key of Object.keys(row.when)) {
      const field = chip.config.flatMap((w) => w.fields).find((f) => f.name === key);
      if (field?.values.some((v) => v.name === "OFF")) system.config[key] = "OFF";
    }
  }
  safeBorv(chip, system);
  return system;
}

/**
 * PIC18F: el BORV de fábrica puede ser uno que el datasheet da solo para PIC18LF o como N/A (2,05 V en el 18F4550, que pide
 * 4,2 V; BORV = 25 en el 18F8720): se cambia por el VBOR especificado más bajo. Lo usan un proyecto nuevo y Restablecer.
 */
function safeBorv(chip, system) {
  const borv = SYSTEM.configWords(chip, system).flatMap((w) => w.settings).find((s) => s.field === "BORV")?.value;
  const entry = Array.isArray(chip.datasheet?.vbor) ? chip.datasheet.vbor.find((v) => v.when?.BORV === borv) : undefined;
  const floor = Math.min(...(chip.datasheet?.supply || []).filter((r) => !r.when).map((r) => r.vdd_min));
  if (entry && (entry.reserved || entry.max < floor)) {
    const safe = SYSTEM.safeBorv(chip);
    if (safe) system.config.BORV = safe;
  }
  return system;
}

/** Vuelve un módulo (SYSTEM, PINS o un periférico) a sus valores por omisión. */
function resetModule(state, chip, id) {
  if (id === "SYSTEM") state.system = safeSystem(chip);
  else if (id === "PINS") state.pins = {};
  else if (id === "INTERRUPT") {
    for (const cfg of Object.values(state.modules)) if ("interrupt" in cfg) cfg.interrupt = false;
  } else {
    const m = moduleById(chip, id);
    if (m && state.modules[id]) state.modules[id] = m.defaults(chip, state);
  }
}

/** Todo como recién creado (sin patas ni periféricos), conservando el lenguaje y el registro de lo generado. */
function resetAll(state, chip) {
  const fresh = newState(chip, { language: state.language });
  fresh.system = safeSystem(chip);
  for (const key of Object.keys(state)) if (key !== "generated") delete state[key];
  Object.assign(state, fresh);
}

/**
 * Deja de usar una pata: quita su GPIO y su nombre y, si es un canal del ADC, lo saca de la lista. Devuelve lo que no se
 * suelta solo: `{ modules }` (periféricos que la ocupan; quitarlos se confirma) y `{ system }` (funciones de los
 * fusibles o del reloj, como MCLR u OSC1, que se cambian en el System Module).
 */
function freePin(state, chip, pin, resolved = resolve(chip, state)) {
  delete state.pins?.[pin];
  const channel = chip.blocks.adc?.channels.find((c) => c.pin === pin)?.n;
  if (channel !== undefined && state.modules.ADC) state.modules.ADC.channels = (state.modules.ADC.channels || []).map(Number).filter((n) => n !== channel);
  const claims = resolved.results.PINS?.data.assignments.find((a) => a.pin === pin)?.claims || [];
  const modules = [...new Set(claims.filter((c) => !["Pin Module", "SYSTEM"].includes(c.module) && !(c.module === "ADC" && c.analog && /^AN\d+$/.test(c.fn))).map((c) => c.module))];
  const system = claims.filter((c) => c.module === "SYSTEM").map((c) => c.fn);
  return { modules, system };
}

function removeModule(state, id) {
  delete state.modules[id];
  state.order = (state.order || []).filter((x) => x !== id);
}

/** Escribe `value` en `key` (con puntos: `clock.hz`) del módulo `target`; para PINS `key` es `RA0.gpio`. */
function setValue(state, target, key, value) {
  const root = target === "SYSTEM" ? state.system : target === "PINS" ? (state.pins ||= {}) : state.modules[target];
  if (!root) return;
  const parts = key.split(".");
  let node = root;
  for (const p of parts.slice(0, -1)) node = node[p] ||= {};
  const last = parts.at(-1);
  if (value === undefined || value === null || value === "") delete node[last];
  else node[last] = value;
  if (target === "PINS") {
    // una pata sin nada configurado desaparece del modelo
    const pin = parts[0];
    if (state.pins[pin] && !Object.keys(state.pins[pin]).length) delete state.pins[pin];
  }
}

/** Valor de reset de un registro desde su `por` del EDC (`00--0000`, `xxxx xxxx`): lo desconocido se toma como 0. */
function resetValue(def) {
  const text = String(def.reset || "").replace(/\s+/g, "");
  if (!text) return 0;
  let value = 0;
  for (const ch of text) value = (value << 1) | (ch === "1" ? 1 : 0);
  return value;
}

/** Combina las escrituras de todos los módulos en un valor por registro. */
function mergeRegisters(chip, results, messages) {
  const regs = {};
  for (const [module, r] of Object.entries(results)) {
    for (const w of r.writes || []) {
      const def = chip.reg(w.reg);
      if (!def) {
        messages.push({ level: "error", module, text: `${module}: ${chip.device} no tiene el registro ${w.reg}.` });
        continue;
      }
      const entry = (regs[w.reg] ||= { name: w.reg, address: def.address, width: def.width || 8, value: resetValue(def), owners: {}, modules: [] });
      if (!entry.modules.includes(module)) entry.modules.push(module);
      const key = w.field || "*";
      const prev = entry.owners[key];
      if (prev && prev.module !== module && prev.value !== w.value) {
        messages.push({ level: "error", module, text: `${w.reg}${w.field ? `.${w.field}` : ""}: ${prev.module} pide ${prev.value} y ${module} pide ${w.value}.` });
      }
      entry.owners[key] = { module, value: w.value };
      if (w.field) {
        const f = chip.field(w.reg, w.field);
        if (!f) {
          messages.push({ level: "error", module, text: `${module}: ${w.reg} no tiene el campo ${w.field} en ${chip.device}.` });
          continue;
        }
        const mask = ((1 << f.width) - 1) << f.pos;
        entry.value = (entry.value & ~mask) | ((w.value << f.pos) & mask);
      } else {
        entry.value = w.value & ((1 << entry.width) - 1);
      }
    }
  }
  for (const entry of Object.values(regs)) {
    const def = chip.reg(entry.name);
    entry.fieldValues = {};
    const fields = Object.entries(def.fields || {}).sort((a, b) => b[1].pos - a[1].pos);
    for (const [name, f] of fields) entry.fieldValues[name] = (entry.value >> f.pos) & ((1 << f.width) - 1);
    entry.hex = hex(entry.value, entry.width);
    entry.bin = bin(entry.value, entry.width);
  }
  return regs;
}

/** Orden de resolución: SYSTEM, los módulos (cada uno después de los que necesita) y PINS al final. */
function resolutionOrder(chip, state) {
  const ids = Object.keys(state.modules).filter((id) => moduleById(chip, id));
  const ordered = [];
  const visit = (id, seen = new Set()) => {
    if (ordered.includes(id) || seen.has(id) || !state.modules[id]) return;
    seen.add(id);
    for (const need of moduleById(chip, id).needs || []) visit(need, seen);
    ordered.push(id);
  };
  for (const id of ids) visit(id);
  return ordered;
}

/**
 * Resuelve todo el modelo: `{ fosc, results: { SYSTEM, TMR0..., PINS }, registers, messages, resources, added }`.
 * Es lo que muestra la interfaz (Composer, Pin Manager, Register View, Notifications) y lo que usan los generadores.
 */
function resolve(chip, state) {
  const messages = [];
  const results = {};
  const ctx = { chip, state, results, fosc: Number(state.system.clock.hz) || 4e6 };
  const run = (id, mod, cfg) => {
    try {
      results[id] = mod.resolve(chip, cfg, ctx);
    } catch (error) {
      results[id] = { claims: [], writes: [], init: [], messages: [{ level: "error", text: `${id}: ${error.message}` }], info: [], data: {} };
    }
    for (const m of results[id].messages || []) messages.push({ module: id, ...m });
  };
  run("SYSTEM", SYSTEM, state.system);
  // con PLL o divisores de CPU (PIC18) Fosc no es la frecuencia de entrada: los periféricos usan la que calcula SYSTEM
  if (results.SYSTEM.data?.fosc) ctx.fosc = results.SYSTEM.data.fosc;
  for (const id of resolutionOrder(chip, state)) run(id, moduleById(chip, id), state.modules[id]);
  for (const id of Object.keys(state.modules)) if (!moduleById(chip, id)) messages.push({ level: "error", module: id, text: `${id} no existe en ${chip.device}; quítalo.` });
  run("PINS", PINS, state.pins);
  const registers = mergeRegisters(chip, results, messages);
  ctx.registers = registers;
  // PIC18 con prioridades (RCON.IPEN): cada interrupción va al vector alto (0x0008) o al bajo (0x0018); la que no tiene
  // bit de prioridad (INT0) siempre es alta
  const prio = chip.interrupts.priority && state.interruptPriority?.enabled ? state.interruptPriority : undefined;
  const interrupts = Object.entries(results).flatMap(([module, r]) => (r.interrupts || []).map((i) => ({ ...i, module, level: prio ? (i.priority && (prio.low || []).includes(i.isr) ? "low" : "high") : undefined })));
  return { ctx, fosc: ctx.fosc, results, registers, messages, interrupts, priority: !!prio, ok: !messages.some((m) => m.level === "error") };
}

/** Lee `pyxpic.mcc.json` (texto) con valores por omisión para lo que falte. */
function parse(text, chip) {
  const raw = JSON.parse(text);
  if (raw.version !== VERSION) throw new Error(`${FILE}: versión ${raw.version} no soportada (se esperaba ${VERSION})`);
  const state = newState(chip, { language: raw.language });
  return { ...state, ...raw, language: state.language, system: { ...state.system, ...raw.system, clock: { ...state.system.clock, ...raw.system?.clock }, config: { ...state.system.config, ...raw.system?.config } }, pins: raw.pins || {}, modules: raw.modules || {} };
}

const serialize = (state) => `${JSON.stringify(state, null, 2)}\n`;

module.exports = { languagesFor, destinationsFor, selectLanguage, FILE, VERSION, SYSTEM, PINS, catalogFor, moduleById, newState, addModule, removeModule, freePin, resetModule, resetAll, safeSystem, setValue, resolve, resetValue, parse, serialize };
