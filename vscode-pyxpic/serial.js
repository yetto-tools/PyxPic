"use strict";

const crypto = require("node:crypto");
const vscodeApi = require("vscode");
const { formatLine } = require("./media/serial-view");

/** La versión del formato de `pyxpic monitor --format jsonl` y `--list --format json` que esta vista entiende (docs/monitor-serial.md). */
const FORMAT_VERSION = 1;
const MAX_LINES = 2000;

function escapeHtml(value) {
  return String(value).replace(/[&<>"']/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[char]);
}

/** Los puertos de `pyxpic monitor --list --format json`. */
function parsePorts(text) {
  try {
    const report = JSON.parse(String(text));
    if (report.version !== FORMAT_VERSION) return { ok: false, error: `La versión ${report.version} de la lista de puertos no la entiende esta extensión (entiende la ${FORMAT_VERSION}): actualiza la extensión o la CLI.` };
    return { ok: true, ports: (report.ports || []).map((p) => ({ name: String(p.name), label: p.product ? `${p.name} · ${p.product}` : String(p.name) })) };
  } catch {
    return { ok: false, error: "La CLI no devolvió la lista de puertos (JSON)." };
  }
}

/** Una línea de `--format jsonl` como algo que mostrar: { kind: "data"|"info"|"error", text, t_ms }. Lo que no se entiende se muestra tal cual. */
function parseEvent(line) {
  let event;
  try {
    event = JSON.parse(line);
  } catch {
    return { kind: "info", text: line };
  }
  if (event.version !== FORMAT_VERSION) return { kind: "error", text: `Evento con la versión ${event.version}, que esta extensión no entiende: actualiza la extensión o la CLI.` };
  if (event.type === "data") return { kind: "data", text: String(event.text ?? ""), hex: String(event.hex ?? ""), t_ms: event.t_ms };
  if (event.type === "closed") return { kind: "error", text: String(event.message ?? ""), eventType: event.type };
  return { kind: "info", text: String(event.message ?? ""), eventType: event.type };
}

/** Los argumentos de `pyxpic monitor` para una sesión. `opts`: { port, sim, baud, filter, seconds, eol, sendHex }. */
function buildArgs(opts) {
  const args = ["monitor"];
  if (opts.sim) args.push("--sim", opts.sim, "--seconds", String(opts.seconds || 5));
  else args.push("--port", opts.port, "--baud", String(opts.baud || 9600));
  args.push("--format", "jsonl");
  if (opts.filter) args.push("--filter", opts.filter);
  // parámetros de la trama y del flujo: solo se pasan los que no son los de la CLI por omisión (8N1, sin control de flujo)
  if (!opts.sim) {
    if (opts.dataBits && Number(opts.dataBits) !== 8) args.push("--data-bits", String(opts.dataBits));
    if (opts.parity && opts.parity !== "none") args.push("--parity", opts.parity);
    if (opts.stopBits && Number(opts.stopBits) !== 1) args.push("--stop-bits", String(opts.stopBits));
    if (opts.flow && opts.flow !== "none") args.push("--flow", opts.flow);
  }
  if (opts.eol) args.push("--eol", opts.eol);
  if (opts.sendHex) args.push("--send-encoding", "hex");
  if (opts.reconnect && !opts.sim) args.push("--reconnect");
  return args;
}

/** Parte la salida de un proceso en líneas completas (un tramo puede traer media línea). */
function lineSplitter(onLine) {
  let rest = "";
  return (chunk) => {
    rest += String(chunk);
    const parts = rest.split(/\r?\n/);
    rest = parts.pop();
    parts.filter(Boolean).forEach(onLine);
  };
}

function html(webview, extensionUri, model) {
  const css = webview.asWebviewUri(vscodeApi.Uri.joinPath(extensionUri, "media", "serial.css"));
  const js = webview.asWebviewUri(vscodeApi.Uri.joinPath(extensionUri, "media", "serial-view.js"));
  const nonce = crypto.randomBytes(16).toString("base64");
  const ports = model.ports.map((p) => `<option value="${escapeHtml(p.name)}"${p.name === model.port ? " selected" : ""}>${escapeHtml(p.label)}</option>`).join("");
  const bauds = [300, 1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600].map((b) => `<option value="${b}"${b === model.baud ? " selected" : ""}>${b}</option>`).join("");
  const error = model.portsError ? `<p class="notice error" role="alert">${escapeHtml(model.portsError)}</p>` : "";
  const config = JSON.stringify({ maxLines: MAX_LINES, baud: model.baud, port: model.port }).replace(/</g, "\\u003c");
  const icon = (path) => `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="${path}"/></svg>`;
  return `<!doctype html><html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src ${webview.cspSource}; script-src 'nonce-${nonce}'"><link rel="stylesheet" href="${css}"><title>PyxPic: Terminal serial</title></head><body><main>
${error}
<section class="toolbar">
<label>Puerto<select id="port">${ports || "<option value=''>(sin puertos)</option>"}</select></label>
<button id="refresh" class="icon" data-command="refresh" title="Actualizar puertos" aria-label="Actualizar puertos">${icon("M8 2a6 6 0 0 1 5.6 4H15l-2 2-2-2h1.5A5 5 0 1 0 13 9h1a6 6 0 1 1-6-7z")}</button>
<label>Baudios<select id="baud">${bauds}<option value="custom">Personalizado…</option></select></label><label id="custom-baud-label" hidden>Velocidad<input id="custom-baud" type="text" inputmode="numeric" aria-label="Velocidad personalizada"></label>
<button id="connect" data-command="start"><span id="connect-label">Conectar</span></button><button id="sim" class="secondary" data-command="sim">Simular archivo</button>
<span class="state" role="status"><span id="dot" class="dot" data-state="idle"></span><span id="status">Detenida</span></span><span class="spacer"></span>
<button id="follow" class="icon" title="Seguir el final" aria-label="Seguir el final" aria-pressed="true">${icon("M7 1h2v9l3-3 1 1-5 5-5-5 1-1 3 3zM3 14h10v1H3z")}</button>
<button class="icon" data-command="clear" title="Limpiar" aria-label="Limpiar">${icon("M3 4h10v1H3zm1 2h8l-1 8H5zm2-4h4l1 1H5z")}</button>
<button class="icon" data-command="copy" title="Copiar" aria-label="Copiar">${icon("M5 1h9v11h-2V3H5zm-3 3h9v11H2zm1 1v9h7V5z")}</button>
<button id="toggle-options" class="icon" title="Opciones" aria-label="Opciones" aria-expanded="false">${icon("M2 3h12v2H2zm0 4h12v2H2zm0 4h12v2H2z")}</button>
</section>
<section id="options" class="options" hidden>
<label>Formato<select id="encoding"><option value="ascii">ASCII</option><option value="utf8">UTF-8</option><option value="hex">Hexadecimal</option></select></label>
<label title="Bits de datos de cada carácter">Datos<select id="data-bits"><option value="8" selected>8</option><option value="7">7</option><option value="6">6</option><option value="5">5</option></select></label>
<label title="Bit de paridad">Paridad<select id="parity"><option value="none" selected>Ninguna</option><option value="even">Par</option><option value="odd">Impar</option></select></label>
<label title="Bits de parada">Parada<select id="stop-bits"><option value="1" selected>1</option><option value="2">2</option></select></label>
<label title="Control de flujo">Flujo<select id="flow"><option value="none" selected>Ninguno</option><option value="rts">RTS/CTS (hardware)</option><option value="xon">XON/XOFF (software)</option></select></label>
<label>Filtro<input id="filter" type="text" placeholder="expresión regular"></label>
<label class="check"><input id="timestamps" type="checkbox"> Marcas de tiempo</label>
<label class="check" title="La CLI entrega lo que lee del puerto en trozos (un PIC lento manda byte a byte): se juntan hasta el salto de línea"><input id="join-lines" type="checkbox" checked> Unir bytes en líneas</label>
<label class="check" title="Dibuja los últimos bytes recibidos como pulsos cuadrados de UART"><input id="show-wave" type="checkbox"> Ver señal (pulsos cuadrados)</label>
<label class="check"><input id="send-hex" type="checkbox"> Enviar en hexadecimal (48 65 6C)</label>
<label class="check"><input id="reconnect" type="checkbox"> Reconectar automáticamente</label>
<span id="restart-hint" class="hint" hidden>Estos cambios se aplican al reconectar.</span>
</section>
<section id="wave" class="wave" hidden aria-label="Señal UART reconstruida">
<div class="wave-bar"><span>Señal reconstruida de los bytes recibidos, no una captura · <b id="wave-frame">8N1</b> a <b id="wave-baud"></b> baudios · <i>S</i> inicio, <i>0-7</i> datos (primero el bit 0), <i>F</i> fin</span><label>Zoom <input id="wave-zoom" type="range" min="8" max="28" value="16"></label></div>
<div id="wave-scroll" class="wave-scroll"><svg id="wave-svg" class="wave-svg" role="img" aria-label="Pulsos cuadrados de los últimos bytes recibidos"></svg></div>
</section>
<div class="logbox"><div id="log" class="log" role="log" aria-live="off" tabindex="0"></div><button id="jump" class="jump secondary" hidden>Ir al final</button></div>
<div class="footer"><span id="count"></span><span id="port-warning" class="warn" hidden>Desconecta el terminal antes de grabar si usa el mismo puerto.</span></div>
<form id="send-form" class="send"><input id="send" type="text" aria-label="Mensaje a enviar" placeholder="Mensaje (Enter para enviar)"><select id="eol" aria-label="Fin de línea al enviar"><option value="lf">LF (salto de línea)</option><option value="crlf">CR + LF</option><option value="cr">CR (retorno de carro)</option><option value="none">None (sin final)</option></select><button type="submit">Enviar</button></form>
</main><script nonce="${nonce}">window.PYXPIC_SERIAL = ${config};</script><script nonce="${nonce}" src="${js}"></script></body></html>`;
}

/**
 * La vista Terminal serial. `deps`: { listPorts() -> {error, stdout, stderr}, spawn(args) -> proceso con stdout/stderr/stdin y eventos "close"/"error",
 * activeSource() -> ruta del archivo activo o undefined }. Un proceso por sesión: detener lo termina y un error se muestra en el registro.
 */
function register(vscode, context, deps) {
  let view;
  let child;
  const model = { ports: [], port: undefined, baud: 9600, portsError: undefined };
  const post = (message) => { void view?.webview.postMessage(message); };
  const say = (kind, text, raw) => post({ type: "line", kind, text, ...(raw ? { raw } : {}) });

  async function refreshPorts() {
    const result = await deps.listPorts();
    const parsed = result?.error && !result.stdout ? { ok: false, error: /ENOENT/.test(String(result.error.message)) ? "No se encontró la CLI de PyxPic: configura pyxpic.executable (PyxPic: Seleccionar compilador)." : "La CLI no pudo listar los puertos." } : parsePorts(result?.stdout);
    model.ports = parsed.ok ? parsed.ports : [];
    model.portsError = parsed.ok ? undefined : parsed.error;
    if (view) view.webview.html = html(view.webview, context.extensionUri, model);
  }

  function stop() {
    if (!child) return;
    const proc = child;
    child = undefined;
    try { proc.kill(); } catch { /* ya terminó */ }
    post({ type: "status", text: "Detenida", running: false, state: "idle" });
  }

  function start(opts, sim) {
    stop();
    let args;
    if (sim) {
      const file = deps.activeSource();
      if (!file) { say("error", "Abre un archivo PyxPic (.py, .bas) para simularlo."); return; }
      args = buildArgs({ ...opts, filter: undefined, sim: file });
    } else {
      if (!opts.port) { say("error", "Elige un puerto (conecta el adaptador y pulsa Actualizar puertos)."); return; }
      args = buildArgs({ ...opts, filter: undefined });
    }
    model.port = opts.port;
    model.baud = opts.baud;
    let proc;
    try {
      proc = deps.spawn(args);
    } catch (error) {
      say("error", `No se pudo iniciar la CLI: ${error.message}`);
      post({ type: "status", text: "Error al iniciar", running: false, state: "error" });
      return;
    }
    child = proc;
    post({ type: "status", text: sim ? "Simulando…" : opts.reconnect ? "Conectando…" : `Conectada a ${opts.port}`, running: true, state: !sim && opts.reconnect ? "waiting" : "running", portOpen: !sim && !opts.reconnect });
    proc.stdout.on("data", lineSplitter((line) => {
      const item = parseEvent(line);
      say(item.kind, formatLine(item, opts), item.kind === "data" ? { text: item.text, hex: item.hex, t_ms: item.t_ms } : undefined);
      if (!sim && opts.reconnect && ["open", "closed", "waiting"].includes(item.eventType)) {
        post({ type: "status", text: item.eventType === "open" ? `Conectada a ${opts.port}` : "Reconectando…", running: true, state: item.eventType === "open" ? "running" : "waiting", portOpen: item.eventType === "open" });
      }
    }));
    proc.stderr.on("data", lineSplitter((line) => say("error", line)));
    proc.on("error", (error) => {
      say("error", error.code === "ENOENT" ? "No se encontró la CLI de PyxPic: configura pyxpic.executable." : `Error de la CLI: ${error.message}`);
      if (child === proc) { child = undefined; post({ type: "status", text: "Error de la CLI", running: false, state: "error" }); }
    });
    proc.on("close", (code) => {
      if (child !== proc) return;
      child = undefined;
      say(code === 0 ? "info" : "error", code === 0 ? "Sesión terminada." : `La sesión terminó con el código ${code}.`);
      post({ type: "status", text: code === 0 ? "Detenida" : "Error de la CLI", running: false, state: code === 0 ? "idle" : "error" });
    });
  }

  function send(message) {
    if (!child?.stdin) { say("error", "No hay una sesión abierta: pulsa Iniciar."); return; }
    child.stdin.write(`${message.text}\n`);
  }

  const provider = {
    resolveWebviewView(webviewView) {
      view = webviewView;
      view.webview.options = { enableScripts: true, localResourceRoots: [vscode.Uri.joinPath(context.extensionUri, "media")] };
      view.webview.onDidReceiveMessage((message) => {
        if (message.command === "start") start(message.options, false);
        else if (message.command === "sim") start(message.options, true);
        else if (message.command === "stop") stop();
        else if (message.command === "refresh") void refreshPorts();
        else if (message.command === "send") send(message);
        else if (message.command === "copy") void vscode.env.clipboard.writeText(String(message.text || ""));
      });
      view.onDidDispose(() => { stop(); view = undefined; });
      void refreshPorts();
    },
  };
  context.subscriptions.push(vscode.window.registerWebviewViewProvider("pyxpic.serial", provider, { webviewOptions: { retainContextWhenHidden: true } }), { dispose: stop });
  return { refresh: refreshPorts, stop, isRunning: () => Boolean(child) };
}

module.exports = { FORMAT_VERSION, buildArgs, formatLine, html, lineSplitter, parseEvent, parsePorts, register };
