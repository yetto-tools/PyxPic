"use strict";

// Vista previa del webview del Code Configurator fuera de VS Code, para revisarlo a ojo o con capturas (snapshot.js).
// Usa el motor real (mcc/) y los datos de prueba (test/fixtures/mcc y los Device Packs de devices/), con los colores de
// los temas de VS Code. Cada URL es un escenario nuevo, así las capturas no dependen del orden:
//   node test/visual/preview.js [puerto]
//   http://localhost:5179/?scenario=876a-hs&theme=dark      (los escenarios y temas están abajo)
// Los clics en la página también funcionan: cada pestaña del navegador tiene su propio estado.

const http = require("node:http");
const fs = require("node:fs");
const path = require("node:path");
const { chip: loadChip } = require("../mcc-helpers");
const S = require("../../mcc/state");
const calc = require("../../mcc/calc");
const { buildView } = require("../../mcc/view");

const ROOT = path.join(__dirname, "..", "..");

/** Escenarios: un PIC y una función que prepara el modelo. */
const SCENARIOS = {
  "887-vacio": { device: "pic16f887", setup: () => {} },
  // encapsulados de 4 lados (solo los que el PIC tiene con datos del datasheet aparecen en el selector)
  "18f4550-tqfp": { device: "pic18f4550", setup: (c, s) => { s.package = "TQFP44"; } },
  "18f4550-qfn": { device: "pic18f4550", setup: (c, s) => { s.package = "QFN44"; } },
  "18f452-plcc": { device: "pic18f452", setup: (c, s) => { s.package = "PLCC44"; } },
  "18f1220-qfn": { device: "pic18f1220", setup: (c, s) => { s.package = "QFN28"; } },
  // 68 y 80 patas: 17 y 20 por lado
  "18f6680-plcc68": { device: "pic18f6680", setup: (c, s) => { s.package = "PLCC68"; } },
  "18f8720-tqfp80": { device: "pic18f8720", setup: (c, s) => { s.package = "TQFP80"; } },
  // ventana angosta: la Package View abierta como panel con el botón "Encapsulado" (capturar a 800x600)
  "18f8720-panel": { device: "pic18f8720", ui: { showPackage: true }, setup: (c, s) => { s.package = "TQFP80"; } },
  // PIC16 con grados de velocidad: el 16F877-04 no llega a 20 MHz en HS
  "877-grados": {
    device: "pic16f877",
    setup: (c, s) => {
      S.setValue(s, "SYSTEM", "clock.source", "HS");
      S.setValue(s, "SYSTEM", "clock.hz", 20e6);
    },
  },
  // PIC18 con PLL: cristal de 20 MHz → PLLDIV 5 → 96 MHz → CPUDIV 2 = 48 MHz
  "18f4550-pll": {
    device: "pic18f4550",
    setup: (c, s) => {
      S.setValue(s, "SYSTEM", "clock.source", "HSPLL_HS");
      S.setValue(s, "SYSTEM", "clock.hz", 20e6);
      S.SYSTEM.fitClock(c, s.system);
      s.system.config.CPUDIV = "OSC1_PLL2";
      s.system.config.USBDIV = "2";
    },
  },
  // PIC18: interrupciones con prioridad alta/baja (dos vectores)
  "18f4550-prioridades": {
    device: "pic18f4550",
    selected: "INTERRUPT",
    setup: (c, s) => {
      S.setValue(s, "SYSTEM", "clock.source", "HS");
      S.setValue(s, "SYSTEM", "clock.hz", 20e6);
      for (const m of ["TMR0", "TMR1", "EUSART", "EXT_INT"]) S.addModule(s, c, m);
      for (const m of ["TMR0", "TMR1", "EUSART"]) s.modules[m].interrupt = true;
      s.interruptPriority = { enabled: true, low: ["TMR1_ISR", "EUSART_Receive_ISR"] };
    },
  },
  "876a-hs": {
    device: "pic16f876a",
    setup: (c, s) => {
      S.setValue(s, "SYSTEM", "clock.source", "HS");
      S.setValue(s, "SYSTEM", "clock.hz", 20e6);
      for (const m of ["EUSART", "PWM1", "TMR0"]) S.addModule(s, c, m);
      S.setValue(s, "PINS", "RB0.gpio", "out");
      S.setValue(s, "PINS", "RB0.name", "LED");
      S.setValue(s, "PINS", "RB1.gpio", "in");
    },
  },
  "887-conflicto": {
    device: "pic16f887",
    selected: "PINS",
    tab: "grid",
    setup: (c, s) => {
      for (const m of ["EUSART", "ADC", "I2C", "PWM1", "TMR1"]) S.addModule(s, c, m);
      S.setValue(s, "ADC", "channels", [0, 1, 5, 12]);
      S.setValue(s, "PINS", "RC6.gpio", "out");
      S.setValue(s, "PINS", "RD0.gpio", "out");
      S.setValue(s, "PINS", "RD0.name", "LED_ROJO");
      S.setValue(s, "PINS", "RB1.gpio", "in");
      S.setValue(s, "PINS", "RB1.wpu", true);
    },
  },
  "887-analogico": {
    device: "pic16f887",
    selected: "CMP",
    tab: "grid",
    setup: (c, s) => {
      for (const m of ["ADC", "CMP", "VREF"]) S.addModule(s, c, m);
      S.setValue(s, "ADC", "channels", [0, 5]);
      S.setValue(s, "ADC", "vref", "ext+");
      S.setValue(s, "CMP", "c1ch", 1);
      S.setValue(s, "CMP", "c1oe", true);
      S.setValue(s, "VREF", "output", true);
    },
  },
  "12f752-dac": { device: "pic12f752", selected: "DAC", tab: "grid", setup: (c, s) => { S.addModule(s, c, "DAC"); S.setValue(s, "DAC", "output", true); } },
  "876a-eusart": { device: "pic16f876a", selected: "EUSART", setup: (c, s) => S.addModule(s, c, "EUSART") },
};

