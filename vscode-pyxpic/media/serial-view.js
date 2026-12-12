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

  /**
   * Arma líneas con los bytes que llegan de la CLI, que emite un evento por cada trozo que lee del puerto (un PIC lento manda byte a byte).
   * Una línea termina en LF o CRLF; un CR solo la termina cuando llega otro byte. `push(hex, t_ms)` devuelve las líneas completas
   * `{ hex, text, t_ms }` (el hex lleva el fin de línea; el text no, y escribe como \xHH lo que no se imprime); `pending()` es la línea en curso.
   */
  function createAssembler(maxLength = 4096) {
    let bytes = [];
    let t0;
    let endsCR = false;
    const hexOf = (list) => list.map((b) => b.toString(16).toUpperCase().padStart(2, "0")).join(" ");
    const textOf = (list) => list.map((b) => (b >= 0x20 && b <= 0x7e ? String.fromCharCode(b) : b === 9 ? "\t" : `\\x${b.toString(16).toUpperCase().padStart(2, "0")}`)).join("");
    const take = (terminator) => {
      const out = { hex: hexOf(bytes), text: textOf(bytes.slice(0, bytes.length - terminator)), t_ms: t0 };
      bytes = [];
      t0 = undefined;
      endsCR = false;
      return out;
    };
    return {
      push(hex, t_ms) {
        const lines = [];
        for (const match of String(hex || "").matchAll(/[0-9a-f]{2}/gi)) {
          const b = parseInt(match[0], 16);
          if (endsCR) {
            if (b === 10) { bytes.push(b); lines.push(take(2)); continue; }
            lines.push(take(1));
          }
          if (!bytes.length) t0 = t_ms;
          bytes.push(b);
          if (b === 10) lines.push(take(1));
          else if (b === 13) endsCR = true;
          else if (bytes.length >= maxLength) lines.push(take(0));
        }
        return lines;
      },
      pending: () => (bytes.length ? { hex: hexOf(bytes), text: textOf(endsCR ? bytes.slice(0, -1) : bytes), t_ms: t0 } : undefined),
      flush: () => (bytes.length ? take(endsCR ? 1 : 0) : undefined),
      reset() { bytes = []; t0 = undefined; endsCR = false; },
    };
  }

  /** Los bits de una trama UART en el orden en que salen: inicio (0), datos (primero el bit 0), paridad si hay y fin (1). */
  function uartBits(byte, { dataBits = 8, parity = "none", stopBits = 1 } = {}) {
    const bits = [{ level: 0, kind: "start", label: "S" }];
    let ones = 0;
    for (let i = 0; i < dataBits; i += 1) {
      const level = (byte >> i) & 1;
      ones += level;
      bits.push({ level, kind: "data", label: String(i) });
    }
    if (parity === "even" || parity === "odd") bits.push({ level: parity === "even" ? ones % 2 : 1 - (ones % 2), kind: "parity", label: "P" });
    for (let i = 0; i < stopBits; i += 1) bits.push({ level: 1, kind: "stop", label: "F" });
    return bits;
  }

  /** El trazo `d` de un SVG para varias tramas seguidas (la línea en reposo está arriba), con `bitW` px por bit entre `yHigh` y `yLow`. */
  function wavePath(frames, bitW, yHigh, yLow, x0 = 0) {
    let d = `M${x0} ${yHigh}`;
    let y = yHigh;
    let x = x0;
    for (const frame of frames) {
      for (const bit of frame) {
        const next = bit.level ? yHigh : yLow;
        if (next !== y) { d += `V${next}`; y = next; }
        x += bitW;
        d += `H${x}`;
      }
    }
    return { d, width: x - x0 };
  }

  const api = { HISTORY_MAX, uartBits, wavePath, formatLine, compileFilter, remember, recall, parseBaud, countText, decodeUtf8, createAssembler };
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
    assembler: createAssembler(),
    partialRow: undefined,
    waveBytes: [],
  };
  state.position = state.history.length;

  const controls = { encoding: $("encoding"), timestamps: $("timestamps"), filter: $("filter"), eol: $("eol"), "send-hex": $("send-hex"), reconnect: $("reconnect"), "data-bits": $("data-bits"), parity: $("parity"), "stop-bits": $("stop-bits"), flow: $("flow"), join: $("join-lines"), wave: $("show-wave"), zoom: $("wave-zoom") };
  const persist = () => vscode.setState({
    follow: state.follow,
    history: state.history,
    encoding: controls.encoding.value,
    timestamps: controls.timestamps.checked,
    filter: controls.filter.value,
    eol: controls.eol.value,
    sendHex: controls["send-hex"].checked,
    reconnect: controls.reconnect.checked,
    dataBits: controls["data-bits"].value,
    parity: controls.parity.value,
    stopBits: controls["stop-bits"].value,
    flow: controls.flow.value,
    join: controls.join.checked,
    wave: controls.wave.checked,
    zoom: controls.zoom.value,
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
  for (const [control, value] of [[controls["data-bits"], saved.dataBits], [controls.parity, saved.parity], [controls["stop-bits"], saved.stopBits], [controls.flow, saved.flow]]) {
    if (value && [...control.options].some((option) => option.value === value)) control.value = value;
  }
  controls.join.checked = saved.join !== false;
  controls.wave.checked = Boolean(saved.wave);
  if (saved.zoom) controls.zoom.value = saved.zoom;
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

  /** La línea que aún no termina: se ve al llegar y se completa sola (queda al final del registro). */
  function showPartial() {
    const pending = state.assembler.pending();
    const item = pending && { kind: "data", raw: { ...pending, utf8: decodeUtf8(pending.hex) } };
    if (!item || !currentFilter().test(textOf(item))) {
      state.partialRow?.remove();
      return;
    }
    if (!state.partialRow) {
      state.partialRow = document.createElement("div");
      state.partialRow.className = "data partial";
    }
    state.partialRow.textContent = textOf(item);
    log.appendChild(state.partialRow);
    scrollIfFollowing();
  }

  /** La señal de los últimos bytes recibidos como pulsos cuadrados (reconstruida: la CLI entrega bytes, no muestras). */
  const WAVE_BYTES = 24;
  function drawWave() {
    const panel = $("wave");
    panel.hidden = !controls.wave.checked;
    if (panel.hidden) return;
    $("wave-baud").textContent = $("baud").value === "custom" ? $("custom-baud").value || "?" : $("baud").value;
    const svg = $("wave-svg");
    const NS = "http://www.w3.org/2000/svg";
    const el = (name, attrs, text) => {
      const node = document.createElementNS(NS, name);
      for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
      if (text !== undefined) node.textContent = text;
      svg.appendChild(node);
      return node;
    };
    svg.replaceChildren();
    const bytes = state.waveBytes.slice(-WAVE_BYTES);
    const bitW = Number(controls.zoom.value) || 16;
    const yHigh = 34, yLow = 62, x0 = 8;
    const frameOptions = { dataBits: Number(controls["data-bits"].value) || 8, parity: controls.parity.value, stopBits: Number(controls["stop-bits"].value) || 1 };
    $("wave-frame").textContent = `${frameOptions.dataBits}${{ none: "N", even: "E", odd: "O" }[frameOptions.parity] || "N"}${frameOptions.stopBits}`;
    const frames = bytes.map((b) => uartBits(b & ((1 << frameOptions.dataBits) - 1), frameOptions));
    const { d, width } = wavePath(frames, bitW, yHigh, yLow, x0);
    // el CSS de los iconos fija svg { 16px }: el tamaño de la señal se pone aquí (CSSOM, que la CSP del webview permite)
    svg.style.width = `${Math.max(width + x0 * 2, 240)}px`;
    svg.style.height = "92px";
    if (!bytes.length) { el("text", { x: 8, y: 50, class: "wave-note" }, "Sin bytes todavía: conecta y espera datos del PIC."); return; }
    let x = x0;
    frames.forEach((frame, index) => {
      const byte = bytes[index];
      el("line", { x1: x, y1: 18, x2: x, y2: 80, class: "wave-frame" });
      const shown = byte >= 0x20 && byte <= 0x7e ? String.fromCharCode(byte) : "·";
      el("text", { x: x + (frame.length * bitW) / 2, y: 12, class: "wave-byte", "text-anchor": "middle" }, `${shown} ${byte.toString(16).toUpperCase().padStart(2, "0")}`);
      frame.forEach((bit, i) => {
        el("line", { x1: x + i * bitW, y1: yHigh, x2: x + i * bitW, y2: yLow, class: "wave-grid" });
        if (bitW >= 12) el("text", { x: x + i * bitW + bitW / 2, y: 78, class: `wave-bit ${bit.kind}`, "text-anchor": "middle" }, bit.label);
      });
      x += frame.length * bitW;
    });
    el("line", { x1: x, y1: 18, x2: x, y2: 80, class: "wave-frame" });
    el("path", { d, class: "wave-line" });
    $("wave-scroll").scrollLeft = $("wave-scroll").scrollWidth;
  }

  const shownRows = () => log.childElementCount - (state.partialRow?.isConnected ? 1 : 0);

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
    showPartial();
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
    updateFooter(shownRows(), filter.active);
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
      dataBits: Number(controls["data-bits"].value),
      parity: controls.parity.value,
      stopBits: Number(controls["stop-bits"].value),
      flow: controls.flow.value,
    };
  }

  function visibleText() {
    return [...log.children].map((row) => row.textContent).join("\n");
  }

  document.addEventListener("click", (event) => {
    const button = event.target.closest("[data-command]");
    if (!button || button.disabled) return;
    const command = button.dataset.command;
    if (command === "clear") { state.items = []; state.assembler.reset(); renderAll(); return; }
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
  for (const id of ["eol", "send-hex", "reconnect", "data-bits", "parity", "stop-bits", "flow"]) {
    controls[id].addEventListener("change", () => { if (state.running) $("restart-hint").hidden = false; drawWave(); persist(); });
  }
  // unir bytes en líneas: al apagarlo, lo que estaba a medias se da por terminado; la señal se redibuja al cambiar zoom, velocidad o panel
  controls.join.addEventListener("change", () => {
    if (!controls.join.checked) {
      const rest = state.assembler.flush();
      if (rest) addItem({ kind: "data", raw: { ...rest, utf8: decodeUtf8(rest.hex) } });
      showPartial();
    }
    persist();
  });
  for (const id of ["wave", "zoom"]) controls[id].addEventListener(id === "zoom" ? "input" : "change", () => { drawWave(); persist(); });
  $("port").addEventListener("change", () => { updateConnect(); persist(); });
  $("baud").addEventListener("change", () => { updateConnect(); drawWave(); persist(); });
  $("custom-baud").addEventListener("input", () => { updateConnect(); drawWave(); persist(); });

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
      state.items = []; state.assembler.reset();
      renderAll();
    }
  });

  root.addEventListener("message", (event) => {
    const message = event.data;
    if (message.type === "line") {
      if (message.kind === "data" && message.raw) {
        for (const m of String(message.raw.hex || "").matchAll(/[0-9a-f]{2}/gi)) state.waveBytes.push(parseInt(m[0], 16));
        if (state.waveBytes.length > 256) state.waveBytes.splice(0, state.waveBytes.length - 256);
        drawWave();
        if (controls.join.checked) {
          for (const line of state.assembler.push(message.raw.hex, message.raw.t_ms)) addItem({ kind: "data", raw: { ...line, utf8: decodeUtf8(line.hex) } });
          showPartial();
        } else {
          message.raw.utf8 = decodeUtf8(message.raw.hex, state.decoder);
          addItem({ kind: "data", text: message.text, raw: message.raw });
        }
      } else {
        // lo que no son datos (avisos, errores, lo enviado) va después de la línea en curso, que se da por terminada
        const rest = state.assembler.flush();
        if (rest) addItem({ kind: "data", raw: { ...rest, utf8: decodeUtf8(rest.hex) } });
        showPartial();
        if (message.raw) message.raw.utf8 = decodeUtf8(message.raw.hex, state.decoder);
        addItem({ kind: message.kind, text: message.text, raw: message.raw });
      }
    }
    else if (message.type === "status") {
      if (!message.running) {
        const rest = state.assembler.flush();
        if (rest) addItem({ kind: "data", raw: { ...rest, utf8: decodeUtf8(rest.hex) } });
        showPartial();
      }
      setRunning(Boolean(message.running), message.text, message.state, message.portOpen);
    }
  });

  $("follow").setAttribute("aria-pressed", String(state.follow));
  $("jump").hidden = state.follow;
  updateConnect();
  updateFooter(0, false);
  drawWave();
})(typeof window !== "undefined" ? window : globalThis);
