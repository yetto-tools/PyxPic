"use strict";

// Capturas del Code Configurator en varias resoluciones y temas, para la revisión visual (también la de impeccable).
//   npm run test:visual                         todo: escenarios x resoluciones x temas
//   node test/visual/snapshot.js --out DIR --scenarios 876a-hs --sizes 1366x768,800x600 --themes dark,light
// Usa Edge o Chrome en modo headless (sin instalar nada). Deja las PNG y un index.html con todas en DIR
// (por omisión, una carpeta temporal) y dice dónde quedaron.

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFile } = require("node:child_process");
const { start, SCENARIOS, THEMES } = require("./preview");

/** Resoluciones: escritorio grande, portátil, tablet, ventana pequeña y el panel de VS Code partido en dos. */
const SIZES = { "1920x1080": "escritorio", "1366x768": "portátil", "1024x768": "tablet", "800x600": "ventana pequeña", "640x900": "panel partido" };

function findBrowser() {
  const candidates = [
    process.env.PYXPIC_BROWSER,
    "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
    "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
    "C:/Program Files/Google/Chrome/Application/chrome.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
    "/usr/bin/microsoft-edge",
  ].filter(Boolean);
  return candidates.find((c) => fs.existsSync(c));
}

function shot(browser, url, file, [w, h]) {
  return new Promise((resolve) => {
    const args = ["--headless=new", "--disable-gpu", "--hide-scrollbars", `--window-size=${w},${h}`, "--virtual-time-budget=4000", `--screenshot=${file}`, url];
    execFile(browser, args, { timeout: 60000 }, (error) => resolve(!error && fs.existsSync(file)));
  });
}

function arg(name, fallback) {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
}

async function main() {
  const browser = findBrowser();
  if (!browser) {
    console.error("No se encontró Edge ni Chrome; indica uno con PYXPIC_BROWSER=ruta.");
    process.exit(1);
  }
  const out = path.resolve(arg("out", path.join(os.tmpdir(), "pyxpic-mcc-capturas")));
  const scenarios = arg("scenarios", Object.keys(SCENARIOS).join(",")).split(",");
  const sizes = arg("sizes", Object.keys(SIZES).join(",")).split(",");
  const themes = arg("themes", "dark,light").split(",");
  fs.mkdirSync(out, { recursive: true });
  const port = 5179 + Math.floor(Math.random() * 500);
  const server = await start(port);
  const shots = [];
  try {
    for (const scenario of scenarios) {
      for (const theme of themes) {
        for (const size of sizes) {
          const file = path.join(out, `${scenario}_${theme}_${size}.png`);
          const ok = await shot(browser, `http://127.0.0.1:${port}/?scenario=${scenario}&theme=${theme}`, file, size.split("x").map(Number));
          shots.push({ scenario, theme, size, file: path.basename(file), ok });
          console.log(`${ok ? "✓" : "✗"} ${scenario} · ${theme} · ${size}`);
        }
      }
    }
  } finally {
    server.close();
  }
  // hoja de contacto: todas las capturas juntas, por escenario y tema
  const html = `<!doctype html><meta charset="utf-8"><title>Code Configurator · capturas</title>
<style>body{font:14px system-ui;margin:24px;background:#111;color:#ddd}h2{margin:32px 0 8px}figure{display:inline-block;margin:0 16px 16px 0;vertical-align:top}img{max-width:480px;border:1px solid #444}figcaption{color:#999;font-size:12px}</style>
<h1>Code Configurator · ${shots.length} capturas</h1>
${scenarios.map((sc) => themes.map((th) => `<h2>${sc} · ${th}</h2>${shots.filter((s) => s.scenario === sc && s.theme === th).map((s) => `<figure><a href="${s.file}"><img src="${s.file}" loading="lazy"></a><figcaption>${s.size} · ${SIZES[s.size] || ""}${s.ok ? "" : " · falló"}</figcaption></figure>`).join("")}`).join("")).join("")}`;
  fs.writeFileSync(path.join(out, "index.html"), html);
  console.log(`\nCapturas en ${out}\nHoja de contacto: ${path.join(out, "index.html")}`);
  if (shots.some((s) => !s.ok)) process.exitCode = 1;
}

if (require.main === module) main();

module.exports = { SIZES, THEMES };
