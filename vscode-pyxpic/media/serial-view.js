"use strict";
// La vista «Terminal serial» (webview). Las funciones puras se prueban con `node --test` (y las usa serial.js);
// la parte con DOM solo corre en el webview.
(function (root) {
  const HISTORY_MAX = 50;

  /** Una línea como se muestra: con marca de tiempo opcional, en ASCII o en hexadecimal, sin el fin de línea. */
  function formatLine(item, options) {
    const t = item.t_ms;
    const stamp = options.timestamps && Number.isFinite(t) ? `[${String(Math.floor(t / 60000)).padStart(2, "0")}:${String(Math.floor(t / 1000) % 60).padStart(2, "0")}.${String(t % 1000).padStart(3, "0")}] ` : "";
    let body = options.encoding === "hex" && item.kind === "data" ? item.hex : item.text.replace(/(\\x0D)?\\x0A$/, "");
    if (options.encoding === "utf8" && item.kind === "data") body = (item.utf8 ?? decodeUtf8(item.hex)).replace(/\r?\n$/, "");
    return stamp + body;
  }

  function decodeUtf8(hex, decoder = new TextDecoder()) {
    const bytes = (hex.match(/[0-9a-f]{2}/gi) || []).map((byte) => parseInt(byte, 16));
    return decoder.decode(new Uint8Array(bytes), { stream: true });
  }

  /** El filtro de la vista: expresión regular sin distinguir mayúsculas; vacío deja pasar todo y una expresión inválida se señala. */
  function compileFilter(pattern) {
    const source = String(pattern || "");
    if (!source) return { ok: true, active: false, test: () => true };
    try {
      const re = new RegExp(source, "i");
      return { ok: true, active: true, test: (text) => re.test(text) };
    } catch (error) {
      return { ok: false, active: false, error: String(error.message), test: () => true };
    }
  }

  /** El historial de lo enviado: sin vacíos, sin repetir el último y con un máximo. */
  function remember(history, text) {
    if (!text || history[history.length - 1] === text) return history;
    return [...history, text].slice(-HISTORY_MAX);
  }

  /** Posición en el historial al pulsar ↑ (-1) o ↓ (+1): `history.length` es el borrador vacío. */
  function recall(history, position, direction) {
    return Math.min(history.length, Math.max(0, position + direction));
  }

  /** La velocidad escrita: entero positivo o undefined. */
  function parseBaud(value) {
    const baud = Number(String(value).trim());
    return Number.isInteger(baud) && baud > 0 && baud <= 4_000_000 ? baud : undefined;
  }

  /** El texto del contador bajo el registro. */
  function countText(shown, total, filtering) {
    if (!total) return "";
    return filtering ? `${shown} de ${total} líneas` : `${total} ${total === 1 ? "línea" : "líneas"}`;
  }

  const api = { HISTORY_MAX, formatLine, compileFilter, remember, recall, parseBaud, countText, decodeUtf8 };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  if (typeof document === "undefined") return;

  // ---- DOM ----
  const config = root.PYXPIC_SERIAL || {};
  const MAX_LINES = config.maxLines || 2000;
  const vscode = root.acquireVsCodeApi();
  const saved = vscode.getState() || {};
  const $ = (id) => document.getElementById(id);
  const log = $("log");
  const state = {
    items: [],
    running: false,
    follow: saved.follow !== false,
    history: Array.isArray(saved.history) ? saved.history : [],
    position: 0,
    draft: "",
    decoder: new TextDecoder(),
  };
  state.position = state.history.length;

  const controls = { encoding: $("encoding"), timestamps: $("timestamps"), filter: $("filter"), eol: $("eol"), "send-hex": $("send-hex"), reconnect: $("reconnect") };
  const persist = () => vscode.setState({
    follow: state.follow,
    history: state.history,
    encoding: controls.encoding.value,
    timestamps: controls.timestamps.checked,
    filter: controls.filter.value,
    eol: controls.eol.value,
    sendHex: controls["send-hex"].checked,
    reconnect: controls.reconnect.checked,
    port: $("port").value,
    baud: $("baud").value === "custom" ? $("custom-baud").value : $("baud").value,
    options: !$("options").hidden,
  });

  if (saved.encoding) controls.encoding.value = saved.encoding;
  controls.timestamps.checked = Boolean(saved.timestamps);
  controls.filter.value = saved.filter || "";
  if (saved.eol) controls.eol.value = saved.eol;
  controls["send-hex"].checked = Boolean(saved.sendHex);
  controls.reconnect.checked = Boolean(saved.reconnect);
  if (saved.baud) {
    const baud = String(saved.baud);
    if ([...$("baud").options].some((option) => option.value === baud)) $("baud").value = baud;
    else { $("baud").value = "custom"; $("custom-baud").value = baud; }
  }
  if (saved.port && [...$("port").options].some((o) => o.value === saved.port)) $("port").value = saved.port;
  $("options").hidden = !saved.options;
  $("toggle-options").setAttribute("aria-expanded", String(Boolean(saved.options)));

  const viewOptions = () => ({ encoding: controls.encoding.value, timestamps: controls.timestamps.checked });
  const currentFilter = () => compileFilter(controls.filter.value);
  const textOf = (item) => (item.raw ? formatLine({ kind: item.kind, ...item.raw }, viewOptions()) : item.text);

  function rowFor(item) {
    const row = document.createElement("div");
    row.className = item.kind;
    row.textContent = textOf(item);
    return row;
  }

  function updateFooter(shown, filtering) {
    $("count").textContent = countText(shown, state.items.length, filtering);
    const filter = currentFilter();
    controls.filter.classList.toggle("invalid", !filter.ok);
    controls.filter.title = filter.ok ? "Filtra lo ya recibido y lo que llegue (expresión regular)" : `Expresión regular inválida: ${filter.error}`;
  }

  function scrollIfFollowing() {
    if (state.follow) log.scrollTop = log.scrollHeight;
  }

  function renderAll() {
    const filter = currentFilter();
    const fragment = document.createDocumentFragment();
    let shown = 0;
    for (const item of state.items) {
      if (!filter.test(textOf(item))) continue;
      fragment.appendChild(rowFor(item));
      shown += 1;
    }
    log.replaceChildren(fragment);
    updateFooter(shown, filter.active);
    scrollIfFollowing();
  }

  function addItem(item) {
    state.items.push(item);
    if (state.items.length > MAX_LINES) { state.items.shift(); renderAll(); return; }
    const filter = currentFilter();
    if (filter.test(textOf(item))) {
      log.appendChild(rowFor(item));
      while (log.childElementCount > MAX_LINES) log.firstChild.remove();
    }
    updateFooter(log.childElementCount, filter.active);
    scrollIfFollowing();
  }

  function setFollow(on) {
    state.follow = on;
    $("follow").setAttribute("aria-pressed", String(on));
    $("jump").hidden = on;
    if (on) log.scrollTop = log.scrollHeight;
    persist();
  }

  function setRunning(running, text, mode, portOpen) {
    state.running = running;
    $("dot").dataset.state = mode === "waiting" ? "waiting" : running ? "running" : mode === "error" ? "error" : "idle";
    $("status").textContent = text;
    const connect = $("connect");
    connect.dataset.command = running ? "stop" : "start";
    connect.classList.toggle("stop", running);
    $("connect-label").textContent = running ? "Desconectar" : "Conectar";
    $("sim").hidden = running;
    $("port").disabled = running;
    $("baud").disabled = running;
    $("custom-baud").disabled = running;
    $("refresh").disabled = running;
    $("port-warning").hidden = !portOpen;
    if (!running) $("restart-hint").hidden = true;
    updateConnect();
  }

  function updateConnect() {
    const connect = $("connect");
    if (state.running) { connect.disabled = false; connect.title = "Cerrar el puerto"; return; }
    const noPorts = !$("port").value;
    const custom = $("baud").value === "custom";
    $("custom-baud-label").hidden = !custom;
    const badBaud = parseBaud(custom ? $("custom-baud").value : $("baud").value) === undefined;
    $("custom-baud").classList.toggle("invalid", badBaud);
    connect.disabled = noPorts || badBaud;
    connect.title = noPorts ? "No hay puertos: conecta el adaptador y pulsa Actualizar puertos" : badBaud ? "La velocidad debe ser un número entero positivo" : "Abrir el puerto";
  }

  function options() {
    return {
      port: $("port").value,
      baud: parseBaud($("baud").value === "custom" ? $("custom-baud").value : $("baud").value) || 9600,
      encoding: controls.encoding.value,
      timestamps: controls.timestamps.checked,
      eol: controls.eol.value,
      sendHex: controls["send-hex"].checked,
      reconnect: controls.reconnect.checked,
    };
  }

  function visibleText() {
    return [...log.children].map((row) => row.textContent).join("\n");
  }

  document.addEventListener("click", (event) => {
    const button = event.target.closest("[data-command]");
    if (!button || button.disabled) return;
    const command = button.dataset.command;
    if (command === "clear") { state.items = []; renderAll(); return; }
    if (command === "copy") { vscode.postMessage({ command: "copy", text: visibleText() }); return; }
    if (command === "start" || command === "sim") state.decoder = new TextDecoder();
    vscode.postMessage({ command, options: options() });
  });
  $("toggle-options").addEventListener("click", () => {
    const hidden = $("options").hidden;
    $("options").hidden = !hidden;
    $("toggle-options").setAttribute("aria-expanded", String(hidden));
    persist();
  });
  $("follow").addEventListener("click", () => setFollow(!state.follow));
  $("jump").addEventListener("click", () => setFollow(true));
  log.addEventListener("scroll", () => {
    const atBottom = log.scrollTop + log.clientHeight >= log.scrollHeight - 8;
    if (atBottom !== state.follow) setFollow(atBottom);
  });

  for (const id of ["encoding", "timestamps", "filter"]) {
    controls[id].addEventListener(id === "filter" ? "input" : "change", () => { renderAll(); persist(); });
  }
  controls.filter.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && controls.filter.value) { controls.filter.value = ""; renderAll(); persist(); }
  });
  // el fin de línea y el modo de envío los aplica la CLI al abrir el puerto
  for (const id of ["eol", "send-hex", "reconnect"]) {
    controls[id].addEventListener("change", () => { if (state.running) $("restart-hint").hidden = false; persist(); });
  }
  $("port").addEventListener("change", () => { updateConnect(); persist(); });
  $("baud").addEventListener("change", () => { updateConnect(); persist(); });
  $("custom-baud").addEventListener("input", () => { updateConnect(); persist(); });

  const send = $("send");
  $("send-form").addEventListener("submit", (event) => {
    event.preventDefault();
    const text = send.value;
    vscode.postMessage({ command: "send", text });
    if (state.running) addItem({ kind: "tx", text: `→ ${text}` });
    state.history = remember(state.history, text);
    state.position = state.history.length;
    state.draft = "";
    send.value = "";
    persist();
  });
  send.addEventListener("keydown", (event) => {
    if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
    if (!state.history.length) return;
    event.preventDefault();
    if (state.position === state.history.length) state.draft = send.value;
    state.position = recall(state.history, state.position, event.key === "ArrowUp" ? -1 : 1);
    send.value = state.position === state.history.length ? state.draft : state.history[state.position];
  });
  document.addEventListener("keydown", (event) => {
    if (event.ctrlKey && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "l") {
      event.preventDefault();
      state.items = [];
      renderAll();
    }
  });

  root.addEventListener("message", (event) => {
    const message = event.data;
    if (message.type === "line") {
      if (message.raw) message.raw.utf8 = decodeUtf8(message.raw.hex, state.decoder);
      addItem({ kind: message.kind, text: message.text, raw: message.raw });
    }
    else if (message.type === "status") setRunning(Boolean(message.running), message.text, message.state, message.portOpen);
  });

  $("follow").setAttribute("aria-pressed", String(state.follow));
  $("jump").hidden = state.follow;
  updateConnect();
  updateFooter(0, false);
})(typeof window !== "undefined" ? window : globalThis);