/** Colores de los temas de VS Code que usa el webview (los mismos nombres de variable que inyecta VS Code). */
const THEMES = {
  dark: { "editor-background": "#1f1f1f", "sideBar-background": "#181818", "editorWidget-background": "#252526", foreground: "#cccccc", descriptionForeground: "#9d9d9d", "panel-border": "#2b2b2b", focusBorder: "#0078d4", "button-background": "#0078d4", "button-foreground": "#ffffff", "input-background": "#313131", "input-foreground": "#cccccc", "dropdown-background": "#313131", "dropdown-foreground": "#cccccc", "dropdown-border": "#3c3c3c", "list-hoverBackground": "#2a2d2e", "list-activeSelectionBackground": "#04395e", "list-activeSelectionForeground": "#ffffff", "badge-background": "#616161", "badge-foreground": "#ffffff", "charts-green": "#89d185", "charts-blue": "#3794ff", "charts-orange": "#d18616", "testing-iconPassed": "#73c991", "editorWarning-foreground": "#cca700", "editorError-foreground": "#f14c4c", "editorInfo-foreground": "#3794ff", "textLink-foreground": "#4daafc" },
  light: { "editor-background": "#ffffff", "sideBar-background": "#f8f8f8", "editorWidget-background": "#f3f3f3", foreground: "#3b3b3b", descriptionForeground: "#717171", "panel-border": "#e5e5e5", focusBorder: "#005fb8", "button-background": "#005fb8", "button-foreground": "#ffffff", "input-background": "#ffffff", "input-foreground": "#3b3b3b", "dropdown-background": "#ffffff", "dropdown-foreground": "#3b3b3b", "dropdown-border": "#cecece", "list-hoverBackground": "#f2f2f2", "list-activeSelectionBackground": "#e8e8e8", "list-activeSelectionForeground": "#000000", "badge-background": "#cccccc", "badge-foreground": "#3b3b3b", "charts-green": "#388a34", "charts-blue": "#1a85ff", "charts-orange": "#d18616", "testing-iconPassed": "#388a34", "editorWarning-foreground": "#bf8803", "editorError-foreground": "#e51400", "editorInfo-foreground": "#1a85ff", "textLink-foreground": "#005fb8" },
  "high-contrast": { "editor-background": "#000000", "sideBar-background": "#000000", "editorWidget-background": "#0c141f", foreground: "#ffffff", descriptionForeground: "#ffffffcc", "panel-border": "#6fc3df", focusBorder: "#f38518", "button-background": "#000000", "button-foreground": "#ffffff", "input-background": "#000000", "input-foreground": "#ffffff", "dropdown-background": "#000000", "dropdown-foreground": "#ffffff", "dropdown-border": "#6fc3df", "list-hoverBackground": "#000000", "list-activeSelectionBackground": "#000000", "list-activeSelectionForeground": "#ffffff", "badge-background": "#000000", "badge-foreground": "#ffffff", "charts-green": "#89d185", "charts-blue": "#3794ff", "charts-orange": "#d18616", "testing-iconPassed": "#73c991", "editorWarning-foreground": "#ffd700", "editorError-foreground": "#f48771", "editorInfo-foreground": "#3794ff", "textLink-foreground": "#21a6ff" },
};

const themeCss = (name) => `:root{${Object.entries(THEMES[name] || THEMES.dark).map(([k, v]) => `--vscode-${k}:${v}`).join(";")};--vscode-font-family:"Segoe UI",system-ui,sans-serif;--vscode-editor-font-family:Consolas,"Cascadia Mono",monospace}`;

/** Una sesión por pestaña del navegador (identificador en la URL de los mensajes). */
const sessions = new Map();

function newSession(name) {
  const sc = SCENARIOS[name] || SCENARIOS["887-vacio"];
  const chip = loadChip(sc.device);
  const state = S.newState(chip);
  sc.setup(chip, state);
  return { chip, state, selected: sc.selected || "SYSTEM" };
}

function view(session) {
  const { chip, state } = session;
  // el pack de la familia del chip (como lo muestra la extensión), no siempre el de PIC16
  const [pack, version] = chip.source?.pack && chip.source?.version ? [chip.source.pack, chip.source.version] : ["PIC16Fxxx_DFP", "1.9.176"];
  return buildView(chip, state, S.resolve(chip, state), session.selected, { pyxpic: true, folder: "vista-previa", pack: { pack, version, dfp: `~/.mchp_packs/Microchip.${pack}.${version}.atpack` } });
}

/** Lo mismo que hace mcc/panel.js con cada mensaje del webview (sin diálogos de VS Code). */
function onMessage(session, m) {
  const { chip, state } = session;
  switch (m.type) {
    case "select":
      session.selected = m.id;
      break;
    case "add":
      if (!S.addModule(state, chip, m.id)) session.selected = m.id;
      break;
    case "remove":
      S.removeModule(state, m.id);
      if (session.selected === m.id) session.selected = "SYSTEM";
      break;
    case "set": {
      S.setValue(state, m.target, m.key, m.valueType === "hz" && typeof m.value === "string" ? calc.parseHz(m.value) ?? m.value : m.value);
      if (m.target === "SYSTEM" && (m.key === "clock.source" || m.key === "clock.grade")) S.SYSTEM.fitClock(chip, state.system);
      break;
    }
    case "grid":
      if (m.action.kind === "gpio") {
        const now = state.pins?.[m.pin]?.gpio;
        S.setValue(state, "PINS", `${m.pin}.gpio`, now === m.action.dir ? undefined : m.action.dir);
      } else if (m.action.kind === "adc" && state.modules.ADC) {
        const ch = chip.blocks.adc.channels.find((c) => c.pin === m.pin).n;
        const list = new Set(state.modules.ADC.channels.map(Number));
        list.has(ch) ? list.delete(ch) : list.add(ch);
        state.modules.ADC.channels = [...list].sort((a, b) => a - b);
      }
      break;
    case "pin": {
      const a = m.action;
      if (a.kind === "gpio") onMessage(session, { type: "grid", action: a, pin: m.pin });
      else if (a.kind === "free") S.freePin(state, chip, m.pin);
      else if (a.kind === "remove") S.removeModule(state, a.id);
      else if (a.kind === "set") {
        for (const [k, v] of Object.entries(a.values || {})) S.setValue(state, a.target, k, v);
        session.selected = a.target;
      }
      else if (a.kind === "module") {
        if (!state.modules[a.id]) S.addModule(state, chip, a.id);
        for (const [k, v] of Object.entries(a.set || {})) S.setValue(state, a.id, k, v);
        session.selected = a.id;
      } else if (a.kind === "system") S.setValue(state, "SYSTEM", a.key, a.value);
      else if (a.kind === "select") session.selected = a.id;
      break;
    }
    case "reset":
      if (m.scope === "all") S.resetAll(state, chip);
      else S.resetModule(state, chip, m.id);
      break;
    case "destination":
    case "language": {
      const destinations = S.destinationsFor(chip, true);
      const language = m.type === "destination" ? destinations.find(({ id }) => id === m.value)?.languages[0] : m.value;
      state.language = S.selectLanguage(destinations, language ?? state.language);
      break;
    }
    case "interruptPriority": {
      // PIC18: prioridades alta/baja (RCON.IPEN)
      if (chip.interrupts.priority) state.interruptPriority = { ...(state.interruptPriority || { low: [] }), enabled: !!m.enabled };
      break;
    }
    case "interruptLevel": {
      const prio = (state.interruptPriority ||= { enabled: true, low: [] });
      const low = new Set(prio.low || []);
      if (m.level === "low") low.add(m.isr);
      else low.delete(m.isr);
      prio.low = [...low];
      break;
    }
    case "package":
      if (chip.packages.some((p) => p.name === m.value)) state.package = m.value;
      break;
    default:
      break;
  }
}

function page(url) {
  const scenario = url.searchParams.get("scenario") || "887-vacio";
  const theme = url.searchParams.get("theme") || "dark";
  const id = `${scenario}-${Date.now()}-${Math.random().toString(36).slice(2)}`;
  sessions.set(id, newSession(scenario));
  const tab = SCENARIOS[scenario]?.tab;
  // la misma política que el panel real (mcc/panel.js): los style="" escritos en el HTML se ignoran, y así las capturas lo detectan
  const nonce = Math.random().toString(36).slice(2);
  return `<!doctype html><html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'self' 'nonce-${nonce}'; script-src 'nonce-${nonce}'; connect-src 'self'; img-src 'self' data:"><style nonce="${nonce}">${themeCss(theme)}</style><link rel="stylesheet" href="/media/mcc.css"><title>MCC · ${scenario} · ${theme}</title></head>
<body${theme === "high-contrast" ? ' class="vscode-high-contrast"' : ""}><div id="app" class="app"></div>
<script nonce="${nonce}">
${tab || SCENARIOS[scenario]?.ui ? `sessionStorage.s = ${JSON.stringify(JSON.stringify({ ...(tab ? { bottomTab: tab } : {}), ...SCENARIOS[scenario]?.ui }))};` : "sessionStorage.removeItem('s');"}
window.acquireVsCodeApi = () => ({
  getState: () => JSON.parse(sessionStorage.s || "{}"),
  setState: (s) => { sessionStorage.s = JSON.stringify(s); },
  postMessage: (m) => fetch("/msg?id=${id}", { method: "POST", body: JSON.stringify(m) }).then((r) => r.json()).then((v) => window.postMessage({ type: "view", view: v }, "*")),
});
</script><script nonce="${nonce}" src="/media/mcc.js"></script></body></html>`;
}

function start(port = 5179) {
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, "http://localhost");
    if (req.method === "POST" && url.pathname === "/msg") {
      let body = "";
      req.on("data", (c) => (body += c));
      req.on("end", () => {
        const session = sessions.get(url.searchParams.get("id"));
        if (!session) {
          res.statusCode = 404;
          res.end("{}");
          return;
        }
        onMessage(session, JSON.parse(body));
        res.setHeader("content-type", "application/json");
        res.end(JSON.stringify(view(session)));
      });
      return;
    }
    if (url.pathname.startsWith("/media/")) {
      const file = path.join(ROOT, url.pathname);
      if (!file.startsWith(path.join(ROOT, "media")) || !fs.existsSync(file)) {
        res.statusCode = 404;
        res.end();
        return;
      }
      res.setHeader("content-type", file.endsWith(".css") ? "text/css" : "text/javascript");
      res.end(fs.readFileSync(file));
      return;
    }
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end(page(url));
  });
  return new Promise((resolve) => server.listen(port, "127.0.0.1", () => resolve(server)));
}

module.exports = { start, SCENARIOS, THEMES };

if (require.main === module) {
  const port = Number(process.argv[2]) || 5179;
  start(port).then(() => {
    console.log(`Vista previa del Code Configurator: http://localhost:${port}/`);
    console.log(`Escenarios: ${Object.keys(SCENARIOS).join(", ")} · temas: ${Object.keys(THEMES).join(", ")}`);
  });
}
